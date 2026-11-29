use std::{collections::HashMap, sync::Arc};
use tempfile::TempDir;
use wp_api::{
    JsonValue, WpAdditionalFields,
    date::{WpDateString, WpGmtDateTime},
    media::MediaId,
    parsed_url::ParsedUrl,
    posts::{PostCommentStatus, PostFormat, PostId, PostMeta},
    terms::TermId,
    users::UserId,
    wp_com::WpComSiteId,
};
use wp_mobile::service::local_content::LocalContentService;
use wp_mobile_local_content::{
    LocalContentError, WpLocalContentStore,
    db_types::{
        editing_session::{ActivitySource, EditorName, SessionRequest},
        working_copy::{
            FeaturedImage, PageWorkingCopyFields, PostWorkingCopyFields, PublishDate,
            StatusSetting, WorkingCopyCommonFields, WorkingCopyId,
        },
        working_copy_remote_target::{RemotePostReference, SiteIdentity, WorkingCopyRemoteTarget},
    },
};

fn editor() -> ActivitySource {
    ActivitySource::Editor {
        name: EditorName::GutenbergKit,
    }
}

/// The database file lives in `dir`, which is deleted when it's dropped.
fn database_path(dir: &TempDir) -> String {
    dir.path()
        .join("local_content.db")
        .to_str()
        .expect("Temp path should be UTF-8")
        .to_string()
}

fn open_service(dir: &TempDir) -> LocalContentService {
    let store =
        WpLocalContentStore::new(database_path(dir)).expect("Opening the store should succeed");
    store
        .perform_migrations()
        .expect("Migrations should succeed");
    LocalContentService::new(Arc::new(store), "test-app".to_string())
}

fn date(rfc3339: &str) -> WpGmtDateTime {
    rfc3339.parse().expect("Date should parse")
}

fn common(title: &str) -> WorkingCopyCommonFields {
    WorkingCopyCommonFields {
        title: title.to_string(),
        content: format!("<!-- wp:paragraph --><p>{title}</p><!-- /wp:paragraph -->"),
        excerpt: String::new(),
        slug: None,
        status: StatusSetting::Draft { password: None },
        publish_date: PublishDate::Immediately,
        author: None,
        featured_image: FeaturedImage::None,
        comment_status: None,
        ping_status: None,
        template: None,
        menu_order: None,
    }
}

fn post(title: &str) -> PostWorkingCopyFields {
    PostWorkingCopyFields {
        common: common(title),
        categories: vec![],
        tags: vec![],
        format: PostFormat::Standard,
        sticky: false,
        meta: PostMeta::new(),
        additional_fields: WpAdditionalFields::new(),
    }
}

fn self_hosted_site() -> SiteIdentity {
    SiteIdentity {
        url: Arc::new(ParsedUrl::parse("https://example.com").expect("URL should parse")),
        wordpress_com_site_id: None,
    }
}

fn new_post_on(site: SiteIdentity) -> WorkingCopyRemoteTarget {
    WorkingCopyRemoteTarget {
        site,
        remote_post: None,
    }
}

#[test]
fn test_saved_post_working_copy_survives_reopening_the_database() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let site = SiteIdentity {
        url: Arc::new(ParsedUrl::parse("https://example.wordpress.com").expect("URL should parse")),
        wordpress_com_site_id: Some(WpComSiteId(123_456_789)),
    };
    let edited = PostWorkingCopyFields {
        common: WorkingCopyCommonFields {
            status: StatusSetting::Publish {
                password: Some("secret".to_string()),
            },
            publish_date: PublishDate::At {
                date: WpDateString::new("2030-03-17T19:46:40"),
            },
            author: Some(UserId(7)),
            featured_image: FeaturedImage::Remote {
                media_id: MediaId(42),
            },
            comment_status: Some(PostCommentStatus::Closed),
            ..common("Edited")
        },
        categories: vec![TermId(1)],
        tags: vec![TermId(3), TermId(4)],
        format: PostFormat::Aside,
        sticky: true,
        meta: PostMeta::new().with_value(
            "plugin_meta".to_string(),
            JsonValue::String("plugin value".to_string()),
        ),
        additional_fields: WpAdditionalFields::new(),
    };

    let id = {
        let service = open_service(&dir);
        let id = service
            .create_post_working_copy(new_post_on(site.clone()), post("Original"))
            .expect("Create should succeed")
            .id;
        service
            .save_post_working_copy(id.clone(), edited.clone())
            .expect("Save should succeed");
        id
    };
    let read = open_service(&dir)
        .read_post_working_copy(id)
        .expect("Read should succeed")
        .expect("Working copy should exist after reopening");

    assert_eq!(read.fields, edited);
    assert_eq!(
        read.remote_target,
        WorkingCopyRemoteTarget {
            site,
            remote_post: None
        }
    );
}

#[test]
fn test_saved_page_working_copy_survives_reopening_the_database() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let edited = PageWorkingCopyFields {
        common: common("Edited page"),
        parent: Some(PostId(3)),
    };

    let id = {
        let service = open_service(&dir);
        let id = service
            .create_page_working_copy(
                new_post_on(self_hosted_site()),
                PageWorkingCopyFields {
                    common: common("Original page"),
                    parent: None,
                },
            )
            .expect("Create should succeed")
            .id;
        service
            .save_page_working_copy(id.clone(), edited.clone())
            .expect("Save should succeed");
        id
    };
    let read = open_service(&dir)
        .read_page_working_copy(id)
        .expect("Read should succeed")
        .expect("Working copy should exist after reopening");

    assert_eq!(read.fields, edited);
    assert_eq!(
        read.remote_target,
        WorkingCopyRemoteTarget {
            site: self_hosted_site(),
            remote_post: None
        }
    );
}

#[test]
fn test_saving_a_missing_post_working_copy_fails() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let service = open_service(&dir);
    let page_id = service
        .create_page_working_copy(
            new_post_on(self_hosted_site()),
            PageWorkingCopyFields {
                common: common("A page"),
                parent: None,
            },
        )
        .expect("Create should succeed")
        .id;
    let unknown_id = WorkingCopyId("00000000-0000-4000-8000-000000000000".to_string());

    for id in [unknown_id, page_id] {
        let result = service.save_post_working_copy(id.clone(), post("Title"));
        assert_eq!(
            result,
            Err(LocalContentError::WorkingCopyNotFound { id }),
            "Saving as a post should fail for an unknown ID and for a page's ID"
        );
    }
}

#[test]
fn test_deleting_a_post_working_copy_deletes_only_that_post() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let service = open_service(&dir);
    let post_id = service
        .create_post_working_copy(new_post_on(self_hosted_site()), post("To delete"))
        .expect("Create should succeed")
        .id;
    let page_id = service
        .create_page_working_copy(
            new_post_on(self_hosted_site()),
            PageWorkingCopyFields {
                common: common("A page"),
                parent: None,
            },
        )
        .expect("Create should succeed")
        .id;

    service
        .delete_post_working_copy(post_id.clone())
        .expect("Delete should succeed");

    assert_eq!(
        service.read_post_working_copy(post_id.clone()),
        Ok(None),
        "The deleted post should be gone"
    );
    for id in [post_id, page_id.clone()] {
        assert_eq!(
            service.delete_post_working_copy(id.clone()),
            Err(LocalContentError::WorkingCopyNotFound { id }),
            "Deleting as a post should fail for a deleted post and for a page's ID"
        );
    }
    assert!(
        matches!(service.read_page_working_copy(page_id), Ok(Some(_))),
        "The page should survive being deleted as a post"
    );
}

#[test]
fn test_a_remote_post_has_one_working_copy_found_by_its_post_id() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let service = open_service(&dir);
    let remote_target = WorkingCopyRemoteTarget {
        site: self_hosted_site(),
        remote_post: Some(RemotePostReference {
            post_id: PostId(42),
            base_modified_gmt: date("2030-03-17T17:46:40Z"),
        }),
    };
    let read_for = |post_id: i64| {
        service
            .read_post_working_copy_for_remote_post(self_hosted_site(), PostId(post_id))
            .expect("Read should succeed")
    };

    let before_creating = read_for(42);
    let created = service
        .create_post_working_copy(remote_target.clone(), post("As fetched"))
        .expect("Create should succeed");
    let created_again =
        service.create_post_working_copy(remote_target.clone(), post("Fetched again"));
    let first_new = service
        .create_post_working_copy(new_post_on(self_hosted_site()), post("New"))
        .expect("Create should succeed");
    let second_new = service
        .create_post_working_copy(new_post_on(self_hosted_site()), post("New"))
        .expect("Create should succeed");

    assert_eq!(before_creating, None);
    assert_eq!(read_for(42), Some(created));
    assert_eq!(read_for(43), None);
    assert_eq!(
        created_again,
        Err(LocalContentError::RemotePostAlreadyHasWorkingCopy {
            post_id: PostId(42)
        })
    );
    assert_ne!(first_new.id, second_new.id);
}

/// Posts and pages share one ID space on the server, so a remote page with a
/// working copy can't get another one as a post, though reading it as a post
/// finds nothing. The refused insert has to leave nothing behind: a working
/// copy stored without its remote target makes every listing fail.
#[test]
fn test_a_remote_page_with_a_working_copy_cant_get_one_as_a_post() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let service = open_service(&dir);
    let remote_target = WorkingCopyRemoteTarget {
        site: self_hosted_site(),
        remote_post: Some(RemotePostReference {
            post_id: PostId(42),
            base_modified_gmt: date("2030-03-17T17:46:40Z"),
        }),
    };
    service
        .create_page_working_copy(
            remote_target.clone(),
            PageWorkingCopyFields {
                common: common("A page"),
                parent: None,
            },
        )
        .expect("Create should succeed");

    let read_as_post =
        service.read_post_working_copy_for_remote_post(self_hosted_site(), PostId(42));
    let as_post = service.create_post_working_copy(remote_target, post("The page as a post"));

    assert_eq!(read_as_post, Ok(None));
    assert_eq!(
        as_post,
        Err(LocalContentError::RemotePostAlreadyHasWorkingCopy {
            post_id: PostId(42)
        })
    );
    assert_eq!(
        service.read_all_post_working_copies(),
        Ok(vec![]),
        "The refused post should leave nothing behind"
    );
}

#[test]
fn test_a_new_post_recorded_as_pushed_is_found_by_its_remote_post() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let service = open_service(&dir);
    let created = service
        .create_post_working_copy(new_post_on(self_hosted_site()), post("Draft"))
        .expect("Create should succeed");
    let pushed = RemotePostReference {
        post_id: PostId(2007),
        base_modified_gmt: date("2030-03-17T17:46:40Z"),
    };
    let unknown_id = WorkingCopyId("00000000-0000-4000-8000-000000000000".to_string());

    service
        .record_post_working_copy_push(created.id.clone(), pushed)
        .expect("Recording the push should succeed");
    let found = service
        .read_post_working_copy_for_remote_post(self_hosted_site(), pushed.post_id)
        .expect("Read should succeed")
        .expect("The pushed post should have a working copy");

    assert_eq!(found.id, created.id);
    assert_eq!(found.fields, post("Draft"));
    assert_eq!(found.remote_target.remote_post, Some(pushed));
    assert_eq!(
        service.record_post_working_copy_push(unknown_id.clone(), pushed),
        Err(LocalContentError::WorkingCopyNotFound { id: unknown_id })
    );
}

#[test]
fn test_an_open_session_and_what_it_recorded_survive_reopening_the_database() {
    let dir = tempfile::tempdir().expect("Failed to create temp dir");
    let (working_copy_id, unfinished_id) = {
        let service = open_service(&dir);
        let working_copy_id = service
            .create_post_working_copy(new_post_on(self_hosted_site()), post("Draft"))
            .expect("Create should succeed")
            .id;
        let ended = service
            .create_editing_session(working_copy_id.clone(), editor(), None)
            .expect("Creating a session should succeed");
        service
            .end_editing_session(ended.id)
            .expect("Ending a session should succeed");
        let unfinished = service
            .create_editing_session(
                working_copy_id.clone(),
                editor(),
                Some("identity-hash".to_string()),
            )
            .expect("Creating a session should succeed");
        service
            .record_post_working_copy_change_in_session(
                &unfinished.id,
                &working_copy_id,
                &post("Edited in the editor"),
            )
            .expect("Recording a change should succeed");
        service
            .record_session_request_sent(
                &unfinished.id,
                &editor(),
                &SessionRequest {
                    request_id: "save".to_string(),
                    method: "POST".to_string(),
                    path: "/wp/v2/posts".to_string(),
                    headers: HashMap::new(),
                    body: Some(br#"{"title":"Edited in the editor"}"#.to_vec()),
                },
            )
            .expect("Recording the request should succeed");
        (working_copy_id, unfinished.id)
    };

    let service = open_service(&dir);
    let sessions = service
        .read_editing_sessions(working_copy_id.clone())
        .expect("Read should succeed");
    // This process's run opened it, so it isn't abandoned.
    let abandoned = service
        .record_abandoned_sessions()
        .expect("Recording should succeed");

    assert!(abandoned.is_empty());
    let session = sessions
        .iter()
        .find(|session| session.id == unfinished_id)
        .expect("The open session survives");
    assert_eq!(session.working_copy_id, working_copy_id);
    assert_eq!(session.identity.as_deref(), Some("identity-hash"));
    assert!(session.last_recorded_at.is_some());
    assert_eq!(session.end, None);
    let versions = service
        .read_working_copy_versions(working_copy_id)
        .expect("Read should succeed");
    assert_eq!(
        versions.last().map(|version| version.session_id.clone()),
        Some(unfinished_id.clone())
    );
    let requests = service
        .read_session_requests(unfinished_id)
        .expect("Read should succeed");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].outcome, None,
        "The save's outcome was never recorded"
    );
}
