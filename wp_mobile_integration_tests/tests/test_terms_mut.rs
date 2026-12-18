use wp_api::posts::{PostCreateParams, PostId, PostStatus};
use wp_api::request::endpoint::posts_endpoint::PostEndpointType;
use wp_api::request::endpoint::terms_endpoint::TermEndpointType;
use wp_api::terms::{TermCreateParams, TermId, TermUpdateParams};
use wp_mobile::filters::PostListFilter;
use wp_mobile::service::terms::{PostTerms, TermRefreshPolicy, TermTaxonomy};
use wp_mobile_integration_tests::*;

async fn create_tag(ctx: &TestContext, name: &str) -> TermId {
    ctx.api
        .terms()
        .create(
            &TermEndpointType::Tags,
            &TermCreateParams {
                name: name.to_string(),
                description: None,
                slug: None,
                parent: None,
            },
        )
        .await
        .expect("Failed to create tag")
        .data
        .id
}

/// Publishes a post with `tags`, which makes it the newest post on the site.
async fn create_post(ctx: &TestContext, tags: Vec<TermId>) -> PostId {
    ctx.api
        .posts()
        .create(
            &PostEndpointType::Posts,
            &PostCreateParams {
                title: Some("A post with tags".to_string()),
                status: Some(PostStatus::Publish),
                tags,
                ..Default::default()
            },
        )
        .await
        .expect("Failed to create post")
        .data
        .id
}

/// Refreshes the first page of published posts, the way a post list does.
async fn refresh_posts(ctx: &TestContext) {
    ctx.service
        .posts()
        .create_post_metadata_collection_with_edit_context(
            PostEndpointType::Posts,
            PostListFilter::default(),
            5,
        )
        .refresh()
        .await
        .expect("refresh should succeed");
}

fn read_post_terms(ctx: &TestContext, post_id: PostId) -> PostTerms {
    ctx.service
        .posts()
        .read_post_terms_from_db(post_id)
        .expect("read should succeed")
        .expect("the post should be stored after a refresh")
}

#[tokio::test]
#[serial]
async fn test_post_sync_stores_the_name_of_every_tag_past_100() {
    let ctx = create_test_context();
    let mut tags = Vec::new();
    for i in 1..=105 {
        tags.push(create_tag(&ctx, &format!("Tom & Jerry {i}")).await);
    }
    let post_id = create_post(&ctx, tags.clone()).await;

    refresh_posts(&ctx).await;

    let terms = read_post_terms(&ctx, post_id);
    assert!(terms.tags.missing.is_empty(), "{:?}", terms.tags.missing);
    assert_eq!(terms.tags.terms.len(), 105);
    let first = terms
        .tags
        .terms
        .iter()
        .find(|term| term.id == tags[0])
        .expect("the first tag should be stored");
    assert_eq!(first.name, "Tom &amp; Jerry 1");
    assert_eq!(first.display_name, "Tom & Jerry 1");
    // The post has no category set, so WordPress gives it the default one.
    assert_eq!(terms.categories.terms.len(), 1);
    assert!(terms.categories.missing.is_empty());

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_refreshing_a_post_list_picks_up_a_renamed_tag() {
    let ctx = create_test_context();
    let tag = create_tag(&ctx, "Before").await;
    let post_id = create_post(&ctx, vec![tag]).await;
    refresh_posts(&ctx).await;
    assert_eq!(read_post_terms(&ctx, post_id).tags.terms[0].name, "Before");

    ctx.api
        .terms()
        .update(
            &TermEndpointType::Tags,
            &tag,
            &TermUpdateParams {
                name: Some("After".to_string()),
                ..Default::default()
            },
        )
        .await
        .expect("Failed to rename tag");
    refresh_posts(&ctx).await;

    assert_eq!(read_post_terms(&ctx, post_id).tags.terms[0].name, "After");

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_creating_a_post_stores_its_tag_names() {
    let ctx = create_test_context();
    let tag = create_tag(&ctx, "Created").await;

    let post = ctx
        .service
        .posts()
        .create_post(
            &PostEndpointType::Posts,
            &PostCreateParams {
                title: Some("Created through the service".to_string()),
                status: Some(PostStatus::Draft),
                tags: vec![tag],
                ..Default::default()
            },
        )
        .await
        .expect("create_post should succeed");

    let terms = read_post_terms(&ctx, post.id);
    assert_eq!(terms.tags.terms[0].name, "Created");
    assert!(terms.tags.missing.is_empty());

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_deleting_a_parent_category_refetches_its_stored_child() {
    let ctx = create_test_context();
    let create_category = |name: &'static str, parent: Option<TermId>| {
        let api = &ctx.api;
        async move {
            api.terms()
                .create(
                    &TermEndpointType::Categories,
                    &TermCreateParams {
                        name: name.to_string(),
                        description: None,
                        slug: None,
                        parent,
                    },
                )
                .await
                .expect("Failed to create category")
                .data
                .id
        }
    };
    let parent = create_category("Terms test parent category", None).await;
    let child = create_category("Terms test child category", Some(parent)).await;
    let post_id = ctx
        .api
        .posts()
        .create(
            &PostEndpointType::Posts,
            &PostCreateParams {
                title: Some("A post in a subcategory".to_string()),
                status: Some(PostStatus::Publish),
                categories: vec![child],
                ..Default::default()
            },
        )
        .await
        .expect("Failed to create post")
        .data
        .id;
    refresh_posts(&ctx).await;
    assert_eq!(
        read_post_terms(&ctx, post_id).categories.terms[0].parent,
        Some(parent)
    );

    // WordPress moves the child up to the deleted category's parent.
    ctx.service
        .terms()
        .delete_term(TermTaxonomy::Category, parent)
        .await
        .expect("delete should succeed");
    let site_parent = ctx
        .api
        .terms()
        .retrieve_with_view_context(&TermEndpointType::Categories, &child)
        .await
        .expect("Failed to read the child category")
        .data
        .parent;
    let cached = ctx
        .service
        .terms()
        .read_terms_from_db(TermTaxonomy::Category, vec![child])
        .expect("read should succeed");

    RestoreServer::db().await;
    assert_eq!(site_parent, Some(TermId(0)));
    assert_eq!(
        cached.terms[0].parent, site_parent,
        "the cache still points at the deleted parent"
    );
}

#[tokio::test]
#[serial]
async fn test_fetch_terms_forgets_a_tag_deleted_on_the_site() {
    let ctx = create_test_context();
    let tag = create_tag(&ctx, "Deleted elsewhere").await;
    let terms = ctx.service.terms();
    terms
        .fetch_terms(TermTaxonomy::Tag, vec![tag])
        .await
        .expect("fetch_terms should succeed");

    // Another device deletes the tag.
    ctx.api
        .terms()
        .delete(&TermEndpointType::Tags, &tag)
        .await
        .expect("Failed to delete tag");
    let lookup = terms
        .fetch_terms(TermTaxonomy::Tag, vec![tag])
        .await
        .expect("fetch_terms should succeed");

    RestoreServer::db().await;
    let names: Vec<_> = lookup.terms.iter().map(|term| term.name.as_str()).collect();
    assert!(names.is_empty(), "{names:?}");
    assert_eq!(lookup.missing, [tag]);
}

#[tokio::test]
#[serial]
async fn test_reading_the_terms_of_an_unstored_post_returns_none() {
    let ctx = create_test_context();

    let terms = ctx
        .service
        .posts()
        .read_post_terms_from_db(PostId(999_999))
        .expect("read should succeed");

    assert!(terms.is_none());
}

#[tokio::test]
#[serial]
async fn test_an_author_syncing_posts_stores_the_names_of_tags_on_others_posts() {
    let admin = create_test_context();
    let tag = create_tag(&admin, "Made by an admin").await;
    let post_id = create_post(&admin, vec![tag]).await;
    let author = create_test_context_as_author();

    refresh_posts(&author).await;

    let terms = read_post_terms(&author, post_id);
    assert_eq!(terms.tags.terms[0].name, "Made by an admin");
    assert!(terms.tags.missing.is_empty());

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_an_author_creating_a_post_with_their_own_new_tag_stores_its_name() {
    let author = create_test_context_as_author();
    let tag = create_tag(&author, "Made by an author").await;

    let post = author
        .service
        .posts()
        .create_post(
            &PostEndpointType::Posts,
            &PostCreateParams {
                title: Some("An author's post".to_string()),
                status: Some(PostStatus::Publish),
                tags: vec![tag],
                ..Default::default()
            },
        )
        .await
        .expect("create_post should succeed");

    let terms = read_post_terms(&author, post.id);
    assert_eq!(terms.tags.terms[0].name, "Made by an author");
    assert!(terms.tags.missing.is_empty());

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_a_subscriber_can_fetch_and_read_term_names() {
    let admin = create_test_context();
    let tag = create_tag(&admin, "Seen by a subscriber").await;
    let subscriber = create_test_context_as_subscriber();

    let lookup = subscriber
        .service
        .terms()
        .fetch_terms(TermTaxonomy::Tag, vec![tag])
        .await
        .expect("fetch_terms should succeed for a subscriber");

    assert_eq!(lookup.terms[0].name, "Seen by a subscriber");
    assert!(lookup.missing.is_empty());

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_refreshing_stored_terms_removes_a_tag_deleted_on_the_site() {
    let ctx = create_test_context();
    let deleted = create_tag(&ctx, "Deleted").await;
    let kept = create_tag(&ctx, "Kept").await;
    let post_id = create_post(&ctx, vec![deleted, kept]).await;
    refresh_posts(&ctx).await;
    assert_eq!(read_post_terms(&ctx, post_id).tags.terms.len(), 2);

    // Deleting a tag doesn't change the post's `modified_gmt`, so a post list refresh alone
    // would keep showing it.
    ctx.api
        .terms()
        .delete(&TermEndpointType::Tags, &deleted)
        .await
        .expect("Failed to delete tag");
    let result = ctx
        .service
        .terms()
        .refresh_stored_terms()
        .await
        .expect("refresh should succeed");

    assert_eq!(result.removed_count, 1);
    assert_eq!(result.stale_post_count, 1);
    let tags = read_post_terms(&ctx, post_id).tags;
    let ids: Vec<_> = tags.terms.iter().map(|term| term.id).collect();
    assert_eq!(ids, [kept]);
    assert!(tags.missing.is_empty(), "{:?}", tags.missing);

    // The stale post is refetched, and the site agrees on its tags.
    refresh_posts(&ctx).await;
    let ids: Vec<_> = read_post_terms(&ctx, post_id)
        .tags
        .terms
        .iter()
        .map(|term| term.id)
        .collect();
    assert_eq!(ids, [kept]);

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_changing_a_tag_through_the_term_service_updates_stored_posts() {
    let ctx = create_test_context();
    let terms = ctx.service.terms();
    let tag = terms
        .create_term(
            TermTaxonomy::Tag,
            TermCreateParams {
                name: "Before".to_string(),
                description: None,
                slug: None,
                parent: None,
            },
        )
        .await
        .expect("create should succeed");
    let post_id = create_post(&ctx, vec![tag.id]).await;
    refresh_posts(&ctx).await;

    let renamed = terms
        .update_term(
            TermTaxonomy::Tag,
            tag.id,
            TermUpdateParams {
                name: Some("Tom & Jerry".to_string()),
                ..Default::default()
            },
        )
        .await
        .expect("update should succeed");
    assert_eq!(renamed.name, "Tom &amp; Jerry");
    assert_eq!(
        read_post_terms(&ctx, post_id).tags.terms[0].display_name,
        "Tom & Jerry"
    );

    terms
        .delete_term(TermTaxonomy::Tag, tag.id)
        .await
        .expect("delete should succeed");
    let tags = read_post_terms(&ctx, post_id).tags;
    assert!(tags.terms.is_empty(), "{:?}", tags.terms);
    assert!(tags.missing.is_empty(), "{:?}", tags.missing);

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_a_post_list_refresh_removes_a_deleted_tag_under_always_update() {
    let ctx = create_test_context();
    ctx.service
        .terms()
        .set_refresh_policy(TermRefreshPolicy::AlwaysUpdate);
    let deleted = create_tag(&ctx, "Deleted").await;
    let kept = create_tag(&ctx, "Kept").await;
    let post_id = create_post(&ctx, vec![deleted, kept]).await;
    refresh_posts(&ctx).await;
    assert_eq!(read_post_terms(&ctx, post_id).tags.terms.len(), 2);

    ctx.api
        .terms()
        .delete(&TermEndpointType::Tags, &deleted)
        .await
        .expect("Failed to delete tag");
    refresh_posts(&ctx).await;

    let tags = read_post_terms(&ctx, post_id).tags;
    let ids: Vec<_> = tags.terms.iter().map(|term| term.id).collect();
    assert_eq!(ids, [kept]);
    assert!(tags.missing.is_empty(), "{:?}", tags.missing);

    RestoreServer::db().await;
}

#[tokio::test]
#[serial]
async fn test_update_interval_skips_the_full_refresh_within_the_interval() {
    let ctx = create_test_context();
    let terms = ctx.service.terms();
    terms.set_refresh_policy(TermRefreshPolicy::UpdateInterval { seconds: 3600 });
    // A tag stored only through `fetch_terms`, so no post on the list's page uses it. Only a
    // full refresh notices that it was deleted.
    let deleted = create_tag(&ctx, "Deleted").await;
    terms
        .fetch_terms(TermTaxonomy::Tag, vec![deleted])
        .await
        .expect("fetch_terms should succeed");
    // The first refresh runs a full term refresh, which starts the interval.
    refresh_posts(&ctx).await;

    ctx.api
        .terms()
        .delete(&TermEndpointType::Tags, &deleted)
        .await
        .expect("Failed to delete tag");
    refresh_posts(&ctx).await;
    let missing_within_the_interval = terms
        .read_terms_from_db(TermTaxonomy::Tag, vec![deleted])
        .expect("read should succeed")
        .missing;
    terms
        .refresh_stored_terms()
        .await
        .expect("refresh should succeed");
    let missing_after_a_manual_refresh = terms
        .read_terms_from_db(TermTaxonomy::Tag, vec![deleted])
        .expect("read should succeed")
        .missing;

    RestoreServer::db().await;
    // Within the interval, the deleted tag stays until a manual refresh.
    assert!(missing_within_the_interval.is_empty());
    assert_eq!(missing_after_a_manual_refresh, [deleted]);
}
