//! Downloading remote images for the apps' image views, with the rules in
//! [`wp_api::image_request`]: Photon for public images, the account's token for private
//! WordPress.com images, and the proxy for private Atomic sites.

use crate::service::sites::SiteInfo;
use disk_cache::{CacheKey, ImageCacheError, ImageDiskCache, account_folder};
use futures::future::{AbortHandle, BoxFuture, FutureExt, Shared, WeakShared, abortable};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;
use wp_api::api_client::WpApiClientDelegate;
use wp_api::auth::WpAuthenticationProvider;
use wp_api::image_format::{ImageFileFormat, ImageFileInfo, read_image_file_info_at};
use wp_api::image_request::{
    ImageRequest, ImageSite, PhotonFormat, image_request, wpcom_token_url,
};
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

/// A downloaded image: the file holding it, as the server sent it, and what its bytes say about
/// it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageData {
    /// The image file, in the disk cache's folder. It isn't evicted for at least a minute, so
    /// open it straight away. Don't move, change or delete it: it may be the cached copy.
    /// [`ImageDiskCache::clear`] and [`ImageDiskCache::clear_site`] delete it whenever they run.
    pub path: String,
    pub format: ImageFileFormat,
    /// Whether the image has more than one frame, so the view should animate it.
    pub is_animated: bool,
}

impl ImageData {
    fn new(path: &Path, info: ImageFileInfo) -> Self {
        Self {
            path: path.to_string_lossy().into_owned(),
            format: info.format,
            is_animated: info.is_animated,
        }
    }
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

    /// The server answered with something other than an image the apps can show, such as a
    /// login page or an SVG.
    #[error("The server's answer to the image request wasn't an image.")]
    NotAnImage,

    /// The downloaded file couldn't be read back to check it's an image.
    #[error("The downloaded image couldn't be read: {reason}")]
    FileUnreadable { reason: String },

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

type DownloadResult = Result<Arc<DownloadedFile>, ImageError>;
type Download = Shared<BoxFuture<'static, DownloadResult>>;

/// Downloads remote images into the disk cache's folder. Callers decode the files and keep their
/// own memory cache.
///
/// Create one per WordPress.com account, or one with no authentication when signed out, and
/// share it: it remembers what it learns about each site, and callers that ask for the same image
/// at the same time share one download.
#[derive(uniffi::Object)]
pub struct ImageClient {
    loader: Arc<Loader>,
    format: PhotonFormat,
}

/// The state every client made from one [`ImageClient::new`] shares.
struct Loader {
    executor: Arc<dyn RequestExecutor>,
    disk_cache: Arc<ImageDiskCache>,
    auth: Arc<WpAuthenticationProvider>,
    wpcom: WpComApiClient,
    /// What each host turned out to be, by lowercase host.
    sites: Mutex<HashMap<String, ImageSite>>,
    /// Downloads in progress, so callers asking for the same request share one. Weak, so a
    /// download every caller has given up on is dropped and cancelled.
    downloads: Mutex<HashMap<ImageRequestKey, WeakShared<BoxFuture<'static, DownloadResult>>>>,
    /// Holds the cache folder of a client made by `uncached`.
    #[cfg(test)]
    _folder: Option<tempfile::TempDir>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ImageRequestKey {
    url: String,
    sends_wpcom_token: bool,
    accept: String,
}

impl From<&ImageRequest> for ImageRequestKey {
    fn from(request: &ImageRequest) -> Self {
        Self {
            url: request.url.clone(),
            sends_wpcom_token: request.sends_wpcom_token,
            accept: request.accept.clone(),
        }
    }
}

#[uniffi::export]
impl ImageClient {
    /// Downloads images into `disk_cache`'s folder and keeps them there. `delegate`'s
    /// authentication is only sent to WordPress.com, and only when it's a bearer token.
    #[uniffi::constructor]
    pub fn new(delegate: WpApiClientDelegate, disk_cache: Arc<ImageDiskCache>) -> Self {
        let loader = Loader {
            executor: delegate.request_executor.clone(),
            disk_cache,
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
            downloads: Mutex::default(),
            #[cfg(test)]
            _folder: None,
        };
        Self {
            loader: Arc::new(loader),
            format: PhotonFormat::default(),
        }
    }

    /// Returns a client that asks Photon for images in `format`. A new client asks for
    /// [`PhotonFormat::Jpeg`]. The returned client shares this one's downloads, disk cache and
    /// what it has learned about sites, so making one is cheap.
    pub fn with_format(&self, format: PhotonFormat) -> Self {
        Self {
            loader: self.loader.clone(),
            format,
        }
    }

    /// Returns a client for the images shown for `site`. They're kept in the disk cache under
    /// `site`, so [`ImageDiskCache::clear_site`] deletes them.
    ///
    /// Pass `kind` when the app knows which kind of site it is, such as a private Atomic site.
    /// When it's `None`, an image Photon can't read is looked up once, by its host, and the answer
    /// is remembered.
    ///
    /// The returned client asks for images in this client's format. It shares this one's downloads
    /// and what it has learned about sites, so making one is cheap.
    pub fn for_site(self: Arc<Self>, site: SiteInfo, kind: Option<ImageSite>) -> SiteImageClient {
        SiteImageClient {
            client: self,
            site,
            kind,
        }
    }

    /// Downloads `image_url`, resized to `options` where the server can resize it, for an image
    /// that belongs to no site, such as an avatar. These are only deleted by
    /// [`ImageDiskCache::clear`]. Use [`ImageClient::for_site`] for a site's images.
    ///
    /// Cancelling the call cancels the download, unless another caller is waiting for it too.
    /// Swift's async calls can't be cancelled this way: use the Swift wrapper, which calls
    /// [`ImageClient::fetch_cancellable`].
    pub async fn fetch(
        &self,
        image_url: String,
        options: PhotonOptions,
    ) -> Result<ImageData, ImageError> {
        self.fetch_for(image_url, options, None, None).await
    }

    /// Deletes the images this client's account fetched from the disk cache, including those of
    /// every client made from it. Call it when the account signs out. Images still downloading
    /// aren't stored. Other accounts' images are kept.
    pub async fn clear_cache(&self) -> Result<(), ImageCacheError> {
        let account = account_folder(&self.loader.auth.current_auth());
        self.loader.disk_cache.clear_account(account).await
    }

    /// The same as [`ImageClient::fetch`], for platforms whose async calls can't be cancelled by
    /// dropping them. Calling `cancellation.cancel()` ends the call with
    /// [`ImageError::Cancelled`].
    pub async fn fetch_cancellable(
        &self,
        image_url: String,
        options: PhotonOptions,
        cancellation: Arc<ImageFetchCancellation>,
    ) -> Result<ImageData, ImageError> {
        cancellable(self.fetch(image_url, options), &cancellation).await
    }
}

/// Downloads the images shown for one site. Get one from [`ImageClient::for_site`].
#[derive(uniffi::Object)]
pub struct SiteImageClient {
    client: Arc<ImageClient>,
    site: SiteInfo,
    kind: Option<ImageSite>,
}

#[uniffi::export]
impl SiteImageClient {
    /// Downloads `image_url`, resized to `options` where the server can resize it.
    ///
    /// Cancelling the call cancels the download, unless another caller is waiting for it too.
    /// Swift's async calls can't be cancelled this way: use the Swift wrapper, which calls
    /// [`SiteImageClient::fetch_cancellable`].
    pub async fn fetch(
        &self,
        image_url: String,
        options: PhotonOptions,
    ) -> Result<ImageData, ImageError> {
        self.client
            .fetch_for(image_url, options, Some(&self.site), self.kind.clone())
            .await
    }

    /// The same as [`SiteImageClient::fetch`], for platforms whose async calls can't be
    /// cancelled by dropping them. Calling `cancellation.cancel()` ends the call with
    /// [`ImageError::Cancelled`].
    pub async fn fetch_cancellable(
        &self,
        image_url: String,
        options: PhotonOptions,
        cancellation: Arc<ImageFetchCancellation>,
    ) -> Result<ImageData, ImageError> {
        cancellable(self.fetch(image_url, options), &cancellation).await
    }
}

async fn cancellable(
    fetch: impl std::future::Future<Output = Result<ImageData, ImageError>>,
    cancellation: &ImageFetchCancellation,
) -> Result<ImageData, ImageError> {
    let (fetch, handle) = abortable(fetch);
    cancellation.register(handle);
    fetch.await.unwrap_or(Err(ImageError::Cancelled))
}

impl ImageClient {
    /// A client whose cache keeps nothing, in a folder of its own, for tests that send the same
    /// request twice.
    #[cfg(test)]
    fn uncached(delegate: WpApiClientDelegate) -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let cache = ImageDiskCache::new(
            folder.path().to_string_lossy().into_owned(),
            disk_cache::ByteSize::Bytes(0),
        );
        let mut client = Self::new(delegate, Arc::new(cache));
        Arc::get_mut(&mut client.loader)
            .expect("a new client's loader isn't shared")
            ._folder = Some(folder);
        client
    }

    async fn fetch_for(
        &self,
        image_url: String,
        options: PhotonOptions,
        belongs_to: Option<&SiteInfo>,
        kind: Option<ImageSite>,
    ) -> Result<ImageData, ImageError> {
        let (loader, format) = (&self.loader, self.format);
        let account = account_folder(&loader.auth.current_auth());
        let key = CacheKey::new(&image_url, &options, format, belongs_to, &account);
        let (cached, clears) = loader.disk_cache.lookup(&key).await;
        if let Some(image) = cached {
            return Ok(image);
        }
        let (file, cacheable) = loader
            .download_image(image_url, options, kind, format)
            .await?;
        if cacheable
            && let Some(clears) = clears
            && let Some(image) = loader
                .disk_cache
                .store(&key, &file.path, file.info, clears)
                .await
        {
            return Ok(image);
        }
        // The cache didn't keep it, for example because it was cleared during the download, or
        // because it's the original loaded while Photon was failing. The
        // downloaded file is the caller's, and is deleted the next time the cache starts.
        file.keep();
        Ok(ImageData::new(&file.path, file.info))
    }
}

impl Loader {
    /// Downloads an image, and returns the file and whether the disk cache may keep it.
    async fn download_image(
        &self,
        image_url: String,
        options: PhotonOptions,
        site: Option<ImageSite>,
        format: PhotonFormat,
    ) -> Result<(Arc<DownloadedFile>, bool), ImageError> {
        let cacheable = |result: DownloadResult| result.map(|file| (file, true));
        let host = Url::parse(&image_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        let known = site.is_some();
        let site = site
            .or_else(|| host.as_ref().and_then(|host| self.remembered_site(host)))
            .unwrap_or_else(|| default_site(host.as_deref()));

        let request = image_request(image_url.clone(), options.clone(), site.clone(), format);
        let result = self.download(&request).await;

        if !is_photon_url(request.url.clone()) {
            return cacheable(result);
        }
        let photon_status = match &result {
            Err(ImageError::UnexpectedStatus { status_code }) => *status_code,
            _ => return cacheable(result),
        };
        match (photon_status, host) {
            // Photon can't read the image: the site may be private.
            (403, Some(host)) if !known => {
                let site = self.look_up_site(&host).await;
                if site != ImageSite::Public {
                    let request = image_request(image_url, options, site, format);
                    return cacheable(self.download(&request).await);
                }
                cacheable(result)
            }
            // Photon couldn't reach the host (404, which also means a missing image), couldn't use
            // its answer (a TLS error, a timeout, a server error, a file it can't read or a rate
            // limit on Photon's servers), or failed. Only this image skips Photon.
            (400 | 404, _) => cacheable(self.load_directly(image_url, options, format).await),
            // Photon is rate limited or failing for now, so the original isn't cached: Photon may
            // resize it next time.
            (429 | 500..=599, _) => self
                .load_directly(image_url, options, format)
                .await
                .map(|file| (file, false)),
            _ => cacheable(result),
        }
    }

    /// Downloads `image_url` itself, without Photon or the token. Uses
    /// [`ImageSite::PrivateSelfHosted`] whatever the site is, because that's the case that loads an
    /// image from its own URL.
    async fn load_directly(
        &self,
        image_url: String,
        options: PhotonOptions,
        format: PhotonFormat,
    ) -> DownloadResult {
        let request = image_request(image_url, options, ImageSite::PrivateSelfHosted, format);
        self.download(&request).await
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
    ///
    /// Only called after Photon refused the image. A site with no proxy for its images is then
    /// [`ImageSite::PrivateSelfHosted`], public or not, so its images load from their own URL.
    async fn look_up_site(&self, host: &str) -> ImageSite {
        let identifier = WpComSiteIdentifier::Slug {
            value: host.to_owned(),
        };
        let (site, definite) = match self.wpcom.sites().get_site(&identifier).await {
            Ok(response) => {
                let site = response.data;
                let kind = if site.is_private && site.is_wpcom_atomic {
                    ImageSite::PrivateAtomic {
                        site_id: site.id,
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
                    let download = run_download(
                        self.executor.clone(),
                        self.auth.clone(),
                        request.clone(),
                        self.disk_cache.download_path(),
                    )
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

/// A downloaded image file in the cache's `partial` folder, deleted when the last caller is done
/// with it unless a caller was handed it.
#[derive(Debug)]
struct DownloadedFile {
    path: PathBuf,
    info: ImageFileInfo,
    kept: AtomicBool,
}

impl DownloadedFile {
    fn keep(&self) {
        self.kept.store(true, Ordering::Relaxed);
    }
}

impl Drop for DownloadedFile {
    fn drop(&mut self) {
        if !self.kept.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Deletes a download's file if the download ends without producing a [`DownloadedFile`]: it
/// failed, it wasn't an image, or every caller gave up on it.
struct PartialFile(Option<PathBuf>);

impl PartialFile {
    fn into_downloaded(mut self, info: ImageFileInfo) -> DownloadedFile {
        DownloadedFile {
            path: self.0.take().expect("taken once"),
            info,
            kept: AtomicBool::new(false),
        }
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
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
    destination: PathBuf,
) -> DownloadResult {
    let partial = PartialFile(Some(destination.clone()));
    let sender = Sender::new(executor, auth, &request.accept, destination);
    let response = if is_mshots_url(request.url.clone()) {
        sender.wait_for_screenshot(&request.url).await?
    } else {
        sender.send(&request.url, request.sends_wpcom_token).await?
    };
    let response = sender.resend_after_redirect(&request, response).await?;
    sender.finish();
    check_image(&response, partial).map(Arc::new)
}

/// Sends a download's requests, and cancels the one in flight if the download is dropped.
struct Sender {
    executor: Arc<dyn RequestExecutor>,
    auth: Arc<WpAuthenticationProvider>,
    accept: Option<http::HeaderValue>,
    /// Where each response's body is written, replacing the last one's.
    destination: PathBuf,
    context: Arc<RequestContext>,
    finished: bool,
}

impl Sender {
    fn new(
        executor: Arc<dyn RequestExecutor>,
        auth: Arc<WpAuthenticationProvider>,
        accept: &str,
        destination: PathBuf,
    ) -> Self {
        Self {
            executor,
            auth,
            accept: http::HeaderValue::from_str(accept).ok(),
            destination,
            context: Arc::new(RequestContext::new()),
            finished: false,
        }
    }

    fn finish(mut self) {
        self.finished = true;
    }

    async fn send(&self, url: &str, with_token: bool) -> Result<WpNetworkResponse, ImageError> {
        let mut headers = http::HeaderMap::new();
        if let Some(accept) = &self.accept {
            headers.insert(http::header::ACCEPT, accept.clone());
        }
        // Only an address the token rules built is sent the token, never one passed in as it is.
        if with_token && wpcom_token_url(url.to_owned()).as_deref() == Some(url) {
            self.auth.insert_bearer_header(&mut headers);
        }
        let request = WpNetworkRequest::get_with_headers(WpEndpointUrl(url.to_owned()), headers);
        self.context.add_request_id(request.request_id());
        self.executor
            .download(
                Arc::new(request),
                self.destination.to_string_lossy().into_owned(),
            )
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
    /// WordPress.com host to another, and the final URL then answers 403. Asks again with the
    /// token, at the address [`wpcom_token_url`] rebuilds from the final URL, if it has one.
    async fn resend_after_redirect(
        &self,
        request: &ImageRequest,
        response: WpNetworkResponse,
    ) -> Result<WpNetworkResponse, ImageError> {
        let token_url = response
            .response_url
            .as_ref()
            .filter(|final_url| final_url.0 != request.url)
            .and_then(|final_url| wpcom_token_url(final_url.0.clone()));
        match token_url {
            Some(token_url) if response.status_code == 403 && request.sends_wpcom_token => {
                self.send(&token_url, true).await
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

fn check_image(
    response: &WpNetworkResponse,
    partial: PartialFile,
) -> Result<DownloadedFile, ImageError> {
    if !(200..300).contains(&response.status_code) {
        return Err(ImageError::UnexpectedStatus {
            status_code: response.status_code,
        });
    }
    let path = partial.0.as_deref().expect("not taken yet");
    match read_image_file_info_at(path) {
        Ok(Some(info)) => Ok(partial.into_downloaded(info)),
        Ok(None) => Err(ImageError::NotAnImage),
        Err(error) => Err(ImageError::FileUnreadable {
            reason: error.to_string(),
        }),
    }
}

pub mod disk_cache;

#[cfg(test)]
mod tests;
