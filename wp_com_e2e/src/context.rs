use async_trait::async_trait;
use integration_test_credentials::WpComTestCredentials;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};
use std::time::Duration;
use tokio::runtime::Runtime;
use wp_api::{
    prelude::*,
    wp_com::{WpComSiteId, client::WpComApiClient},
};
use wp_mobile::service::WpService;
use wp_mobile::service::sites::SiteInfo;
use wp_mobile_cache::WpApiCache;

pub struct TestContext {
    pub client: WpComApiClient,
    pub delegate: WpApiClientDelegate,
    pub service: WpService,
    pub site_id: WpComSiteId,
    pub token: String,
    pub runtime: Runtime,
    pub locks: AccountLocks,
}

/// Account state that some trials change and then restore, while others read it and expect exact
/// values. CI runs all trials at once, so a trial that changes some state holds its lock for
/// writing for the whole trial, and a trial whose checks that change would break holds it for
/// reading. A trial that needs several locks takes them at its start, in the order of these
/// fields, so no two trials wait on each other.
#[derive(Default)]
pub struct AccountLocks {
    /// The sites the account follows, which make up the Following stream.
    pub follows: RwLock<()>,
}

/// Locks account state for a trial that reads it and expects it not to change. A lock left
/// poisoned by a trial that panicked says nothing about the next trial, so it's taken anyway.
pub fn reading(lock: &RwLock<()>) -> RwLockReadGuard<'_, ()> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
struct EmptyAppNotifier;

#[async_trait]
impl WpAppNotifier for EmptyAppNotifier {
    async fn requested_with_invalid_authentication(&self, _request_url: String) {
        // no-op
    }
}

impl TestContext {
    pub fn new(token: String) -> Self {
        let runtime = Runtime::new().expect("Failed to create Tokio runtime");

        let delegate = WpApiClientDelegate {
            auth_provider: WpAuthenticationProvider::static_with_auth(WpAuthentication::Bearer {
                token: token.clone(),
            })
            .into(),
            request_executor: Arc::new(ReqwestRequestExecutor::new(false, Duration::from_secs(60))),
            middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
            app_notifier: Arc::new(EmptyAppNotifier),
            language_provider: None,
        };

        let client = WpComApiClient::new(delegate.clone());

        let site_id = WpComTestCredentials::instance().site_id;
        // Use a test site on the test account used in CI.
        let site_id = if site_id == 0 { 229889220 } else { site_id };

        let cache = Arc::new(WpApiCache::new(None).expect("Failed to create in-memory cache"));
        cache
            .perform_migrations()
            .expect("Migrations should succeed");

        let service = WpService::new(
            SiteInfo::WordPressCom {
                site_id: WpComSiteId(site_id),
            },
            delegate.clone(),
            cache.clone(),
        )
        .expect("Failed to create WpService");

        Self {
            client,
            delegate,
            service,
            site_id: WpComSiteId(site_id),
            token,
            runtime,
            locks: AccountLocks::default(),
        }
    }
}
