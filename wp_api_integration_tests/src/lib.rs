use crate::prelude::*;
use wp_api::{
    auth::CookiesNonceAuthenticationProvider,
    login::login_client::WpLoginClient,
    nav_menus::NavMenuId,
    wp_com::{WpComBaseUrl, client::WpComApiClient, endpoint::WpComDotOrgApiUrlResolver},
};

pub mod backend;
pub mod mock;
pub mod prelude;

// The first user is also the current user
pub const ABILITIES_NAMESPACE: &str = "wp-abilities/v1";
pub const FIRST_USER_ID: UserId = UserId(1);
pub const FIRST_USER_EMAIL: &str = "test@example.com";
pub const SECOND_USER_ID: UserId = UserId(2);
pub const SECOND_USER_EMAIL: &str = "themeshaperwp+demos@gmail.com";
pub const SECOND_USER_SLUG: &str = "themedemos";
pub const USER_ID_INVALID: UserId = UserId(99999999);
pub const HELLO_DOLLY_PLUGIN_SLUG: &str = "hello-dolly/hello";
pub const CLASSIC_EDITOR_PLUGIN_SLUG: &str = "classic-editor/classic-editor";
pub const WP_ORG_PLUGIN_SLUG_CLASSIC_WIDGETS: &str = "classic-widgets";
pub const FIRST_COMMENT_ID: CommentId = CommentId(1);
pub const SECOND_COMMENT_ID: CommentId = CommentId(2);
pub const COMMENT_ID_INVALID: CommentId = CommentId(99999999);
pub const FIRST_POST_ID: PostId = PostId(1);
pub const POST_ID_555: PostId = PostId(555);
pub const POST_ID_DRAFT: PostId = PostId(1164);
pub const POST_ID_INVALID: PostId = PostId(99999999);
pub const POST_ID_NAV_MENUS_PARAM: PostId = PostId(1768);
pub const MEDIA_ID_611: MediaId = MediaId(611);
pub const MEDIA_ID_VIDEO: MediaId = MediaId(1690);
pub const MEDIA_ID_AUDIO: MediaId = MediaId(821);
pub const MEDIA_ID_IMAGE: MediaId = MediaId(1692);
pub const MEDIA_TEST_FILE_PATH: &str = "../test-data/test_media.jpg";
pub const MEDIA_TEST_FILE_CONTENT_TYPE: &str = "image/jpeg";
pub const NAV_MENU_ID_179: NavMenuId = NavMenuId(179);
pub const CATEGORY_ID_48: TermId = TermId(48);
pub const CATEGORY_ID_59: TermId = TermId(59);
pub const TAG_ID_100: TermId = TermId(100);
pub const TERM_ID_INVALID: TermId = TermId(99999999);
pub const TEMPLATE_TWENTY_TWENTY_FOUR_SINGLE: &str = "twentytwentyfour//single";
pub const TEMPLATE_PART_TWENTY_TWENTY_FOUR_HEADER: &str = "twentytwentyfour//header";
pub const POST_TEMPLATE_SINGLE_WITH_SIDEBAR: &str = "single-with-sidebar";
pub const PAGE_TEMPLATE_WITH_SIDEBAR: &str = "page-with-sidebar";
pub const THEME_TWENTY_TWENTY_FIVE: &str = "twentytwentyfive";
pub const THEME_TWENTY_TWENTY_FOUR: &str = "twentytwentyfour";
pub const THEME_TWENTY_TWENTY_THREE: &str = "twentytwentythree";
pub const WIDGET_ID_BLOCK_2: &str = "block-2";
pub const WIDGET_INACTIVE_WIDGETS_SIDEBAR: &str = "wp_inactive_widgets";
pub const WIDGET_TYPE_TEXT: &str = "text";

pub fn api_client() -> WpApiClient {
    WpApiClient::new(
        test_site_api_url_resolver(),
        WpApiClientDelegate {
            auth_provider: Arc::new(WpAuthenticationProvider::static_with_username_and_password(
                TestCredentials::instance().admin_username.to_string(),
                TestCredentials::instance().admin_password.to_string(),
            )),
            request_executor: Arc::new(ReqwestRequestExecutor::default()),
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier: Arc::new(EmptyAppNotifier),
            language_provider: Arc::new(WpLanguagePreference::new(None)),
        },
    )
}

pub fn api_client_as_author() -> WpApiClient {
    WpApiClient::new(
        test_site_api_url_resolver(),
        WpApiClientDelegate {
            auth_provider: Arc::new(WpAuthenticationProvider::static_with_username_and_password(
                TestCredentials::instance().author_username.to_string(),
                TestCredentials::instance().author_password.to_string(),
            )),
            request_executor: Arc::new(ReqwestRequestExecutor::default()),
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier: Arc::new(EmptyAppNotifier),
            language_provider: Arc::new(WpLanguagePreference::new(None)),
        },
    )
}

pub fn api_client_as_subscriber() -> WpApiClient {
    WpApiClient::new(
        test_site_api_url_resolver(),
        WpApiClientDelegate {
            auth_provider: Arc::new(WpAuthenticationProvider::static_with_username_and_password(
                TestCredentials::instance().subscriber_username.to_string(),
                TestCredentials::instance().subscriber_password.to_string(),
            )),
            request_executor: Arc::new(ReqwestRequestExecutor::default()),
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier: Arc::new(EmptyAppNotifier),
            language_provider: Arc::new(WpLanguagePreference::new(None)),
        },
    )
}

pub fn api_client_with_auth_provider(auth_provider: Arc<WpAuthenticationProvider>) -> WpApiClient {
    WpApiClient::new(
        test_site_api_url_resolver(),
        WpApiClientDelegate {
            auth_provider,
            request_executor: Arc::new(ReqwestRequestExecutor::default()),
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier: Arc::new(EmptyAppNotifier),
            language_provider: Arc::new(WpLanguagePreference::new(None)),
        },
    )
}

pub async fn api_client_with_account_credentials(
    username: String,
    password: String,
) -> WpApiClient {
    let request_executor = Arc::new(ReqwestRequestExecutor::new_with_cookie_store());

    let login_client = WpLoginClient::new(
        request_executor.clone(),
        Arc::new(WpApiMiddlewarePipeline::default()),
    );
    let discovery_result = login_client
        .api_discovery(TestCredentials::instance().site_url.to_string(), None)
        .await;
    let details = discovery_result
        .combined_result()
        .expect("API discovery should succeed");

    let nonce_auth_provider = Arc::new(CookiesNonceAuthenticationProvider::new(
        username,
        password,
        details.clone(),
        request_executor.clone(),
    ));

    WpApiClient::new(
        test_site_api_url_resolver(),
        WpApiClientDelegate {
            auth_provider: Arc::new(WpAuthenticationProvider::dynamic(nonce_auth_provider)),
            request_executor,
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier: Arc::new(EmptyAppNotifier),
            language_provider: Arc::new(WpLanguagePreference::new(None)),
        },
    )
}

pub fn wp_com_client() -> WpComApiClient {
    WpComApiClient::new(WpApiClientDelegate {
        auth_provider: WpAuthenticationProvider::static_with_auth(WpAuthentication::Bearer {
            token: WpComTestCredentials::instance().bearer_token.to_string(),
        })
        .into(),
        request_executor: Arc::new(ReqwestRequestExecutor::default()),
        middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
        app_notifier: Arc::new(EmptyAppNotifier),
        language_provider: Arc::new(WpLanguagePreference::server_default()),
    })
}

pub fn wp_com_client_with_invalid_token() -> WpComApiClient {
    WpComApiClient::new(WpApiClientDelegate {
        auth_provider: WpAuthenticationProvider::static_with_auth(WpAuthentication::Bearer {
            token: "invalid_token".to_string(),
        })
        .into(),
        request_executor: Arc::new(ReqwestRequestExecutor::default()),
        middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
        app_notifier: Arc::new(EmptyAppNotifier),
        language_provider: Arc::new(WpLanguagePreference::server_default()),
    })
}

pub fn api_client_backed_by_wp_com(site_id: String) -> WpApiClient {
    WpApiClient::new(
        Arc::new(WpComDotOrgApiUrlResolver::new(
            site_id,
            WpComBaseUrl::Production,
        )),
        WpApiClientDelegate {
            auth_provider: Arc::new(WpAuthenticationProvider::static_with_auth(
                WpAuthentication::Bearer {
                    token: WpComTestCredentials::instance().bearer_token.to_string(),
                },
            )),
            request_executor: Arc::new(ReqwestRequestExecutor::default()),
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier: Arc::new(EmptyAppNotifier),
            language_provider: Arc::new(WpLanguagePreference::new(None)),
        },
    )
}

pub fn test_site_url() -> ParsedUrl {
    let mut url: Url = TestCredentials::instance()
        .site_url
        .parse()
        .expect("Site url is generated by our tooling");
    url.path_segments_mut().unwrap().push("wp-json");
    url.into()
}

pub fn test_site_api_url_resolver() -> Arc<dyn ApiUrlResolver> {
    Arc::new(WpOrgSiteApiUrlResolver::new(test_site_url().into()))
}

/// Whether the site lists `wp-abilities/v1` in the REST API root's
/// `namespaces`, which is how a caller decides whether to ask at all.
///
/// The Abilities API arrived in WordPress 6.9, so the abilities tests use this
/// to assert the behaviour of the version they are actually running against
/// rather than accepting either outcome.
pub async fn has_abilities_namespace(client: &WpApiClient) -> bool {
    client
        .api_root()
        .get()
        .await
        .assert_response()
        .data
        .has_namespace(ABILITIES_NAMESPACE.to_string())
}

pub trait AssertWpError<T: std::fmt::Debug> {
    fn assert_wp_error(self, expected_error_code: WpErrorCode);

    /// Asserts that the error code is one of `expected_error_codes`, for errors whose code
    /// depends on the WordPress version.
    fn assert_wp_error_one_of(self, expected_error_codes: &[WpErrorCode]);
}

impl<T: std::fmt::Debug> AssertWpError<T> for Result<T, WpApiError> {
    fn assert_wp_error(self, expected_error_code: WpErrorCode) {
        let err = self.unwrap_err();
        if let WpApiError::WpError {
            error_code,
            response,
            ..
        } = err
        {
            assert_eq!(
                expected_error_code, error_code,
                "Incorrect error code. Expected '{expected_error_code:?}', found '{error_code:?}'. Response was: '{response:?}'"
            );
        } else {
            panic!("Unexpected wp_error '{err}'");
        }
    }

    fn assert_wp_error_one_of(self, expected_error_codes: &[WpErrorCode]) {
        let err = self.unwrap_err();
        if let WpApiError::WpError {
            error_code,
            response,
            ..
        } = err
        {
            assert!(
                expected_error_codes.contains(&error_code),
                "Incorrect error code. Expected one of '{expected_error_codes:?}', found '{error_code:?}'. Response was: '{response:?}'"
            );
        } else {
            panic!("Unexpected wp_error '{err}'");
        }
    }
}

pub trait AssertResponse {
    type Item;

    fn assert_response(self) -> Self::Item;
}

impl<T: std::fmt::Debug, E: std::error::Error> AssertResponse for Result<T, E> {
    type Item = T;

    fn assert_response(self) -> T {
        assert!(self.is_ok(), "Request failed with: {}", self.unwrap_err());
        self.unwrap()
    }
}

pub fn unwrapped_wp_gmt_date_time(s: &str) -> WpGmtDateTime {
    s.parse::<WpGmtDateTime>().expect("Expected a valid date")
}
