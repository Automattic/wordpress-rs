use http::{HeaderMap, HeaderValue};
use std::fmt::Debug;
use std::sync::{Arc, RwLock};

use crate::log_redaction::REDACTED_VALUE;
use crate::login::url_discovery::AutoDiscoveryAttemptFailure;
use crate::prelude::WpLoginClient;
use crate::{
    login::{nonce::WpRestNonceRetrieval, url_discovery::AutoDiscoveryAttemptSuccess},
    request::RequestExecutor,
};

// Has custom `Debug` trait implementation, which leaves out the credential
#[derive(Clone, uniffi::Enum)]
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
                let mut value = HeaderValue::from_str(&format!("Basic {token}"))
                .expect("It shouldn't be possible to build WpAuthentication::AuthorizationHeader with an invalid token");
                value.set_sensitive(true);
                headers.insert(http::header::AUTHORIZATION, value);
            }
            Self::Bearer { token } => {
                let mut value = HeaderValue::from_str(&format!("Bearer {token}")).expect("It shouldn't be possible to build WpAuthentication::Bearer with an invalid token");
                value.set_sensitive(true);
                headers.insert(http::header::AUTHORIZATION, value);
            }
            Self::Nonce { nonce } => {
                let mut value = HeaderValue::from_str(nonce).expect("It shouldn't be possible to build WpAuthentication::Nonce with an invalid nonce");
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

    /// Inserts the `Authorization` header only when the credential is a bearer token, such as a
    /// WordPress.com account's. Returns whether it did. Use it for requests that must never carry
    /// a self-hosted site's password or nonce.
    pub fn insert_bearer_header(&self, headers: &mut HeaderMap) -> bool {
        let auth = self.current_auth();
        let is_bearer = matches!(auth, WpAuthentication::Bearer { .. });
        if is_bearer {
            auth.insert_header(headers);
        }
        is_bearer
    }

    /// Returns a provider that passes on `provider`'s credential only while it's a bearer token,
    /// such as a WordPress.com account's, and otherwise sends none. Requests made with it never
    /// carry a self-hosted site's password or nonce.
    pub fn bearer_only(provider: Arc<WpAuthenticationProvider>) -> Self {
        Self::DynamicAuthenticationProvider {
            inner: Arc::new(BearerOnly(provider)),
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

    pub(crate) async fn refresh(&self) -> bool {
        match self {
            WpAuthenticationProvider::StaticAuthenticationProvider { .. } => false,
            WpAuthenticationProvider::DynamicAuthenticationProvider { inner } => {
                inner.refresh().await
            }
            WpAuthenticationProvider::Modifiable { .. } => false,
        }
    }
}

struct BearerOnly(Arc<WpAuthenticationProvider>);

impl Debug for BearerOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BearerOnly")
    }
}

#[async_trait::async_trait]
impl WpDynamicAuthenticationProvider for BearerOnly {
    fn auth(&self) -> WpAuthentication {
        match self.0.current_auth() {
            bearer @ WpAuthentication::Bearer { .. } => bearer,
            _ => WpAuthentication::None,
        }
    }

    async fn refresh(&self) -> bool {
        matches!(self.0.current_auth(), WpAuthentication::Bearer { .. }) && self.0.refresh().await
    }
}

#[cfg(test)]
mod bearer_only_tests {
    use super::*;

    fn header(auth: WpAuthentication) -> Option<String> {
        let provider = WpAuthenticationProvider::bearer_only(Arc::new(
            WpAuthenticationProvider::static_with_auth(auth),
        ));
        let mut headers = HeaderMap::new();
        provider.insert_header(&mut headers);
        assert!(headers.get("X-WP-Nonce").is_none());
        headers
            .get(http::header::AUTHORIZATION)
            .map(|value| value.to_str().unwrap().to_string())
    }

    #[test]
    fn passes_on_a_bearer_token() {
        assert_eq!(
            header(WpAuthentication::Bearer {
                token: "token".to_string()
            }),
            Some("Bearer token".to_string())
        );
    }

    #[test]
    fn sends_nothing_for_other_credentials() {
        assert_eq!(
            header(WpAuthentication::from_username_and_password(
                "user".to_string(),
                "password".to_string()
            )),
            None
        );
        assert_eq!(
            header(WpAuthentication::Nonce {
                nonce: "nonce".to_string()
            }),
            None
        );
        assert_eq!(header(WpAuthentication::None), None);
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
}
