use wp_api::abilities::{AbilityGetSiteInfoField, AbilityGetSiteInfoParams};
use wp_api_integration_tests::prelude::*;

/// `core/get-site-info` requires `manage_options`, which a subscriber doesn't
/// have.
///
/// On WordPress before 6.9 there is no run route at all, so the error is
/// `rest_no_route` instead. Which one to expect is decided the same way
/// `test_abilities_immut.rs` decides it, rather than accepting either, so that
/// a request that never reaches the run route still fails the test.
#[tokio::test]
#[parallel]
async fn run_get_site_info_err_cannot_execute_as_subscriber() {
    let client = api_client_as_subscriber();
    let result = client
        .abilities()
        .run_get_site_info(&AbilityGetSiteInfoParams {
            fields: vec![AbilityGetSiteInfoField::Version],
        })
        .await;

    if has_abilities_namespace(&client).await {
        result.assert_wp_error(WpErrorCode::AbilityCannotExecute);
    } else {
        result.assert_wp_error(WpErrorCode::NoRoute);
    }
}

/// The same refusal without credentials, which core answers with a 401 rather
/// than a 403. A site that has the Abilities API therefore says the ability
/// exists and only the credentials are missing.
#[tokio::test]
#[parallel]
async fn run_get_site_info_err_cannot_execute_unauthenticated() {
    let client = api_client_with_auth_provider(WpAuthenticationProvider::none().into());
    let result = client
        .abilities()
        .run_get_site_info(&AbilityGetSiteInfoParams {
            fields: vec![AbilityGetSiteInfoField::Version],
        })
        .await;

    if has_abilities_namespace(&client).await {
        match result.unwrap_err() {
            WpApiError::WpError {
                error_code,
                status_code,
                ..
            } => {
                assert_eq!(error_code, WpErrorCode::AbilityCannotExecute);
                assert_eq!(status_code, 401);
            }
            err => panic!("Unexpected error '{err}'"),
        }
    } else {
        result.assert_wp_error(WpErrorCode::NoRoute);
    }
}
