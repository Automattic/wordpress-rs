//! Downloading remote images for the apps' image views, with the rules in
//! [`wp_api::image_request`]: Photon for public images, the account's token for private
//! WordPress.com images, and the proxy for private Atomic sites.

use futures::future::{AbortHandle, BoxFuture, FutureExt, Shared, WeakShared, abortable};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use url::Url;
use wp_api::api_client::WpApiClientDelegate;
use wp_api::auth::WpAuthenticationProvider;
use wp_api::image_request::{ImageRequest, ImageSite, image_request, may_send_wpcom_token};
use wp_api::photon::{PhotonOptions, is_mshots_url, is_photon_url};
use wp_api::prelude::{RequestExecutionError, WpApiError};
use wp_api::request::endpoint::WpEndpointUrl;
use wp_api::request::{
    NetworkRequestAccessor, RequestContext, RequestExecutor, WpNetworkRequest, WpNetworkResponse,
};
use wp_api::wp_com::client::WpComApiClient;
use wp_api::wp_com::sites::WpComSiteIdentifier;

/// How long to wait before each retry while mShots makes a screenshot, in milliseconds: about 30
/// seconds in all. Making one took between 10 and 20 seconds in testing.
const MSHOTS_RETRY_WAITS: &[u64] = &[1_000, 2_000, 3_000, 5_000, 8_000, 13_000];

/// The path mShots redirects to while a screenshot is being made. It serves a placeholder GIF.
const MSHOTS_PLACEHOLDER_PATH: &str = "/mshots/v1/default";

/// An image's bytes, as the server sent them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageData {
    pub bytes: Vec<u8>,
    /// The `Content-Type` the server sent, such as `image/jpeg`.
    pub content_type: Option<String>,
}

#[allow(clippy::large_enum_variant)] // Boxing doesn't cross the FFI boundary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum ImageError {
    /// The request didn't get a response, for example because the device is offline.
    #[error("{0}")]
    RequestFailed(RequestExecutionError),

    /// The server answered with a status other than 2xx.
    #[error("The server answered the image request with status {status_code}.")]
    UnexpectedStatus { status_code: u32 },

    /// mShots was still making the site screenshot after every retry.
    #[error("The site screenshot wasn't ready after waiting for it.")]
    ScreenshotNotReady,

    /// The caller cancelled the call through its [`ImageFetchCancellation`].
    #[error("The image download was cancelled.")]
    Cancelled,
}

/// Cancels one [`ImageClient::fetch_cancellable`] call. Create one per call.
#[derive(Debug, Default, uniffi::Object)]
pub struct ImageFetchCancellation {
    state: Mutex<CancellationState>,
}

#[derive(Debug, Default)]
struct CancellationState {
    cancelled: bool,
    handle: Option<AbortHandle>,
}

#[uniffi::export]
impl ImageFetchCancellation {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the call return [`ImageError::Cancelled`]. The download stops unless another caller
    /// is waiting for it too.
    pub fn cancel(&self) {
        let mut state = self.state.lock().expect("cancellation lock poisoned");
        state.cancelled = true;
        if let Some(handle) = &state.handle {
            handle.abort();
        }
    }
}

impl ImageFetchCancellation {
    fn register(&self, handle: AbortHandle) {
        let mut state = self.state.lock().expect("cancellation lock poisoned");
        if state.cancelled {
            handle.abort();
        }
        state.handle = Some(handle);
    }
}

type DownloadResult = Result<Arc<ImageData>, ImageError>;
type Download = Shared<BoxFuture<'static, DownloadResult>>;

/// Downloads remote images. Callers decode the bytes and keep their own memory cache.
///
/// Create one per WordPress.com account, or one with no authentication when signed out, and
/// share it: it remembers what it learns about each site, and callers that ask for the same image
/// at the same time share one download.
#[derive(uniffi::Object)]
pub struct ImageClient {
    executor: Arc<dyn RequestExecutor>,
    auth: Arc<WpAuthenticationProvider>,
    wpcom: WpComApiClient,
    /// What each host turned out to be, by lowercase host.
    sites: Mutex<HashMap<String, ImageSite>>,
    /// The first image on each host that Photon answered 404 for but that loaded directly, by
    /// lowercase host.
    photon_misses: Mutex<HashMap<String, String>>,
    /// Downloads in progress, so callers asking for the same request share one. Weak, so a
    /// download every caller has given up on is dropped and cancelled.
    downloads: Mutex<HashMap<ImageRequestKey, WeakShared<BoxFuture<'static, DownloadResult>>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ImageRequestKey {
    url: String,
    sends_wpcom_token: bool,
}

impl From<&ImageRequest> for ImageRequestKey {
    fn from(request: &ImageRequest) -> Self {
        Self {
            url: request.url.clone(),
            sends_wpcom_token: request.sends_wpcom_token,
        }
    }
}

#[uniffi::export]
impl ImageClient {
    /// `delegate`'s authentication is only sent to WordPress.com, and only when it's a bearer
    /// token.
    #[uniffi::constructor]
    pub fn new(delegate: WpApiClientDelegate) -> Self {
        Self {
            executor: delegate.request_executor.clone(),
            auth: delegate.auth_provider.clone(),
            // Site lookups go to WordPress.com, so they must never carry a self-hosted site's
            // password or nonce.
            wpcom: WpComApiClient::new(WpApiClientDelegate {
                auth_provider: Arc::new(WpAuthenticationProvider::bearer_only(
                    delegate.auth_provider.clone(),
                )),
                ..delegate
            }),
            sites: Mutex::default(),
            photon_misses: Mutex::default(),
            downloads: Mutex::default(),
        }
    }

    /// Downloads `image_url`, resized to `options` where the server can resize it.
    ///
    /// Pass `site` when the caller knows which kind of site the image belongs to. When it's
    /// `None`, the client works it out: an image Photon can't read is looked up once, by its host,
    /// and the answer is remembered.
    ///
    /// Cancelling the call cancels the download, unless another caller is waiting for it too.
    pub async fn fetch(
        &self,
        image_url: String,
        options: PhotonOptions,
        site: Option<ImageSite>,
    ) -> Result<ImageData, ImageError> {
        let host = Url::parse(&image_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        let known = site.is_some();
        let site = site
            .or_else(|| host.as_ref().and_then(|host| self.remembered_site(host)))
            .unwrap_or_else(|| default_site(host.as_deref()));

        let request = image_request(image_url.clone(), options.clone(), site.clone());
        let result = self.download(&request).await;

        if !is_photon_url(request.url.clone()) {
            return result.map(unwrap_shared);
        }
        let photon_status = match &result {
            Err(ImageError::UnexpectedStatus { status_code }) => *status_code,
            _ => return result.map(unwrap_shared),
        };
        match (photon_status, host) {
            // Photon can't read the image: the site may be private.
            (403, Some(host)) if !known => {
                let site = self.look_up_site(&host).await;
                if site != ImageSite::Public {
                    let request = image_request(image_url, options, site);
                    return self.download(&request).await.map(unwrap_shared);
                }
                result.map(unwrap_shared)
            }
            // Photon answers 404 both when the image is missing and when it can't reach the host,
            // such as a site on a local network.
            (404, host) => {
                let direct = self.load_directly(image_url.clone(), options).await;
                if let (Ok(_), Some(host), false) = (&direct, host, known) {
                    self.record_photon_miss(host, image_url);
                }
                direct.map(unwrap_shared)
            }
            // Photon reached the host but couldn't use its answer (a TLS error, a timeout, a server
            // error, a file it can't read or a rate limit on Photon's servers), or Photon failed.
            // Only this image skips Photon.
            (400 | 429 | 500..=599, _) => self
                .load_directly(image_url, options)
                .await
                .map(unwrap_shared),
            _ => result.map(unwrap_shared),
        }
    }

    /// The same as [`ImageClient::fetch`], for platforms whose async calls can't be cancelled by
    /// dropping them. Calling `cancellation.cancel()` ends the call with
    /// [`ImageError::Cancelled`].
    pub async fn fetch_cancellable(
        &self,
        image_url: String,
        options: PhotonOptions,
        site: Option<ImageSite>,
        cancellation: Arc<ImageFetchCancellation>,
    ) -> Result<ImageData, ImageError> {
        let (fetch, handle) = abortable(self.fetch(image_url, options, site));
        cancellation.register(handle);
        fetch.await.unwrap_or(Err(ImageError::Cancelled))
    }
}

impl ImageClient {
    /// Downloads `image_url` itself, without Photon or the token.
    async fn load_directly(&self, image_url: String, options: PhotonOptions) -> DownloadResult {
        let request = image_request(image_url, options, ImageSite::PrivateSelfHosted);
        self.download(&request).await
    }

    /// Remembers that Photon can't reach `host` once a second image on it loaded directly after
    /// a Photon 404. One image isn't enough: Photon briefly caches a 404, such as for an image
    /// asked for before its upload finished.
    fn record_photon_miss(&self, host: String, image_url: String) {
        let mut misses = self
            .photon_misses
            .lock()
            .expect("photon misses lock poisoned");
        match misses.get(&host) {
            Some(first) if *first != image_url => {
                misses.remove(&host);
                drop(misses);
                self.remember_site(host, ImageSite::PrivateSelfHosted);
            }
            Some(_) => {}
            None => {
                misses.insert(host, image_url);
            }
        }
    }

    fn remember_site(&self, host: String, site: ImageSite) {
        self.sites
            .lock()
            .expect("sites lock poisoned")
            .insert(host, site);
    }

    fn remembered_site(&self, host: &str) -> Option<ImageSite> {
        self.sites
            .lock()
            .expect("sites lock poisoned")
            .get(host)
            .cloned()
    }

    /// Looks up the site at `host` on WordPress.com. Remembers the answer unless the lookup itself
    /// failed, so a dropped connection is retried next time.
    async fn look_up_site(&self, host: &str) -> ImageSite {
        let identifier = WpComSiteIdentifier::Slug {
            value: host.to_owned(),
        };
        let (site, definite) = match self.wpcom.sites().get_site(&identifier).await {
            Ok(response) => {
                let site = response.data;
                let kind = if site.is_private && site.is_wpcom_atomic {
                    ImageSite::PrivateAtomic {
                        site_id: site.id.0,
                        site_host: host.to_owned(),
                    }
                } else {
                    // A public site whose images Photon refuses, or a private site with no proxy.
                    ImageSite::PrivateSelfHosted
                };
                (kind, true)
            }
            // Not a WordPress.com or Jetpack site, or one this account can't see.
            Err(error)
                if !matches!(error, WpApiError::RequestExecutionFailed { .. })
                    && matches!(error.status_code(), Some(403 | 404)) =>
            {
                (ImageSite::PrivateSelfHosted, true)
            }
            Err(_) => (ImageSite::PrivateSelfHosted, false),
        };
        if definite {
            self.sites
                .lock()
                .expect("sites lock poisoned")
                .insert(host.to_owned(), site.clone());
        }
        site
    }

    /// Joins the download for `request` if one is in progress, or starts it.
    async fn download(&self, request: &ImageRequest) -> DownloadResult {
        let key = ImageRequestKey::from(request);
        let download: Download = {
            let mut downloads = self.downloads.lock().expect("downloads lock poisoned");
            match downloads.get(&key).and_then(WeakShared::upgrade) {
                Some(download) => download,
                None => {
                    let download =
                        run_download(self.executor.clone(), self.auth.clone(), request.clone())
                            .boxed()
                            .shared();
                    if let Some(weak) = download.downgrade() {
                        downloads.insert(key.clone(), weak);
                    }
                    download
                }
            }
        };
        let result = download.await;
        self.downloads
            .lock()
            .expect("downloads lock poisoned")
            .retain(|_, weak| {
                weak.upgrade()
                    .is_some_and(|download| download.peek().is_none())
            });
        result
    }
}

fn unwrap_shared(data: Arc<ImageData>) -> ImageData {
    Arc::unwrap_or_clone(data)
}

/// The site to assume for a host nothing is known about. `*.wordpress.com` images load from their
/// own host with the token whether the site is public or private, so no lookup is needed.
fn default_site(host: Option<&str>) -> ImageSite {
    match host {
        Some(host) if host == "wordpress.com" || host.ends_with(".wordpress.com") => {
            ImageSite::PrivateWpCom
        }
        _ => ImageSite::Public,
    }
}

async fn run_download(
    executor: Arc<dyn RequestExecutor>,
    auth: Arc<WpAuthenticationProvider>,
    request: ImageRequest,
) -> DownloadResult {
    let sender = Sender::new(executor, auth);
    let response = if is_mshots_url(request.url.clone()) {
        sender.wait_for_screenshot(&request.url).await?
    } else {
        sender.send(&request.url, request.sends_wpcom_token).await?
    };
    let response = sender.resend_after_redirect(&request, response).await?;
    sender.finish();
    image_data(response).map(Arc::new)
}

/// Sends a download's requests, and cancels the one in flight if the download is dropped.
struct Sender {
    executor: Arc<dyn RequestExecutor>,
    auth: Arc<WpAuthenticationProvider>,
    context: Arc<RequestContext>,
    finished: bool,
}

impl Sender {
    fn new(executor: Arc<dyn RequestExecutor>, auth: Arc<WpAuthenticationProvider>) -> Self {
        Self {
            executor,
            auth,
            context: Arc::new(RequestContext::new()),
            finished: false,
        }
    }

    fn finish(mut self) {
        self.finished = true;
    }

    async fn send(&self, url: &str, with_token: bool) -> Result<WpNetworkResponse, ImageError> {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            http::header::ACCEPT,
            http::HeaderValue::from_static("image/*"),
        );
        if with_token && may_send_wpcom_token(url.to_owned()) {
            self.auth.insert_bearer_header(&mut headers);
        }
        let request = WpNetworkRequest::get_with_headers(WpEndpointUrl(url.to_owned()), headers);
        self.context.add_request_id(request.request_id());
        self.executor
            .execute(Arc::new(request))
            .await
            .map_err(ImageError::RequestFailed)
    }

    /// Asks again until mShots stops sending its placeholder, waiting longer each time.
    async fn wait_for_screenshot(&self, url: &str) -> Result<WpNetworkResponse, ImageError> {
        let response = self.send(url, false).await?;
        if !is_screenshot_placeholder(&response) {
            return Ok(response);
        }
        for wait in MSHOTS_RETRY_WAITS {
            self.executor.sleep(*wait).await;
            let response = self.send(url, false).await?;
            if !is_screenshot_placeholder(&response) {
                return Ok(response);
            }
        }
        Err(ImageError::ScreenshotNotReady)
    }

    /// Some request executors drop the token when a request is redirected, even from one
    /// WordPress.com host to another: a private site's `files.wordpress.com` URL redirects to the
    /// site's own host and then answers 403. Asks the final URL again, with the token.
    async fn resend_after_redirect(
        &self,
        request: &ImageRequest,
        response: WpNetworkResponse,
    ) -> Result<WpNetworkResponse, ImageError> {
        let redirected_to = response
            .response_url
            .as_ref()
            .filter(|final_url| final_url.0 != request.url)
            .map(|final_url| final_url.0.clone());
        match redirected_to {
            Some(final_url)
                if response.status_code == 403
                    && request.sends_wpcom_token
                    && may_send_wpcom_token(final_url.clone()) =>
            {
                self.send(&final_url, true).await
            }
            _ => Ok(response),
        }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        if !self.finished {
            self.executor.cancel(self.context.clone());
        }
    }
}

/// mShots redirects to a placeholder while it makes a screenshot, and sometimes answers 403.
/// Without the final URL, the placeholder is recognised by being a GIF: screenshots are JPEGs.
fn is_screenshot_placeholder(response: &WpNetworkResponse) -> bool {
    if response.status_code == 403 {
        return true;
    }
    match &response.response_url {
        Some(final_url) => Url::parse(&final_url.0)
            .is_ok_and(|url| url.path().trim_end_matches('/') == MSHOTS_PLACEHOLDER_PATH),
        None => content_type(response).is_some_and(|content_type| content_type == "image/gif"),
    }
}

fn content_type(response: &WpNetworkResponse) -> Option<String> {
    response
        .response_header_map
        .to_header_map()
        .get(http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(';').next().unwrap_or(value).trim().to_owned())
}

fn image_data(response: WpNetworkResponse) -> Result<ImageData, ImageError> {
    if !(200..300).contains(&response.status_code) {
        return Err(ImageError::UnexpectedStatus {
            status_code: response.status_code,
        });
    }
    Ok(ImageData {
        content_type: content_type(&response),
        bytes: response.body,
    })
}

#[cfg(test)]
mod tests;
