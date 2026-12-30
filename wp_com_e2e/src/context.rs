use async_trait::async_trait;
use integration_test_credentials::WpComTestCredentials;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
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
    /// The sites the account follows and blocks (a blocked site reads as not followed), which
    /// make up the Following stream.
    pub follows: RwLock<()>,
    /// The seen state of the account's followed posts. Trials that change it may pick the same
    /// post.
    pub seen: Mutex<()>,
}

/// Locks account state for a trial that changes it. A lock left poisoned by a trial that panicked
/// says nothing about the next trial, so it's taken anyway.
pub fn changing(lock: &RwLock<()>) -> RwLockWriteGuard<'_, ()> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

/// Locks account state for a trial that reads it and expects it not to change.
pub fn reading(lock: &RwLock<()>) -> RwLockReadGuard<'_, ()> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

/// Locks account state that only the trials that change it use.
pub fn alone(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many times [`read_back`] reads, and how long it waits between reads.
const READ_BACK_TRIES: u32 = 5;
const READ_BACK_PAUSE: Duration = Duration::from_secs(2);

/// Reads back a change, reading again until `shows_it` accepts the result.
///
/// Right after a change, a read can still return what the server had before: seen marks have read
/// back stale right after a change, and then caught up. So the read is repeated,
/// [`READ_BACK_PAUSE`] apart, until `shows_it` accepts it or it has been tried
/// [`READ_BACK_TRIES`] times. The last result is returned either way, so the trial can compare it
/// and fail with its own message. A read that fails isn't retried: its error is returned.
pub async fn read_back<T>(
    mut read: impl AsyncFnMut() -> Result<T, libtest_mimic::Failed>,
    shows_it: impl Fn(&T) -> bool,
) -> Result<T, libtest_mimic::Failed> {
    let mut answer = read().await?;
    for _ in 1..READ_BACK_TRIES {
        if shows_it(&answer) {
            break;
        }
        tokio::time::sleep(READ_BACK_PAUSE).await;
        answer = read().await?;
    }
    Ok(answer)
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
            language_provider: Arc::new(WpLanguagePreference::server_default()),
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
