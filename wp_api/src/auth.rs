use http::HeaderMap;
use std::fmt::Debug;
use std::sync::{Arc, RwLock};

use crate::log_redaction::REDACTED_VALUE;
use crate::login::url_discovery::AutoDiscoveryAttemptFailure;
use crate::prelude::WpLoginClient;
use crate::{
    login::{nonce::WpRestNonceRetrieval, url_discovery::AutoDiscoveryAttemptSuccess},
    request::{RequestExecutor, header_value_from_text},
};

// Has custom `Debug` trait implementation, which leaves out the credential
#[derive(Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WpAuthentication {
    AuthorizationHeader { token: String },
    Bearer { token: String },
    // Cookies+nonce authentication.
    // The "cookies" part is implicitly handled by the HTTP client.
    // Since nonce is refreshed often, when using this authentication method,
    // the caller should not keep using the same nonce for a long time.
    Nonce { nonce: String },
    None,
}

#[uniffi::export]
fn wp_authentication_from_username_and_password(
    username: String,
    password: String,
) -> WpAuthentication {
    WpAuthentication::from_username_and_password(username, password)
}

/// Names the kind of authentication, never the credential itself.
impl Debug for WpAuthentication {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AuthorizationHeader { .. } => f
                .debug_struct("AuthorizationHeader")
                .field("token", &REDACTED_VALUE)
                .finish(),
            Self::Bearer { .. } => f
                .debug_struct("Bearer")
                .field("token", &REDACTED_VALUE)
                .finish(),
            Self::Nonce { .. } => f
                .debug_struct("Nonce")
                .field("nonce", &REDACTED_VALUE)
                .finish(),
            Self::None => f.write_str("None"),
        }
    }
}

impl WpAuthentication {
    pub fn from_username_and_password(username: String, password: String) -> Self {
        use base64::prelude::*;
        WpAuthentication::AuthorizationHeader {
            token: BASE64_STANDARD.encode(format!("{username}:{password}")),
        }
    }

    pub fn insert_header(&self, headers: &mut http::HeaderMap) {
        match self {
            Self::None => {}
            // Each value is marked sensitive, so that `http`'s `Debug` prints `Sensitive` in
            // its place, and `h2`, which the reqwest executor uses for HTTP/2, never adds it
            // to its header compression table.
            Self::AuthorizationHeader { token } => {
                let mut value = header_value_from_text(&format!("Basic {token}"))
                .expect("It shouldn't be possible to build WpAuthentication::AuthorizationHeader with an invalid token");
                value.set_sensitive(true);
                headers.insert(http::header::AUTHORIZATION, value);
            }
            Self::Bearer { token } => {
                let mut value = header_value_from_text(&format!("Bearer {token}")).expect("It shouldn't be possible to build WpAuthentication::Bearer with an invalid token");
                value.set_sensitive(true);
                headers.insert(http::header::AUTHORIZATION, value);
            }
            Self::Nonce { nonce } => {
                let mut value = header_value_from_text(nonce).expect("It shouldn't be possible to build WpAuthentication::Nonce with an invalid nonce");
                value.set_sensitive(true);
                headers.insert("X-WP-Nonce", value);
            }
        }
    }
}

#[derive(uniffi::Object)]
pub struct ModifiableAuthenticationProvider {
    auth: RwLock<WpAuthentication>,
}

#[uniffi::export]
impl ModifiableAuthenticationProvider {
    #[uniffi::constructor]
    pub fn new(authentication: WpAuthentication) -> Self {
        Self {
            auth: RwLock::new(authentication),
        }
    }

    pub fn set_authentication(&self, new_authentication: WpAuthentication) {
        *self
            .auth
            .write()
            .expect("If the lock is poisoned, there isn't much we can do") = new_authentication;
    }
}

impl ModifiableAuthenticationProvider {
    pub fn insert_header(&self, headers: &mut http::HeaderMap) {
        self.auth
            .read()
            .expect("If the lock is poisoned, there isn't much we can do")
            .insert_header(headers)
    }

    fn current_auth(&self) -> WpAuthentication {
        self.auth
            .read()
            .expect("If the lock is poisoned, there isn't much we can do")
            .clone()
    }
}

#[derive(uniffi::Object)]
pub struct CookiesNonceAuthenticationProvider {
    site_url: String,
    username: String,
    password: String,
    request_executor: Arc<dyn RequestExecutor>,
    nonce_retrieval: RwLock<Option<Arc<WpRestNonceRetrieval>>>,
    auth: RwLock<WpAuthentication>,
}

#[uniffi::export]
impl CookiesNonceAuthenticationProvider {
    #[uniffi::constructor(name = "new")]
    pub fn new(
        username: String,
        password: String,
        details: AutoDiscoveryAttemptSuccess,
        request_executor: Arc<dyn RequestExecutor>,
    ) -> Self {
        Self {
            site_url: details.api_details.site_url_string(),
            username,
            password,
            request_executor: request_executor.clone(),
            nonce_retrieval: RwLock::new(Some(Arc::new(WpRestNonceRetrieval::new(
                details,
                request_executor.clone(),
            )))),
            auth: RwLock::new(WpAuthentication::None),
        }
    }

    #[uniffi::constructor(name = "with_site_url")]
    pub fn with_site_url(
        url: String,
        username: String,
        password: String,
        request_executor: Arc<dyn RequestExecutor>,
    ) -> Self {
        Self {
            site_url: url,
            username,
            password,
            request_executor,
            nonce_retrieval: RwLock::new(None),
            auth: RwLock::new(WpAuthentication::None),
        }
    }
}

impl CookiesNonceAuthenticationProvider {
    fn get_nonce_retrieval(&self) -> Option<Arc<WpRestNonceRetrieval>> {
        self.nonce_retrieval
            .read()
            .expect("If the lock is poisoned, there isn't much we can do")
            .as_ref()
            .cloned()
    }

    async fn create_nonce_retrieval_if_needed(
        &self,
    ) -> Result<Arc<WpRestNonceRetrieval>, AutoDiscoveryAttemptFailure> {
        if let Some(nonce_retrieval) = self.get_nonce_retrieval() {
            return Ok(nonce_retrieval);
        }

        let client =
            WpLoginClient::new_with_default_middleware_pipeline(self.request_executor.clone());
        let result = client.api_discovery(self.site_url.clone(), None).await;
        let details = match result.combined_result() {
            Ok(details) => details.clone(),
            Err(err) => {
                return Err(err.clone());
            }
        };

        let nonce_retrieval = Arc::new(WpRestNonceRetrieval::new(
            details,
            self.request_executor.clone(),
        ));

        *self
            .nonce_retrieval
            .write()
            .expect("If the lock is poisoned, there isn't much we can do") =
            Some(nonce_retrieval.clone());
        Ok(nonce_retrieval)
    }
}

#[uniffi::export]
#[async_trait::async_trait]
impl WpDynamicAuthenticationProvider for CookiesNonceAuthenticationProvider {
    fn auth(&self) -> WpAuthentication {
        self.auth
            .read()
            .expect("If the lock is poisoned, there isn't much we can do")
            .clone()
    }

    async fn refresh(&self) -> bool {
        let nonce_retrieval = match self.create_nonce_retrieval_if_needed().await {
            Ok(value) => value,
            Err(_) => return false,
        };

        match nonce_retrieval
            .get_nonce(self.username.clone(), self.password.clone())
            .await
        {
            Ok(nonce) => {
                *self
                    .auth
                    .write()
                    .expect("If the lock is poisoned, there isn't much we can do") =
                    WpAuthentication::Nonce { nonce };
                true
            }
            Err(_) => false,
        }
    }
}

impl Debug for CookiesNonceAuthenticationProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CookiesNonceAuthenticationProvider")
            .field("site_url", &self.site_url)
            .field("username", &self.username)
            .finish()
    }
}

#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait WpDynamicAuthenticationProvider: Send + Sync + Debug {
    fn auth(&self) -> WpAuthentication;

    /// Refresh the authentication token. The implementation should only return true
    /// if the authentication was successfully refreshed.
    ///
    /// **Concurrency:** This method may be called concurrently by multiple request
    /// executors. Implementations must handle concurrent calls safely and avoid
    /// unnecessary duplicate refresh operations.
    async fn refresh(&self) -> bool;
}

#[derive(uniffi::Object)]
pub enum WpAuthenticationProvider {
    StaticAuthenticationProvider {
        auth: WpAuthentication,
    },
    DynamicAuthenticationProvider {
        inner: Arc<dyn WpDynamicAuthenticationProvider>,
    },
    Modifiable {
        inner: Arc<ModifiableAuthenticationProvider>,
    },
}

#[uniffi::export]
impl WpAuthenticationProvider {
    #[uniffi::constructor]
    pub fn static_with_username_and_password(username: String, password: String) -> Self {
        Self::StaticAuthenticationProvider {
            auth: WpAuthentication::from_username_and_password(username, password),
        }
    }

    #[uniffi::constructor]
    pub fn static_with_auth(auth: WpAuthentication) -> Self {
        Self::StaticAuthenticationProvider { auth }
    }

    #[uniffi::constructor]
    pub fn dynamic(
        dynamic_authentication_provider: Arc<dyn WpDynamicAuthenticationProvider>,
    ) -> Self {
        Self::DynamicAuthenticationProvider {
            inner: dynamic_authentication_provider,
        }
    }

    #[uniffi::constructor]
    pub fn none() -> Self {
        Self::StaticAuthenticationProvider {
            auth: WpAuthentication::None,
        }
    }

    #[uniffi::constructor]
    pub fn modifiable(modifiable_auth: Arc<ModifiableAuthenticationProvider>) -> Self {
        Self::Modifiable {
            inner: modifiable_auth,
        }
    }
}

impl WpAuthenticationProvider {
    /// The credential currently in use, so callers can tell which authentication
    /// scheme a request was made with (e.g. an application password versus a
    /// bearer token).
    pub(crate) fn current_auth(&self) -> WpAuthentication {
        match self {
            WpAuthenticationProvider::StaticAuthenticationProvider { auth } => auth.clone(),
            WpAuthenticationProvider::DynamicAuthenticationProvider { inner } => inner.auth(),
            WpAuthenticationProvider::Modifiable { inner } => inner.current_auth(),
        }
    }

    pub fn insert_header(&self, headers: &mut HeaderMap) {
        match self {
            WpAuthenticationProvider::StaticAuthenticationProvider { auth } => {
                auth.insert_header(headers)
            }
            WpAuthenticationProvider::DynamicAuthenticationProvider { inner } => {
                inner.auth().insert_header(headers)
            }
            WpAuthenticationProvider::Modifiable { inner } => inner.insert_header(headers),
        }
    }

    /// Returns `true` when this dynamic provider now holds a non-empty credential
    /// different from `failed_auth`.
    pub(crate) fn has_refreshed_auth(&self, failed_auth: &WpAuthentication) -> bool {
        match self {
            WpAuthenticationProvider::DynamicAuthenticationProvider { inner } => {
                let current = inner.auth();
                current != WpAuthentication::None && &current != failed_auth
            }
            WpAuthenticationProvider::StaticAuthenticationProvider { .. }
            | WpAuthenticationProvider::Modifiable { .. } => false,
        }
    }

    pub(crate) async fn refresh_if_needed(&self, failed_auth: &WpAuthentication) -> bool {
        match self {
            WpAuthenticationProvider::StaticAuthenticationProvider { .. }
            | WpAuthenticationProvider::Modifiable { .. } => false,
            WpAuthenticationProvider::DynamicAuthenticationProvider { inner } => {
                // Skip `refresh()` if another in-flight request already rotated the credential.
                if self.has_refreshed_auth(failed_auth) {
                    return true;
                }
                // Also retry if the credential changed before `refresh()` returned `false`
                // (for example, via a concurrent refresh or an out-of-band update).
                inner.refresh().await || self.has_refreshed_auth(failed_auth)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    const NOT_A_REAL_TOKEN: &str = "not-a-real-token";

    fn bearer() -> WpAuthentication {
        WpAuthentication::Bearer {
            token: NOT_A_REAL_TOKEN.to_string(),
        }
    }

    fn authorization_header() -> WpAuthentication {
        WpAuthentication::AuthorizationHeader {
            token: NOT_A_REAL_TOKEN.to_string(),
        }
    }

    fn nonce() -> WpAuthentication {
        WpAuthentication::Nonce {
            nonce: NOT_A_REAL_TOKEN.to_string(),
        }
    }

    #[rstest]
    #[case::bearer(bearer(), r#"Bearer { token: "REDACTED" }"#)]
    #[case::authorization_header(
        authorization_header(),
        r#"AuthorizationHeader { token: "REDACTED" }"#
    )]
    #[case::nonce(nonce(), r#"Nonce { nonce: "REDACTED" }"#)]
    #[case::none(WpAuthentication::None, "None")]
    fn debug_names_the_kind_of_authentication_but_not_the_credential(
        #[case] authentication: WpAuthentication,
        #[case] expected: &str,
    ) {
        assert_eq!(format!("{authentication:?}"), expected);
    }

    #[rstest]
    #[case::bearer(bearer(), "Authorization")]
    #[case::authorization_header(authorization_header(), "Authorization")]
    #[case::nonce(nonce(), "X-WP-Nonce")]
    fn inserted_credentials_are_marked_sensitive(
        #[case] authentication: WpAuthentication,
        #[case] header: &str,
    ) {
        let mut headers = HeaderMap::new();
        authentication.insert_header(&mut headers);
        let value = headers.get(header).expect("the header was inserted");

        assert!(value.is_sensitive());
    }

    #[rstest]
    #[case::bearer(
        WpAuthentication::Bearer { token: "tökén".to_string() },
        "Authorization",
        "Bearer tökén"
    )]
    #[case::authorization_header(
        WpAuthentication::AuthorizationHeader { token: "tökén".to_string() },
        "Authorization",
        "Basic tökén"
    )]
    #[case::nonce(
        WpAuthentication::Nonce { nonce: "\u{FEFF}abc123def0".to_string() },
        "X-WP-Nonce",
        "\u{FEFF}abc123def0"
    )]
    fn credentials_that_arent_ascii_are_inserted_as_utf8(
        #[case] authentication: WpAuthentication,
        #[case] header: &str,
        #[case] expected: &str,
    ) {
        let mut headers = HeaderMap::new();
        authentication.insert_header(&mut headers);
        let value = headers.get(header).expect("the header was inserted");

        assert_eq!(value.as_bytes(), expected.as_bytes());
    }

    mod dynamic_refresh_retry_tests {
        use super::*;
        use crate::{
            WpAppNotifier,
            api_client::{WpApiClient, WpApiClientDelegate},
            api_error::{RequestExecutionError, WpApiError},
            middleware::WpApiMiddlewarePipeline,
            parsed_url::ParsedUrl,
            request::{
                RequestContext, RequestExecutor, RequestMethod, WpMultipartFormRequest,
                WpNetworkHeaderMap, WpNetworkRequest, WpNetworkResponse,
                endpoint::{WpEndpointUrl, WpOrgSiteApiUrlResolver},
            },
            users::UserListParams,
        };
        use std::sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        };

        type RefreshFn = Box<dyn Fn(&RwLock<WpAuthentication>) -> bool + Send + Sync>;
        type ExecuteFn = Box<
            dyn Fn(Arc<WpNetworkRequest>) -> Result<WpNetworkResponse, RequestExecutionError>
                + Send
                + Sync,
        >;

        struct StubDynamicAuthProvider {
            auth: RwLock<WpAuthentication>,
            refresh_calls: AtomicUsize,
            on_refresh: RefreshFn,
        }

        impl Debug for StubDynamicAuthProvider {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct("StubDynamicAuthProvider").finish()
            }
        }

        impl StubDynamicAuthProvider {
            fn new(
                initial: WpAuthentication,
                on_refresh: impl Fn(&RwLock<WpAuthentication>) -> bool + Send + Sync + 'static,
            ) -> Self {
                Self {
                    auth: RwLock::new(initial),
                    refresh_calls: AtomicUsize::new(0),
                    on_refresh: Box::new(on_refresh),
                }
            }

            fn set_auth(&self, auth: WpAuthentication) {
                *self.auth.write().unwrap() = auth;
            }

            fn refresh_calls(&self) -> usize {
                self.refresh_calls.load(Ordering::SeqCst)
            }
        }

        #[async_trait::async_trait]
        impl WpDynamicAuthenticationProvider for StubDynamicAuthProvider {
            fn auth(&self) -> WpAuthentication {
                self.auth.read().unwrap().clone()
            }

            async fn refresh(&self) -> bool {
                self.refresh_calls.fetch_add(1, Ordering::SeqCst);
                (self.on_refresh)(&self.auth)
            }
        }

        #[derive(Debug, Default)]
        struct CountingNotifier {
            notifications: AtomicUsize,
        }

        impl CountingNotifier {
            fn count(&self) -> usize {
                self.notifications.load(Ordering::SeqCst)
            }
        }

        #[async_trait::async_trait]
        impl WpAppNotifier for CountingNotifier {
            async fn requested_with_invalid_authentication(&self, _request_url: String) {
                self.notifications.fetch_add(1, Ordering::SeqCst);
            }
        }

        struct StubExecutor {
            requests: Mutex<Vec<(String, Option<String>)>>,
            on_execute: ExecuteFn,
        }

        impl StubExecutor {
            fn new(
                on_execute: impl Fn(
                    Arc<WpNetworkRequest>,
                ) -> Result<WpNetworkResponse, RequestExecutionError>
                + Send
                + Sync
                + 'static,
            ) -> Self {
                Self {
                    requests: Mutex::new(Vec::new()),
                    on_execute: Box::new(on_execute),
                }
            }

            fn recorded_requests(&self) -> Vec<(String, Option<String>)> {
                self.requests.lock().unwrap().clone()
            }
        }

        #[async_trait::async_trait]
        impl RequestExecutor for StubExecutor {
            async fn execute(
                &self,
                request: Arc<WpNetworkRequest>,
            ) -> Result<WpNetworkResponse, RequestExecutionError> {
                let auth_header = request
                    .header_map
                    .get_str(http::header::AUTHORIZATION.as_str())
                    .map(str::to_owned);
                self.requests
                    .lock()
                    .unwrap()
                    .push((request.url.0.clone(), auth_header));
                (self.on_execute)(request)
            }

            async fn upload(
                &self,
                _request: Arc<WpMultipartFormRequest>,
            ) -> Result<WpNetworkResponse, RequestExecutionError> {
                unimplemented!()
            }

            async fn sleep(&self, _millis: u64) {}

            fn cancel(&self, _context: Arc<RequestContext>) {}
        }

        fn json_response(
            request: &WpNetworkRequest,
            status_code: u32,
            body: &str,
        ) -> WpNetworkResponse {
            WpNetworkResponse {
                body: body.as_bytes().to_vec(),
                status_code,
                response_header_map: Arc::new(WpNetworkHeaderMap::default()),
                request_url: WpEndpointUrl(request.url.0.clone()),
                request_method: RequestMethod::GET,
                request_header_map: request.header_map.clone(),
                response_url: None,
            }
        }

        fn make_client(
            auth_provider: Arc<WpAuthenticationProvider>,
            executor: Arc<StubExecutor>,
            notifier: Arc<CountingNotifier>,
        ) -> WpApiClient {
            let resolver = Arc::new(WpOrgSiteApiUrlResolver::new(Arc::new(
                ParsedUrl::parse("https://example.test/wp-json").unwrap(),
            )));
            let delegate = WpApiClientDelegate {
                auth_provider,
                request_executor: executor,
                middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
                app_notifier: notifier,
                language_provider: None,
            };
            WpApiClient::new(resolver, delegate)
        }

        fn basic_auth(password: &str) -> WpAuthentication {
            WpAuthentication::from_username_and_password("demo".to_string(), password.to_string())
        }

        fn expected_header(auth: &WpAuthentication) -> String {
            let mut headers = HeaderMap::new();
            auth.insert_header(&mut headers);
            headers
                .get(http::header::AUTHORIZATION)
                .unwrap()
                .to_str()
                .unwrap()
                .to_string()
        }

        #[tokio::test]
        async fn late_401_retries_with_rotated_auth_without_calling_refresh() {
            let old_auth = basic_auth("old-password");
            let new_auth = basic_auth("new-password");
            let new_header = expected_header(&new_auth);

            let dynamic_provider = Arc::new(StubDynamicAuthProvider::new(old_auth, |_| {
                panic!("refresh() should not be called when auth already rotated")
            }));
            let provider_for_exec = dynamic_provider.clone();
            let new_auth_for_exec = new_auth.clone();
            let executor = Arc::new(StubExecutor::new(move |request| {
                let auth_header = request
                    .header_map
                    .get_str(http::header::AUTHORIZATION.as_str());
                if auth_header == Some(new_header.as_str()) {
                    Ok(json_response(&request, 200, "[]"))
                } else {
                    // Another request rotated the credential while this 401 was in flight.
                    provider_for_exec.set_auth(new_auth_for_exec.clone());
                    Ok(json_response(
                        &request,
                        401,
                        r#"{"code":"rest_not_logged_in","message":"Unauthorized","data":{"status":401}}"#,
                    ))
                }
            }));
            let notifier = Arc::new(CountingNotifier::default());
            let client = make_client(
                Arc::new(WpAuthenticationProvider::dynamic(dynamic_provider.clone())),
                executor.clone(),
                notifier.clone(),
            );

            let response = client
                .users()
                .list_with_embed_context(&UserListParams::default())
                .await
                .expect("retry with rotated auth should succeed");

            assert!(response.data.is_empty());
            assert_eq!(dynamic_provider.refresh_calls(), 0);
            assert_eq!(notifier.count(), 0);
            assert_eq!(executor.recorded_requests().len(), 2);
        }

        #[tokio::test]
        async fn late_forbidden_context_401_retries_without_introspect_or_refresh() {
            let old_auth = basic_auth("old-password");
            let new_auth = basic_auth("new-password");
            let new_header = expected_header(&new_auth);

            let dynamic_provider = Arc::new(StubDynamicAuthProvider::new(old_auth, |_| {
                panic!("refresh() should not be called when auth already rotated")
            }));
            let provider_for_exec = dynamic_provider.clone();
            let new_auth_for_exec = new_auth.clone();
            let executor = Arc::new(StubExecutor::new(move |request| {
                assert!(
                    !request.url.0.contains("/introspect"),
                    "should not introspect when credential already rotated"
                );
                let auth_header = request
                    .header_map
                    .get_str(http::header::AUTHORIZATION.as_str());
                if auth_header == Some(new_header.as_str()) {
                    Ok(json_response(&request, 200, "[]"))
                } else {
                    provider_for_exec.set_auth(new_auth_for_exec.clone());
                    Ok(json_response(
                        &request,
                        401,
                        r#"{"code":"rest_forbidden_context","message":"Forbidden","data":{"status":401}}"#,
                    ))
                }
            }));
            let notifier = Arc::new(CountingNotifier::default());
            let client = make_client(
                Arc::new(WpAuthenticationProvider::dynamic(dynamic_provider.clone())),
                executor.clone(),
                notifier.clone(),
            );

            let response = client
                .users()
                .list_with_embed_context(&UserListParams::default())
                .await
                .expect("retry with rotated auth should succeed");

            assert!(response.data.is_empty());
            assert_eq!(dynamic_provider.refresh_calls(), 0);
            assert_eq!(notifier.count(), 0);
            assert_eq!(executor.recorded_requests().len(), 2);
        }

        #[tokio::test]
        async fn retries_when_refresh_returns_false_after_concurrent_auth_rotation() {
            let old_auth = basic_auth("old-password");
            let new_auth = basic_auth("new-password");
            let new_header = expected_header(&new_auth);
            let new_auth_for_refresh = new_auth.clone();

            let dynamic_provider = Arc::new(StubDynamicAuthProvider::new(old_auth, move |auth| {
                // Simulate auth rotating during refresh while the provider returns `false`.
                *auth.write().unwrap() = new_auth_for_refresh.clone();
                false
            }));
            let executor = Arc::new(StubExecutor::new(move |request| {
                let auth_header = request
                    .header_map
                    .get_str(http::header::AUTHORIZATION.as_str());
                if auth_header == Some(new_header.as_str()) {
                    Ok(json_response(&request, 200, "[]"))
                } else {
                    Ok(json_response(
                        &request,
                        401,
                        r#"{"code":"rest_not_logged_in","message":"Unauthorized","data":{"status":401}}"#,
                    ))
                }
            }));
            let notifier = Arc::new(CountingNotifier::default());
            let client = make_client(
                Arc::new(WpAuthenticationProvider::dynamic(dynamic_provider.clone())),
                executor.clone(),
                notifier.clone(),
            );

            let response = client
                .users()
                .list_with_embed_context(&UserListParams::default())
                .await
                .expect("retry should succeed when credential rotated");

            assert!(response.data.is_empty());
            assert_eq!(dynamic_provider.refresh_calls(), 1);
            assert_eq!(notifier.count(), 0);
            assert_eq!(executor.recorded_requests().len(), 2);
        }

        #[tokio::test]
        async fn does_not_retry_when_refresh_clears_auth_to_none() {
            let old_auth = basic_auth("old-password");

            let dynamic_provider = Arc::new(StubDynamicAuthProvider::new(old_auth, |auth| {
                *auth.write().unwrap() = WpAuthentication::None;
                false
            }));
            let executor = Arc::new(StubExecutor::new(|request| {
                Ok(json_response(
                    &request,
                    401,
                    r#"{"code":"rest_not_logged_in","message":"Unauthorized","data":{"status":401}}"#,
                ))
            }));
            let notifier = Arc::new(CountingNotifier::default());
            let client = make_client(
                Arc::new(WpAuthenticationProvider::dynamic(dynamic_provider.clone())),
                executor.clone(),
                notifier.clone(),
            );

            let err = client
                .users()
                .list_with_embed_context(&UserListParams::default())
                .await
                .expect_err("request should fail without retrying");

            assert!(matches!(err, WpApiError::WpError { .. }));
            assert_eq!(dynamic_provider.refresh_calls(), 1);
            assert_eq!(notifier.count(), 1);
            assert_eq!(executor.recorded_requests().len(), 1);
        }

        #[tokio::test]
        async fn notifies_once_when_retry_with_rotated_auth_also_returns_401() {
            let old_auth = basic_auth("old-password");
            let new_auth = basic_auth("new-password");

            let dynamic_provider = Arc::new(StubDynamicAuthProvider::new(old_auth, |_| {
                panic!("refresh() should not be called when auth already rotated")
            }));
            let provider_for_exec = dynamic_provider.clone();
            let new_auth_for_exec = new_auth.clone();
            let executor = Arc::new(StubExecutor::new(move |request| {
                provider_for_exec.set_auth(new_auth_for_exec.clone());
                Ok(json_response(
                    &request,
                    401,
                    r#"{"code":"rest_not_logged_in","message":"Unauthorized","data":{"status":401}}"#,
                ))
            }));
            let notifier = Arc::new(CountingNotifier::default());
            let client = make_client(
                Arc::new(WpAuthenticationProvider::dynamic(dynamic_provider.clone())),
                executor.clone(),
                notifier.clone(),
            );

            let err = client
                .users()
                .list_with_embed_context(&UserListParams::default())
                .await
                .expect_err("second 401 should fail");

            assert!(matches!(err, WpApiError::WpError { .. }));
            assert_eq!(dynamic_provider.refresh_calls(), 0);
            assert_eq!(notifier.count(), 1);
            assert_eq!(executor.recorded_requests().len(), 2);
        }
    }
}
