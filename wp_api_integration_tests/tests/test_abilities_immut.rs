use wp_api::abilities::{AbilityGetSiteInfoField, AbilityGetSiteInfoParams};
use wp_api_integration_tests::prelude::*;

const ABILITIES_NAMESPACE: &str = "wp-abilities/v1";

/// Reads the site's WordPress version, the one field `/wp/v2` publishes
/// nowhere.
///
/// The Abilities API arrived in WordPress 6.9, and the test server runs the
/// version in `.buildkite/pipeline.yml`'s matrix — 6.8.1 at the time of
/// writing. So this asserts the behaviour the REST API root's `namespaces`
/// promises in both directions: the version where the namespace is there, and
/// `rest_no_route` where it isn't.
#[tokio::test]
#[parallel]
async fn run_get_site_info_version() {
    let client = api_client();
    let result = client
        .abilities()
        .run_get_site_info(&AbilityGetSiteInfoParams {
            fields: vec![AbilityGetSiteInfoField::Version],
        })
        .await;

    if has_abilities_namespace(&client).await {
        let site_info = result.assert_response().data;
        let version = site_info
            .version
            .expect("`version` was the field asked for");
        assert!(
            version.starts_with(|c: char| c.is_ascii_digit()),
            "Expected a WordPress version, found '{version}'"
        );
        // The ability returns only the fields the request asked for.
        assert_eq!(site_info.name, None);
        assert_eq!(site_info.url, None);
    } else {
        result.assert_wp_error(WpErrorCode::NoRoute);
    }
}

/// Asking for no field in particular returns all of them.
#[tokio::test]
#[parallel]
async fn run_get_site_info_all_fields() {
    let client = api_client();
    let result = client
        .abilities()
        .run_get_site_info(&AbilityGetSiteInfoParams::default())
        .await;

    if has_abilities_namespace(&client).await {
        let site_info = result.assert_response().data;
        assert!(site_info.name.is_some());
        assert!(site_info.description.is_some());
        assert!(site_info.url.is_some());
        assert!(site_info.wpurl.is_some());
        assert!(site_info.admin_email.is_some());
        assert!(site_info.charset.is_some());
        assert!(site_info.language.is_some());
        assert!(site_info.version.is_some());
    } else {
        result.assert_wp_error(WpErrorCode::NoRoute);
    }
}

/// Whether the site lists `wp-abilities/v1` in the REST API root's
/// `namespaces`, which is how a caller decides whether to ask at all.
async fn has_abilities_namespace(client: &WpApiClient) -> bool {
    client
        .api_root()
        .get()
        .await
        .assert_response()
        .data
        .has_namespace(ABILITIES_NAMESPACE.to_string())
}
