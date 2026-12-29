use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use wp_api::{
    posts::PostListParams,
    request::{
        RequestContext, WpMultipartFormRequest,
        endpoint::{WpEndpointUrl, posts_endpoint::PostEndpointType},
    },
    users::UserListParams,
    wp_com::{WpComBaseUrl, client::WpComApiClient, endpoint::WpComDotOrgApiUrlResolver},
};
use wp_api_integration_tests::prelude::*;

// A public WordPress.com site. WordPress.com looks up the site before it checks the
// token, so the site must exist for an invalid token to be rejected.
const PUBLIC_WP_COM_SITE: &str = "en.blog.wordpress.com";

#[tokio::test]
#[parallel]
async fn test_requested_with_invalid_authentication_for_forbidden_context() {
    let notifier: Arc<FooAppNotifier> = FooAppNotifier::new(|| true).into();
    api_client(
        Arc::new(ReqwestRequestExecutor::default()),
        notifier.clone(),
    )
    .users()
    // Edit context requires authentication
    .list_with_edit_context(&UserListParams::default())
    .await
    .assert_wp_error(WpErrorCode::ForbiddenContext);
    assert!(
        notifier.has_triggered_notification.load(Ordering::Relaxed),
        "Failed to notify with `requested_with_invalid_authentication`"
    );
}

#[tokio::test]
#[parallel]
async fn test_requested_with_invalid_authentication_for_unauthorized_error() {
    let notifier: Arc<FooAppNotifier> = FooAppNotifier::new(|| true).into();
    let executor = Arc::new(TrackedRequestExecutor::default());
    api_client(executor.clone(), notifier.clone())
        .users()
        .retrieve_me_with_edit_context()
        .await
        .assert_wp_error(WpErrorCode::Unauthorized);
    assert!(
        notifier.has_triggered_notification.load(Ordering::Relaxed),
        "Failed to notify with `requested_with_invalid_authentication`"
    );
    assert!(
        !executor
            .requested_urls
            .lock()
            .unwrap()
            .iter()
            .any(|u| u.contains("introspect")),
        "If the initial request returns `WpErrorCode::Unauthorized`, we shouldn't make a request to `/application-passwords/introspect` endpoint"
    );
}

#[tokio::test]
#[parallel]
async fn test_requested_with_invalid_authentication_for_invalid_wp_com_token_via_proxy() {
    // WordPress.com responds with 401 `oauth2_invalid_token`.
    let notifier: Arc<FooAppNotifier> = FooAppNotifier::new(|| true).into();
    let result = wp_com_proxy_client(
        Arc::new(ReqwestRequestExecutor::default()),
        notifier.clone(),
    )
    .posts()
    .list_with_view_context(&PostEndpointType::Posts, &PostListParams::default())
    .await;
    assert!(result.is_err(), "{result:?}");
    assert!(
        notifier.has_triggered_notification.load(Ordering::Relaxed),
        "Failed to notify with `requested_with_invalid_authentication`"
    );
}

#[tokio::test]
#[parallel]
async fn test_requested_with_invalid_authentication_for_invalid_wp_com_token_via_rest_v1() {
    // WordPress.com responds with 400 `invalid_token`.
    let notifier: Arc<FooAppNotifier> = FooAppNotifier::new(|| true).into();
    let result = WpComApiClient::new(bearer_delegate(
        Arc::new(ReqwestRequestExecutor::default()),
        notifier.clone(),
    ))
    .me()
    .get()
    .await;
    assert!(result.is_err(), "{result:?}");
    assert!(
        notifier.has_triggered_notification.load(Ordering::Relaxed),
        "Failed to notify with `requested_with_invalid_authentication`"
    );
}

#[tokio::test]
#[parallel]
async fn test_no_invalid_authentication_for_plain_401_with_bearer_token() {
    // WordPress.com answers some Jetpack site endpoints with 401 `rest_forbidden` when
    // the token is valid but the user lacks access, so a 401 alone must not count.
    let notifier: Arc<FooAppNotifier> = FooAppNotifier::new(|| true).into();
    let executor = Arc::new(MockExecutor::with_execute_fn(|request| {
        Ok(WpNetworkResponse {
            body: br#"{"code":"rest_forbidden","message":"Sorry, you are not allowed to do that.","data":{"status":401}}"#.to_vec(),
            status_code: 401,
            response_header_map: WpNetworkHeaderMap::default().into(),
            request_url: WpEndpointUrl(request.url().0.clone()),
            request_method: RequestMethod::GET,
            request_header_map: WpNetworkHeaderMap::default().into(),
            response_url: None,
        })
    }));
    wp_com_proxy_client(executor, notifier.clone())
        .site_settings()
        .retrieve_with_edit_context()
        .await
        .assert_wp_error(WpErrorCode::Forbidden);
    assert!(
        !notifier.has_triggered_notification.load(Ordering::Relaxed),
        "A plain 401 with a bearer token shouldn't notify with `requested_with_invalid_authentication`"
    );
}

fn wp_com_proxy_client(
    request_executor: Arc<dyn RequestExecutor>,
    app_notifier: Arc<FooAppNotifier>,
) -> WpApiClient {
    WpApiClient::new(
        Arc::new(WpComDotOrgApiUrlResolver::new(
            PUBLIC_WP_COM_SITE.to_string(),
            WpComBaseUrl::Production,
        )),
        bearer_delegate(request_executor, app_notifier),
    )
}

fn bearer_delegate(
    request_executor: Arc<dyn RequestExecutor>,
    app_notifier: Arc<FooAppNotifier>,
) -> WpApiClientDelegate {
    WpApiClientDelegate {
        auth_provider: Arc::new(WpAuthenticationProvider::static_with_auth(
            WpAuthentication::Bearer {
                token: "invalid".to_string(),
            },
        )),
        request_executor,
        middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
        app_notifier,
        language_provider: Arc::new(WpLanguagePreference::server_default()),
    }
}

fn api_client(
    request_executor: Arc<dyn RequestExecutor>,
    app_notifier: Arc<FooAppNotifier>,
) -> WpApiClient {
    WpApiClient::new(
        test_site_api_url_resolver(),
        WpApiClientDelegate {
            auth_provider: Arc::new(WpAuthenticationProvider::static_with_username_and_password(
                TestCredentials::instance().admin_username.to_string(),
                "invalid".to_string(),
            )),
            request_executor,
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier,
            language_provider: Arc::new(WpLanguagePreference::server_default()),
        },
    )
}

#[derive(Debug)]
pub struct FooAppNotifier {
    requested_with_invalid_authentication_fn: fn() -> bool,
    has_triggered_notification: AtomicBool,
}

impl FooAppNotifier {
    pub fn new(requested_with_invalid_authentication_fn: fn() -> bool) -> Self {
        Self {
            requested_with_invalid_authentication_fn,
            has_triggered_notification: AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl WpAppNotifier for FooAppNotifier {
    async fn requested_with_invalid_authentication(&self, _request_url: String) {
        let result = (self.requested_with_invalid_authentication_fn)();
        self.has_triggered_notification
            .store(result, Ordering::Relaxed);
    }
}

#[derive(Debug)]
pub struct TrackedRequestExecutor {
    executor: ReqwestRequestExecutor,
    requested_urls: Arc<Mutex<Vec<String>>>,
}

impl TrackedRequestExecutor {
    pub fn new() -> Self {
        Self {
            executor: ReqwestRequestExecutor::default(),
            requested_urls: Arc::new(Mutex::new(vec![])),
        }
    }
}

impl Default for TrackedRequestExecutor {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl RequestExecutor for TrackedRequestExecutor {
    async fn execute(
        &self,
        request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        self.requested_urls
            .lock()
            .unwrap()
            .push(request.url().0.clone());
        self.executor.execute(request).await
    }

    async fn upload(
        &self,
        _request: Arc<WpMultipartFormRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        unimplemented!()
    }

    async fn sleep(&self, _: u64) {}

    fn cancel(&self, _: Arc<RequestContext>) {}
}
