use super::*;
use crate::testing::EmptyAppNotifier;
use async_trait::async_trait;
use futures::channel::oneshot;
use rstest::rstest;
use serde_json::Value;
use std::collections::VecDeque;
use wp_api::auth::WpAuthentication;
use wp_api::middleware::WpApiMiddlewarePipeline;
use wp_api::photon::PhotonSize;
use wp_api::prelude::RequestExecutionErrorReason;
use wp_api::request::{RequestMethod, WpMultipartFormRequest, WpNetworkHeaderMap};

const TOKEN: &str = "test-token";
const SITE_ID: u64 = 257104728;
const ATOMIC_HOST: &str = "example.wpcomstaging.com";
const ATOMIC_IMAGE: &str = "https://example.wpcomstaging.com/wp-content/uploads/a.jpg";
const ATOMIC_PHOTON: &str = "https://i0.wp.com/example.wpcomstaging.com/wp-content/uploads/a.jpg?quality=80&strip=info&w=400&ssl=1";
const ATOMIC_PROXY: &str = "https://public-api.wordpress.com/wpcom/v2/sites/257104728/atomic-auth-proxy/file?path=%2Fwp-content%2Fuploads%2Fa.jpg";
const SITE_LOOKUP: &str =
    "https://public-api.wordpress.com/rest/v1.2/sites/example.wpcomstaging.com";

/// A response the test executor gives, matched to a request by URL prefix.
enum Reply {
    Image(&'static str),
    Status(u32),
    Redirected {
        status: u32,
        to: &'static str,
        content_type: &'static str,
    },
    Json(u32, Value),
    Hold(oneshot::Receiver<()>),
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    url: String,
    with_token: bool,
}

#[derive(Default)]
struct TestExecutor {
    replies: Mutex<Vec<(String, VecDeque<Reply>)>>,
    sent: Mutex<Vec<Sent>>,
    /// Every request's `Authorization` header, in order.
    authorizations: Mutex<Vec<Option<String>>>,
    /// Every request's `Accept` header, in order.
    accepts: Mutex<Vec<Option<String>>>,
    sleeps: Mutex<Vec<u64>>,
    cancelled: Mutex<Vec<String>>,
}

impl TestExecutor {
    fn reply(&self, url_prefix: &str, reply: Reply) {
        let mut replies = self.replies.lock().unwrap();
        match replies.iter_mut().find(|(prefix, _)| prefix == url_prefix) {
            Some((_, queue)) => queue.push_back(reply),
            None => replies.push((url_prefix.to_string(), VecDeque::from([reply]))),
        }
    }

    fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }

    fn sent_urls(&self) -> Vec<String> {
        self.sent().into_iter().map(|sent| sent.url).collect()
    }
}

/// The start of an image in the format `content_type` names, followed by `url`, so a test can
/// tell which request an image came from.
fn fake_image(content_type: &str, url: &str) -> Vec<u8> {
    let magic: &[u8] = match content_type {
        "image/gif" => b"GIF89a",
        "image/png" => b"\x89PNG\r\n\x1a\n",
        "image/webp" => b"RIFF\0\0\0\0WEBPVP8 ",
        _ => &[0xFF, 0xD8, 0xFF, 0xE0],
    };
    [magic, url.as_bytes()].concat()
}

fn response(
    request: &WpNetworkRequest,
    status_code: u32,
    body: Vec<u8>,
    content_type: &str,
    response_url: Option<&str>,
) -> WpNetworkResponse {
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_str(content_type).unwrap(),
    );
    WpNetworkResponse {
        body,
        status_code,
        response_header_map: Arc::new(WpNetworkHeaderMap::new(headers)),
        request_url: request.url(),
        request_method: request.method(),
        request_header_map: request.header_map(),
        response_url: response_url.map(|url| WpEndpointUrl(url.to_string())),
    }
}

#[async_trait]
impl RequestExecutor for TestExecutor {
    async fn execute(
        &self,
        request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        let url = request.url().0;
        let authorization = request
            .header_map()
            .to_header_map()
            .get(http::header::AUTHORIZATION)
            .map(|value| value.to_str().unwrap().to_string());
        self.authorizations
            .lock()
            .unwrap()
            .push(authorization.clone());
        let accept = request
            .header_map()
            .to_header_map()
            .get(http::header::ACCEPT)
            .map(|value| value.to_str().unwrap().to_string());
        self.accepts.lock().unwrap().push(accept);
        self.sent.lock().unwrap().push(Sent {
            url: url.clone(),
            with_token: authorization.as_deref() == Some(&format!("Bearer {TOKEN}")),
        });
        let reply = {
            let mut replies = self.replies.lock().unwrap();
            let (_, queue) = replies
                .iter_mut()
                .filter(|(prefix, queue)| url.starts_with(prefix.as_str()) && !queue.is_empty())
                .max_by_key(|(prefix, _)| prefix.len())
                .unwrap_or_else(|| panic!("Unexpected request to {url}"));
            queue.pop_front().unwrap()
        };
        match reply {
            Reply::Image(content_type) => Ok(response(
                &request,
                200,
                fake_image(content_type, &url),
                content_type,
                None,
            )),
            Reply::Status(status) => Ok(response(&request, status, vec![], "text/html", None)),
            Reply::Redirected {
                status,
                to,
                content_type,
            } => Ok(response(&request, status, vec![], content_type, Some(to))),
            Reply::Json(status, json) => Ok(response(
                &request,
                status,
                json.to_string().into_bytes(),
                "application/json",
                None,
            )),
            Reply::Hold(release) => {
                release.await.expect("The test dropped the release");
                Ok(response(
                    &request,
                    200,
                    fake_image("image/jpeg", &url),
                    "image/jpeg",
                    None,
                ))
            }
            Reply::Offline => Err(RequestExecutionError::RequestExecutionFailed {
                status_code: None,
                redirects: None,
                reason: RequestExecutionErrorReason::DeviceIsOfflineError {
                    error_message: "offline".to_string(),
                },
                request_url: url,
                request_method: RequestMethod::GET,
            }),
        }
    }

    async fn upload(
        &self,
        _request: Arc<WpMultipartFormRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        unreachable!("The image client doesn't upload")
    }

    async fn download(
        &self,
        request: std::sync::Arc<wp_api::request::WpNetworkRequest>,
        destination_path: String,
    ) -> Result<wp_api::request::WpNetworkResponse, wp_api::prelude::RequestExecutionError> {
        wp_api::request::download_through_execute(self, request, destination_path).await
    }

    async fn sleep(&self, millis: u64) {
        self.sleeps.lock().unwrap().push(millis);
    }

    fn cancel(&self, context: Arc<RequestContext>) {
        self.cancelled.lock().unwrap().extend(context.request_ids());
    }
}

fn delegate(auth: WpAuthentication, executor: Arc<TestExecutor>) -> WpApiClientDelegate {
    WpApiClientDelegate {
        auth_provider: Arc::new(WpAuthenticationProvider::static_with_auth(auth)),
        request_executor: executor,
        middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
        app_notifier: Arc::new(EmptyAppNotifier),
        language_provider: None,
    }
}

fn client_with(auth: WpAuthentication) -> (Arc<ImageClient>, Arc<TestExecutor>) {
    let executor = Arc::new(TestExecutor::default());
    let client = Arc::new(ImageClient::uncached(delegate(auth, executor.clone())));
    (client, executor)
}

/// A signed-in client that keeps images in a cache in `folder`.
fn cached_in(
    folder: &tempfile::TempDir,
) -> (Arc<ImageClient>, Arc<TestExecutor>, Arc<ImageDiskCache>) {
    let executor = Arc::new(TestExecutor::default());
    let cache = Arc::new(ImageDiskCache::new(
        folder.path().to_string_lossy().into_owned(),
        disk_cache::ByteSize::Megabytes(1),
    ));
    let client = ImageClient::new(
        delegate(
            WpAuthentication::Bearer {
                token: TOKEN.to_string(),
            },
            executor.clone(),
        ),
        cache.clone(),
    );
    (Arc::new(client), executor, cache)
}

/// Waits until `callers` fetches are waiting on one download. Each fetch looks in the cache first,
/// on the cache's thread, so its download starts a moment after it's first polled.
async fn until_sharing(client: &ImageClient, callers: usize) {
    for _ in 0..5_000 {
        let sharing = client
            .loader
            .downloads
            .lock()
            .unwrap()
            .values()
            .filter_map(WeakShared::upgrade)
            // Counting the one just upgraded.
            .any(|download| download.strong_count() == Some(callers + 1));
        if sharing {
            return;
        }
        // The cache's thread works meanwhile; the yield lets the fetches move on.
        std::thread::sleep(std::time::Duration::from_millis(1));
        tokio::task::yield_now().await;
    }
    panic!("{callers} fetches never shared a download");
}

/// The files left in the cache's `partial` folder.
fn partial_files(folder: &tempfile::TempDir) -> Vec<PathBuf> {
    std::fs::read_dir(folder.path().join("partial"))
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect()
}

fn signed_in() -> (Arc<ImageClient>, Arc<TestExecutor>) {
    client_with(WpAuthentication::Bearer {
        token: TOKEN.to_string(),
    })
}

fn example_site() -> SiteInfo {
    SiteInfo::WordPressCom {
        site_id: wp_api::wp_com::WpComSiteId(SITE_ID),
    }
}

fn width(width: u32) -> PhotonOptions {
    PhotonOptions {
        size: PhotonSize::Width { width },
        quality: None,
    }
}

fn site_json(is_private: bool, is_wpcom_atomic: bool) -> Value {
    let mut site: Value = serde_json::from_str(include_str!(
        "../../../../wp_api/tests/wpcom/sites/v1.2-sites-01.json"
    ))
    .unwrap();
    site["ID"] = SITE_ID.into();
    site["is_private"] = is_private.into();
    site["is_wpcom_atomic"] = is_wpcom_atomic.into();
    site
}

fn sent(url: &str, with_token: bool) -> Sent {
    Sent {
        url: url.to_string(),
        with_token,
    }
}

#[tokio::test]
async fn public_images_load_through_photon_without_the_token() {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    let image = client
        .fetch("https://example.com/a.jpg".to_string(), width(400))
        .await
        .unwrap();

    let url = "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=400&ssl=1";
    assert_eq!(
        std::fs::read(&image.path).unwrap(),
        fake_image("image/jpeg", url)
    );
    assert_eq!(image.format, ImageFileFormat::Jpeg);
    assert!(!image.is_animated);
    assert_eq!(executor.sent(), [sent(url, false)]);
}

#[tokio::test]
async fn wordpress_com_images_send_the_token_without_being_told_the_site() {
    let (client, executor) = signed_in();
    executor.reply("https://site.wordpress.com/", Reply::Image("image/jpeg"));

    client
        .fetch(
            "https://site.wordpress.com/wp-content/uploads/a.jpg".to_string(),
            width(400),
        )
        .await
        .unwrap();

    assert_eq!(
        executor.sent(),
        [sent(
            "https://site.wordpress.com/wp-content/uploads/a.jpg?quality=80&strip=info&w=400",
            true
        )]
    );
}

#[rstest]
#[case::application_password(WpAuthentication::AuthorizationHeader { token: "dXNlcjpwYXNz".to_string() })]
#[case::nonce(WpAuthentication::Nonce { nonce: "abc".to_string() })]
#[case::signed_out(WpAuthentication::None)]
#[tokio::test]
async fn only_a_bearer_token_is_ever_sent(#[case] auth: WpAuthentication) {
    let (client, executor) = client_with(auth);
    executor.reply("https://site.wordpress.com/", Reply::Image("image/jpeg"));

    client
        .fetch(
            "https://site.wordpress.com/wp-content/uploads/a.jpg".to_string(),
            width(400),
        )
        .await
        .unwrap();

    let sent = executor.sent.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert!(!sent[0].with_token);
}

#[tokio::test]
async fn a_self_hosted_sites_password_is_never_sent() {
    let (client, executor) = client_with(WpAuthentication::from_username_and_password(
        "user".to_string(),
        "password".to_string(),
    ));
    executor.reply("https://i0.wp.com/", Reply::Status(403));
    executor.reply(SITE_LOOKUP, Reply::Json(200, site_json(true, true)));
    executor.reply(ATOMIC_PROXY, Reply::Image("image/jpeg"));

    let _ = client.fetch(ATOMIC_IMAGE.to_string(), width(400)).await;

    assert!(
        executor
            .sent()
            .iter()
            .any(|sent| sent.url.starts_with(SITE_LOOKUP))
    );
    assert!(
        executor
            .authorizations
            .lock()
            .unwrap()
            .iter()
            .all(Option::is_none)
    );
}

#[tokio::test]
async fn a_private_atomic_image_is_found_through_a_site_lookup_and_remembered() {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Status(403));
    executor.reply(SITE_LOOKUP, Reply::Json(200, site_json(true, true)));
    executor.reply(ATOMIC_PROXY, Reply::Image("image/jpeg"));
    executor.reply(ATOMIC_PROXY, Reply::Image("image/jpeg"));

    client
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();
    client
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();

    let sent = executor.sent();
    assert_eq!(sent[0], self::sent(ATOMIC_PHOTON, false));
    assert!(sent[1].url.starts_with(SITE_LOOKUP), "{}", sent[1].url);
    assert_eq!(
        sent[2..],
        [
            self::sent(ATOMIC_PROXY, true),
            self::sent(ATOMIC_PROXY, true)
        ]
    );
}

#[rstest]
#[case::public_site_photon_refuses(Reply::Json(200, site_json(false, true)))]
#[case::private_site_without_a_proxy(Reply::Json(200, site_json(true, false)))]
#[case::not_a_wordpress_site(Reply::Json(404, serde_json::json!({ "error": "unknown_blog", "message": "Unknown blog" })))]
#[case::site_this_account_cant_see(Reply::Json(403, serde_json::json!({ "error": "unauthorized", "message": "User cannot access this private blog." })))]
#[tokio::test]
async fn an_image_photon_refuses_otherwise_loads_as_it_is_and_is_remembered(#[case] lookup: Reply) {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Status(403));
    executor.reply(SITE_LOOKUP, lookup);
    executor.reply(ATOMIC_IMAGE, Reply::Image("image/jpeg"));
    executor.reply(ATOMIC_IMAGE, Reply::Image("image/jpeg"));

    client
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();
    client
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();

    let urls = executor.sent_urls();
    assert_eq!(urls.len(), 4, "{urls:?}");
    assert_eq!(urls[2..], [ATOMIC_IMAGE, ATOMIC_IMAGE]);
    assert!(
        executor
            .sent()
            .iter()
            .all(|sent| !sent.with_token || sent.url.starts_with(SITE_LOOKUP))
    );
}

#[tokio::test]
async fn a_failed_site_lookup_is_tried_again_next_time() {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Status(403));
    executor.reply(SITE_LOOKUP, Reply::Offline);
    executor.reply(ATOMIC_IMAGE, Reply::Image("image/jpeg"));
    executor.reply("https://i0.wp.com/", Reply::Status(403));
    executor.reply(SITE_LOOKUP, Reply::Json(200, site_json(true, true)));
    executor.reply(ATOMIC_PROXY, Reply::Image("image/jpeg"));

    client
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();
    client
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();

    assert_eq!(executor.sent_urls().last().unwrap(), ATOMIC_PROXY);
}

#[tokio::test]
async fn a_caller_that_names_the_site_skips_the_lookup() {
    let (client, executor) = signed_in();
    executor.reply(ATOMIC_PROXY, Reply::Image("image/jpeg"));

    let kind = ImageSite::PrivateAtomic {
        site_id: wp_api::wp_com::WpComSiteId(SITE_ID),
        site_host: ATOMIC_HOST.to_string(),
    };
    client
        .for_site(example_site(), Some(kind))
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();

    assert_eq!(executor.sent(), [sent(ATOMIC_PROXY, true)]);
}

#[tokio::test]
async fn a_named_site_photon_refuses_is_not_looked_up() {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Status(403));

    let result = client
        .for_site(example_site(), Some(ImageSite::Public))
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await;

    assert_eq!(
        result,
        Err(ImageError::UnexpectedStatus { status_code: 403 })
    );
    assert_eq!(executor.sent_urls(), [ATOMIC_PHOTON]);
}

const PHOTON_IMAGE: &str = "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=400&ssl=1";
const DIRECT_IMAGE: &str = "https://example.com/a.jpg";

async fn fetch_example(client: &ImageClient) -> Result<ImageData, ImageError> {
    client.fetch(DIRECT_IMAGE.to_string(), width(400)).await
}

#[rstest]
#[case::unusable_answer(400)]
#[case::unreachable_host(404)]
#[case::rate_limited(429)]
#[case::internal_error(500)]
#[case::unavailable(503)]
#[tokio::test]
async fn an_image_photon_cant_load_loads_directly_and_the_next_tries_photon(#[case] status: u32) {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Status(status));
    executor.reply(DIRECT_IMAGE, Reply::Image("image/jpeg"));
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    fetch_example(&client).await.unwrap();
    fetch_example(&client).await.unwrap();

    assert_eq!(
        executor.sent_urls(),
        [PHOTON_IMAGE, DIRECT_IMAGE, PHOTON_IMAGE]
    );
}

#[tokio::test]
async fn images_are_asked_for_in_the_clients_format() {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));
    executor.reply("https://i0.wp.com/", Reply::Image("image/webp"));
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    fetch_example(&client).await.unwrap();
    fetch_example(&client.with_format(PhotonFormat::Webp))
        .await
        .unwrap();
    fetch_example(&client).await.unwrap();

    assert_eq!(
        *executor.accepts.lock().unwrap(),
        [
            Some("image/*".to_string()),
            Some("image/webp,image/*".to_string()),
            Some("image/*".to_string())
        ]
    );
}

#[tokio::test]
async fn a_missing_image_is_reported_and_its_host_still_uses_photon() {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Status(404));
    executor.reply(DIRECT_IMAGE, Reply::Status(404));
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    let result = fetch_example(&client).await;
    fetch_example(&client).await.unwrap();

    assert_eq!(
        result,
        Err(ImageError::UnexpectedStatus { status_code: 404 })
    );
    assert_eq!(
        executor.sent_urls(),
        [PHOTON_IMAGE, DIRECT_IMAGE, PHOTON_IMAGE]
    );
}

const UPLOADED: &str =
    "https://site.wordpress.com/wp-content/uploads/a.jpg?quality=80&strip=info&w=400";

#[tokio::test]
async fn the_token_is_sent_again_when_a_redirect_dropped_it() {
    let (client, executor) = signed_in();
    executor.reply(
        UPLOADED,
        Reply::Redirected {
            status: 403,
            to: "https://other.wordpress.com/wp-content/uploads/b.jpg?w=400&rest_route=/wp/v2/posts",
            content_type: "text/html",
        },
    );
    let rebuilt = "https://other.wordpress.com/wp-content/uploads/b.jpg?w=400";
    executor.reply(rebuilt, Reply::Image("image/jpeg"));

    client
        .fetch(
            "https://site.files.wordpress.com/a.jpg".to_string(),
            width(400),
        )
        .await
        .unwrap();

    // The files host is asked for at the address it redirects to, and the redirect's other
    // parameters are dropped before the token is sent again.
    assert_eq!(executor.sent(), [sent(UPLOADED, true), sent(rebuilt, true)]);
}

#[rstest]
#[case::off_wordpress_com("https://evil.example/a.jpg")]
#[case::to_the_api("https://public-api.wordpress.com/wp/v2/sites/1/posts/2?_method=DELETE")]
#[tokio::test]
async fn the_token_is_never_sent_again_to_a_redirect_that_isnt_a_file(#[case] to: &'static str) {
    let (client, executor) = signed_in();
    executor.reply(
        UPLOADED,
        Reply::Redirected {
            status: 403,
            to,
            content_type: "text/html",
        },
    );

    let result = client
        .fetch(
            "https://site.wordpress.com/wp-content/uploads/a.jpg".to_string(),
            width(400),
        )
        .await;

    assert_eq!(
        result,
        Err(ImageError::UnexpectedStatus { status_code: 403 })
    );
    assert_eq!(executor.sent().len(), 1);
}

#[tokio::test]
async fn an_api_address_used_as_an_image_is_never_sent_the_token() {
    let (client, executor) = signed_in();
    let api = "https://public-api.wordpress.com/wp/v2/sites/1/posts/2?_method=DELETE";
    executor.reply(api, Reply::Status(404));

    let _ = client.fetch(api.to_string(), width(400)).await;

    assert_eq!(executor.sent(), [sent(api, false)]);
}

const MSHOTS: &str = "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?w=400";

fn placeholder() -> Reply {
    Reply::Redirected {
        status: 200,
        to: "https://s0.wp.com/mshots/v1/default",
        content_type: "image/gif",
    }
}

#[tokio::test]
async fn mshots_is_asked_again_until_the_screenshot_is_ready() {
    let (client, executor) = signed_in();
    executor.reply(MSHOTS, placeholder());
    executor.reply(MSHOTS, Reply::Status(403));
    executor.reply(MSHOTS, Reply::Image("image/jpeg"));

    let image = client
        .fetch(
            "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?w=100".to_string(),
            width(400),
        )
        .await
        .unwrap();

    assert_eq!(image.format, ImageFileFormat::Jpeg);
    assert_eq!(executor.sent(), vec![sent(MSHOTS, false); 3]);
    assert_eq!(*executor.sleeps.lock().unwrap(), [1_000, 2_000]);
}

#[tokio::test]
async fn mshots_gives_up_when_the_screenshot_never_arrives() {
    let (client, executor) = signed_in();
    for _ in 0..=MSHOTS_RETRY_WAITS.len() {
        executor.reply(MSHOTS, placeholder());
    }

    let result = client.fetch(MSHOTS.to_string(), width(400)).await;

    assert_eq!(result, Err(ImageError::ScreenshotNotReady));
    assert_eq!(executor.sent().len(), MSHOTS_RETRY_WAITS.len() + 1);
}

#[tokio::test]
async fn an_mshots_gif_without_a_final_url_counts_as_the_placeholder() {
    let (client, executor) = signed_in();
    executor.reply(MSHOTS, Reply::Image("image/gif"));
    executor.reply(MSHOTS, Reply::Image("image/jpeg"));

    let image = client.fetch(MSHOTS.to_string(), width(400)).await;

    assert_eq!(image.unwrap().format, ImageFileFormat::Jpeg);
}

#[tokio::test]
async fn callers_asking_for_the_same_image_share_one_download() {
    let (client, executor) = signed_in();
    let (release, held) = oneshot::channel();
    executor.reply("https://i0.wp.com/", Reply::Hold(held));

    let first = client.fetch("https://example.com/a.jpg".to_string(), width(400));
    let second = client.fetch("https://example.com/a.jpg".to_string(), width(400));
    let release = async {
        until_sharing(&client, 2).await;
        release.send(()).unwrap();
    };
    let (first, second, ()) = futures::join!(first, second, release);

    assert_eq!(first.unwrap(), second.unwrap());
    assert_eq!(executor.sent().len(), 1);
    assert!(client.loader.downloads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn giving_up_on_a_download_cancels_its_request() {
    let (client, executor) = signed_in();
    let (_release, held) = oneshot::channel::<()>();
    executor.reply("https://i0.wp.com/", Reply::Hold(held));

    let mut fetch = Box::pin(client.fetch("https://example.com/a.jpg".to_string(), width(400)));
    let waiting = Box::pin(until_sharing(&client, 1));
    assert!(matches!(
        futures::future::select(fetch.as_mut(), waiting).await,
        futures::future::Either::Right(_)
    ));
    drop(fetch);

    assert_eq!(executor.cancelled.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_cached_image_is_loaded_without_a_request() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, _) = cached_in(&folder);
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    let downloaded = client
        .fetch("https://example.com/a.jpg".to_string(), width(400))
        .await
        .unwrap();
    let cached = client
        .fetch("https://example.com/a.jpg".to_string(), width(400))
        .await
        .unwrap();

    assert_eq!(cached, downloaded);
    assert_eq!(executor.sent().len(), 1);
    assert!(Path::new(&cached.path).starts_with(folder.path()));
    assert_eq!(
        std::fs::read(&cached.path).unwrap(),
        fake_image(
            "image/jpeg",
            "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=400&ssl=1"
        )
    );
    // The download itself was deleted once it was stored.
    assert!(partial_files(&folder).is_empty());
}

#[tokio::test]
async fn callers_sharing_a_download_for_different_sites_each_get_a_cached_copy() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    let (release, held) = oneshot::channel();
    executor.reply("https://i0.wp.com/", Reply::Hold(held));
    let site_images = client.clone().for_site(example_site(), None);

    let for_site = site_images.fetch("https://example.com/a.jpg".to_string(), width(400));
    let for_no_site = client.fetch("https://example.com/a.jpg".to_string(), width(400));
    let release = async {
        until_sharing(&client, 2).await;
        release.send(()).unwrap();
    };
    let (for_site, for_no_site, ()) = futures::join!(for_site, for_no_site, release);

    let (for_site, for_no_site) = (for_site.unwrap(), for_no_site.unwrap());
    assert_eq!(executor.sent().len(), 1);
    assert_ne!(for_site.path, for_no_site.path);
    assert_eq!(
        std::fs::read(&for_site.path).unwrap(),
        std::fs::read(&for_no_site.path).unwrap()
    );
    assert!(partial_files(&folder).is_empty());
    cache.clear_site(example_site()).await.unwrap();
    assert!(!Path::new(&for_site.path).exists());
    assert!(Path::new(&for_no_site.path).exists());
}

#[tokio::test]
async fn each_size_is_cached_separately() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, _) = cached_in(&folder);
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    for size in [400, 800] {
        client
            .fetch("https://example.com/a.jpg".to_string(), width(size))
            .await
            .unwrap();
    }

    assert_eq!(executor.sent().len(), 2);
}

#[tokio::test]
async fn a_private_atomic_image_in_the_cache_needs_no_lookup_after_a_relaunch() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    executor.reply("https://i0.wp.com/", Reply::Status(403));
    executor.reply(SITE_LOOKUP, Reply::Json(200, site_json(true, true)));
    executor.reply(ATOMIC_PROXY, Reply::Image("image/jpeg"));
    let downloaded = client
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();
    // Wait for the cache to finish storing it.
    cache.size_in_bytes().await.unwrap();

    let (relaunched, executor, _) = cached_in(&folder);
    let cached = relaunched
        .fetch(ATOMIC_IMAGE.to_string(), width(400))
        .await
        .unwrap();

    assert_eq!(cached, downloaded);
    assert!(executor.sent().is_empty());
}

#[tokio::test]
async fn clearing_a_site_deletes_the_images_fetched_for_it() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    for _ in 0..3 {
        executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));
    }
    let site = example_site();
    let site_images = client.clone().for_site(site.clone(), None);

    site_images
        .fetch(DIRECT_IMAGE.to_string(), width(400))
        .await
        .unwrap();
    fetch_example(&client).await.unwrap();
    cache.clear_site(site).await.unwrap();
    fetch_example(&client).await.unwrap();
    site_images
        .fetch(DIRECT_IMAGE.to_string(), width(400))
        .await
        .unwrap();

    // The image without a site stayed cached; the site's copy was downloaded again.
    assert_eq!(executor.sent().len(), 3);
}

#[tokio::test]
async fn an_answer_that_isnt_an_image_is_reported_and_not_cached() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    // A private site's login page, answered with 200.
    executor.reply(
        "https://i0.wp.com/",
        Reply::Json(200, serde_json::json!({ "page": "login" })),
    );

    let result = fetch_example(&client).await;

    assert_eq!(result, Err(ImageError::NotAnImage));
    assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
    assert!(partial_files(&folder).is_empty());
}

#[tokio::test]
async fn a_failed_download_isnt_cached() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    executor.reply("https://i0.wp.com/", Reply::Status(404));
    executor.reply("https://example.com/a.jpg", Reply::Status(404));
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    let failed = client
        .fetch("https://example.com/a.jpg".to_string(), width(400))
        .await;
    assert_eq!(
        failed,
        Err(ImageError::UnexpectedStatus { status_code: 404 })
    );
    assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
    assert!(partial_files(&folder).is_empty());

    client
        .fetch("https://example.com/a.jpg".to_string(), width(400))
        .await
        .unwrap();
    assert_eq!(executor.sent().len(), 3);
}

#[rstest]
#[case::rate_limited(429, false)]
#[case::internal_error(500, false)]
#[case::unavailable(503, false)]
#[case::unusable_answer(400, true)]
#[case::unreachable_host(404, true)]
#[tokio::test]
async fn an_image_loaded_directly_is_cached_unless_photon_failed_for_now(
    #[case] status: u32,
    #[case] cached: bool,
) {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    executor.reply("https://i0.wp.com/", Reply::Status(status));
    executor.reply(DIRECT_IMAGE, Reply::Image("image/jpeg"));

    fetch_example(&client).await.unwrap();

    assert_eq!(cache.size_in_bytes().await.unwrap() > 0, cached);
}

#[tokio::test]
async fn accounts_sharing_a_cache_dont_see_each_others_images() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    let other_executor = Arc::new(TestExecutor::default());
    let other = ImageClient::new(
        delegate(
            WpAuthentication::Bearer {
                token: "another-account".to_string(),
            },
            other_executor.clone(),
        ),
        cache.clone(),
    );
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));
    other_executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    fetch_example(&client).await.unwrap();
    fetch_example(&other).await.unwrap();
    client.clear_cache().await.unwrap();
    fetch_example(&other).await.unwrap();

    assert_eq!(other_executor.sent().len(), 1);
    assert_eq!(cache.size_in_bytes().await.unwrap(), disk_cache::BLOCK_SIZE);
}

#[tokio::test]
async fn an_image_still_downloading_when_the_cache_is_cleared_isnt_stored() {
    let folder = tempfile::tempdir().unwrap();
    let (client, executor, cache) = cached_in(&folder);
    let (release, held) = oneshot::channel();
    executor.reply("https://i0.wp.com/", Reply::Hold(held));

    let fetch = client.fetch("https://example.com/a.jpg".to_string(), width(400));
    let clear_then_release = async {
        while executor.sent().is_empty() {
            tokio::task::yield_now().await;
        }
        cache.clear().await.unwrap();
        release.send(()).unwrap();
    };
    let (result, ()) = futures::join!(fetch, clear_then_release);

    // The caller still gets the image, as the downloaded file the cache didn't keep.
    let image = result.unwrap();
    assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
    assert_eq!(partial_files(&folder), [PathBuf::from(&image.path)]);
}

#[tokio::test]
async fn cancelling_a_call_cancels_its_request() {
    let (client, executor) = signed_in();
    let (_release, held) = oneshot::channel::<()>();
    executor.reply("https://i0.wp.com/", Reply::Hold(held));
    let cancellation = Arc::new(ImageFetchCancellation::new());

    let fetch = client.fetch_cancellable(
        "https://example.com/a.jpg".to_string(),
        width(400),
        cancellation.clone(),
    );
    let cancel = async {
        until_sharing(&client, 1).await;
        cancellation.cancel();
    };
    let (result, ()) = futures::join!(fetch, cancel);

    assert_eq!(result, Err(ImageError::Cancelled));
    assert_eq!(executor.cancelled.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_call_cancelled_before_it_starts_sends_nothing() {
    let (client, executor) = signed_in();
    let cancellation = Arc::new(ImageFetchCancellation::new());
    cancellation.cancel();

    let result = client
        .fetch_cancellable(
            "https://example.com/a.jpg".to_string(),
            width(400),
            cancellation,
        )
        .await;

    assert_eq!(result, Err(ImageError::Cancelled));
    assert!(executor.sent().is_empty());
}

#[tokio::test]
async fn cancelling_one_caller_keeps_a_shared_download_going() {
    let (client, executor) = signed_in();
    let (release, held) = oneshot::channel();
    executor.reply("https://i0.wp.com/", Reply::Hold(held));
    let cancellation = Arc::new(ImageFetchCancellation::new());

    let cancelled = client.fetch_cancellable(
        "https://example.com/a.jpg".to_string(),
        width(400),
        cancellation.clone(),
    );
    let kept = client.fetch("https://example.com/a.jpg".to_string(), width(400));
    let cancel_then_release = async {
        until_sharing(&client, 2).await;
        cancellation.cancel();
        until_sharing(&client, 1).await;
        release.send(()).unwrap();
    };
    let (cancelled, kept, ()) = futures::join!(cancelled, kept, cancel_then_release);

    assert_eq!(cancelled, Err(ImageError::Cancelled));
    assert!(kept.is_ok());
    assert!(executor.cancelled.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_finished_download_cancels_nothing() {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", Reply::Image("image/jpeg"));

    client
        .fetch("https://example.com/a.jpg".to_string(), width(400))
        .await
        .unwrap();

    assert!(executor.cancelled.lock().unwrap().is_empty());
}

#[rstest]
#[case::offline(Reply::Offline, Err(ImageError::RequestFailed(RequestExecutionError::RequestExecutionFailed {
    status_code: None,
    redirects: None,
    reason: RequestExecutionErrorReason::DeviceIsOfflineError { error_message: "offline".to_string() },
    request_url: "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=400&ssl=1".to_string(),
    request_method: RequestMethod::GET,
})))]
#[tokio::test]
async fn failures_are_reported(
    #[case] reply: Reply,
    #[case] expected: Result<ImageData, ImageError>,
) {
    let (client, executor) = signed_in();
    executor.reply("https://i0.wp.com/", reply);

    let result = client
        .fetch("https://example.com/a.jpg".to_string(), width(400))
        .await;

    assert_eq!(result, expected);
}
