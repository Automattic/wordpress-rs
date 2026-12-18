use wp_api::posts::{PostCreateParams, PostId, PostStatus};
use wp_api::request::endpoint::posts_endpoint::PostEndpointType;
use wp_api::request::endpoint::terms_endpoint::TermEndpointType;
use wp_api::terms::{TermCreateParams, TermId, TermUpdateParams};
use wp_mobile::filters::PostListFilter;
use wp_mobile::service::terms::PostTerms;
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
async fn test_reading_the_terms_of_an_unstored_post_returns_none() {
    let ctx = create_test_context();

    let terms = ctx
        .service
        .posts()
        .read_post_terms_from_db(PostId(999_999))
        .expect("read should succeed");

    assert!(terms.is_none());
}
