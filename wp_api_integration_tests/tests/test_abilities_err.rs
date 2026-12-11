use wp_api::abilities::{AbilityGetSiteInfoField, AbilityGetSiteInfoParams};
use wp_api_integration_tests::prelude::*;

/// `core/get-site-info` requires `manage_options`, which a subscriber doesn't
/// have.
///
/// On WordPress before 6.9 there is no run route at all, so the error is
/// `rest_no_route` instead — the test server runs the version in
/// `.buildkite/pipeline.yml`'s matrix, 6.8.1 at the time of writing.
#[tokio::test]
#[parallel]
async fn run_get_site_info_err_cannot_execute_as_subscriber() {
    api_client_as_subscriber()
        .abilities()
        .run_get_site_info(&AbilityGetSiteInfoParams {
            fields: vec![AbilityGetSiteInfoField::Version],
        })
        .await
        .assert_wp_error_one_of(&[WpErrorCode::AbilityCannotExecute, WpErrorCode::NoRoute])
}

/// The same refusal without credentials, which core answers with a 401 rather
/// than a 403. A site that has the Abilities API therefore says the ability
/// exists and only the credentials are missing.
#[tokio::test]
#[parallel]
async fn run_get_site_info_err_cannot_execute_unauthenticated() {
    api_client_with_auth_provider(WpAuthenticationProvider::none().into())
        .abilities()
        .run_get_site_info(&AbilityGetSiteInfoParams {
            fields: vec![AbilityGetSiteInfoField::Version],
        })
        .await
        .assert_wp_error_one_of(&[WpErrorCode::AbilityCannotExecute, WpErrorCode::NoRoute])
}
