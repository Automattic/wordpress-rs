//! Deciding how to load a remote image: through Photon, from a WordPress.com host with the
//! account's token, or through the authenticated proxy for private Atomic sites.

use crate::photon::{PhotonOptions, is_mshots, is_photon, parse_web_url, photon_url};
use crate::wp_com::WpComSiteId;
use percent_encoding::percent_decode_str;
use url::Url;

/// The WordPress.com endpoint that serves files from private Atomic sites to signed-in members.
const ATOMIC_PROXY: &str = "https://public-api.wordpress.com/wpcom/v2/sites";

/// The kind of site an image belongs to, which decides how it can be loaded.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ImageSite {
    /// A public site, or an image from outside any site. Photon resizes it.
    Public,
    /// A private site hosted on WordPress.com. Its images load from WordPress.com with the
    /// account's token.
    PrivateWpCom,
    /// A private Atomic site. Its images load through a WordPress.com proxy with the account's
    /// token. `site_host` is the site's own host, such as `example.wpcomstaging.com`. Images on
    /// other hosts are treated as public.
    PrivateAtomic {
        site_id: WpComSiteId,
        site_host: String,
    },
    /// A private self-hosted site. Its images load as they are: Photon can't read them, and no
    /// WordPress.com proxy serves them.
    ///
    /// The image client also uses this case for images on any site, public ones included, that can
    /// only load from their own URL, such as one Photon failed to fetch. No token is sent.
    PrivateSelfHosted,
}

/// The format Photon sends resized images in. Photon picks it from the request's `Accept` header,
/// not from the URL.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PhotonFormat {
    /// JPEG for photos and GIF for animated images, which every image view can show.
    #[default]
    Jpeg,
    /// WebP, which is about 60% smaller than JPEG. Animated GIFs become animated WebP, so only use
    /// this where the image view can animate WebP.
    Webp,
}

impl PhotonFormat {
    fn accept_header(self) -> &'static str {
        match self {
            PhotonFormat::Jpeg => "image/*",
            PhotonFormat::Webp => "image/webp,image/*",
        }
    }
}

/// What to fetch for an image.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageRequest {
    pub url: String,
    /// Whether to send the account's WordPress.com token. Only ever true when `url` is its own
    /// [`wpcom_token_url`].
    pub sends_wpcom_token: bool,
    /// The `Accept` header to send, which picks the format Photon sends.
    pub accept: String,
}

/// Returns what to fetch for `image_url`, resized to `options` where the server can resize it, in
/// `format` where Photon sends it.
///
/// - A public image goes through [`photon_url`].
/// - An image on a private WordPress.com site keeps its host, gets the size, and needs the token.
/// - An image on a private Atomic site goes through the authenticated proxy, which ignores sizes.
///   To load a smaller copy, pass one of WordPress's pre-made sizes, such as `a-300x200.jpg`.
/// - An image on a private self-hosted site, or a URL that isn't `http` or `https`, is returned
///   unchanged.
#[uniffi::export]
pub fn image_request(
    image_url: String,
    options: PhotonOptions,
    site: ImageSite,
    format: PhotonFormat,
) -> ImageRequest {
    let accept = format.accept_header().to_owned();
    let (url, sends_wpcom_token) = image_url_and_token(image_url, options, site);
    ImageRequest {
        url,
        sends_wpcom_token,
        accept,
    }
}

/// The URL to fetch for an image, and whether to send the token to it.
fn image_url_and_token(
    image_url: String,
    options: PhotonOptions,
    site: ImageSite,
) -> (String, bool) {
    let Some(url) = parse_web_url(&image_url) else {
        return public(image_url);
    };
    if is_mshots(&url) {
        return public(photon_url(image_url, options));
    }

    match site {
        ImageSite::Public => public(photon_url(image_url, options)),
        ImageSite::PrivateSelfHosted => public(image_url),
        ImageSite::PrivateWpCom => {
            let sized = photon_url(image_url.clone(), options.clone());
            match parse_web_url(&sized).and_then(|sized| wpcom_file_url(&sized)) {
                Some(file_url) => (file_url.into(), true),
                None => public(photon_url(image_url, options)),
            }
        }
        ImageSite::PrivateAtomic { site_id, site_host } => {
            match atomic_proxy_url(&url, site_id, &site_host) {
                Some(proxy_url) => (proxy_url.into(), true),
                None => image_url_and_token(image_url, options, ImageSite::PrivateWpCom),
            }
        }
    }
}

/// Returns the address to send the account's WordPress.com token to in place of `url`, or `None`
/// when `url` must not be sent the token.
///
/// Only two kinds of address are ever sent the token, each rebuilt from its checked site and file
/// path:
/// - A file uploaded to a WordPress.com site, as
///   `https://<site>.wordpress.com/wp-content/uploads/<path>`. `<site>.files.wordpress.com/<path>`
///   and `<site>.wordpress.com/files/<path>` become this form, which is where they redirect.
/// - A file on a private Atomic site, through WordPress.com's authenticated proxy.
///
/// Query parameters other than the ones that size an image are dropped. Any other address,
/// including the WordPress.com API and Photon, returns `None`.
///
/// Use this to decide where to send the token again when a request is redirected.
#[uniffi::export]
pub fn wpcom_token_url(url: String) -> Option<String> {
    let url = parse_web_url(&url)?;
    wpcom_file_url(&url)
        .or_else(|| atomic_proxy_token_url(&url))
        .map(Into::into)
}

fn public(url: String) -> (String, bool) {
    (url, false)
}

/// Rebuilds a file uploaded to a WordPress.com site as
/// `https://<site>.wordpress.com/wp-content/uploads/<path>`, keeping only the sizing parameters.
fn wpcom_file_url(url: &Url) -> Option<Url> {
    let host = url.host_str()?;
    let (site, path) = match host.strip_suffix(".files.wordpress.com") {
        Some(site) => (site, url.path().strip_prefix('/')?),
        None => {
            let site = host.strip_suffix(".wordpress.com")?;
            let path = url.path();
            let path = path
                .strip_prefix("/wp-content/uploads/")
                .or_else(|| path.strip_prefix("/files/"))?;
            (site, path)
        }
    };
    if !is_site_name(site) {
        return None;
    }
    let segments = file_segments(path)?;

    let mut file = Url::parse(&format!("https://{site}.wordpress.com/wp-content/uploads/"))
        .expect("a checked site name makes a valid URL");
    file.path_segments_mut()
        .expect("an https URL has path segments")
        .pop_if_empty()
        .extend(&segments);
    let sizing: Vec<String> = url
        .query_pairs()
        .filter(|(name, value)| is_sizing_parameter(name, value))
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    if !sizing.is_empty() {
        file.set_query(Some(&sizing.join("&")));
    }
    Some(file)
}

/// Rebuilds a private Atomic proxy URL, or returns `None` when `url` isn't one.
fn atomic_proxy_token_url(url: &Url) -> Option<Url> {
    if url.host_str() != Some("public-api.wordpress.com") {
        return None;
    }
    let site_id = url
        .path()
        .strip_prefix("/wpcom/v2/sites/")?
        .strip_suffix("/atomic-auth-proxy/file")?
        .parse()
        .ok()
        .map(WpComSiteId)?;
    let mut pairs = url.query_pairs();
    let (name, path) = pairs.next()?;
    if name != "path" || pairs.next().is_some() {
        return None;
    }
    // The proxy's path is already decoded, so each segment is checked as it is.
    let segments = path
        .strip_prefix("/wp-content/")?
        .split('/')
        .map(|segment| is_file_segment(segment).then(|| segment.to_owned()))
        .collect::<Option<Vec<_>>>()?;
    Some(atomic_proxy(site_id, &segments))
}

/// The proxy URL for a file on a private Atomic site, or `None` when `url` isn't one of the
/// site's uploaded files. A Photon URL for one of the site's files counts, because Photon can't
/// read private files.
fn atomic_proxy_url(url: &Url, site_id: WpComSiteId, site_host: &str) -> Option<Url> {
    let site_host = site_host.to_ascii_lowercase();
    let path = if is_photon(url) {
        url.path()
            .strip_prefix('/')?
            .strip_prefix(site_host.as_str())?
    } else if url.host_str() == Some(site_host.as_str()) {
        url.path()
    } else {
        return None;
    };
    // Without this, `example.com` would match a Photon URL for `example.com.au`.
    if !path.starts_with('/') {
        return None;
    }
    let file = &path[path.find("/wp-content/")? + "/wp-content/".len()..];
    Some(atomic_proxy(site_id, &file_segments(file)?))
}

fn atomic_proxy(site_id: WpComSiteId, segments: &[String]) -> Url {
    let mut proxy = Url::parse(&format!("{ATOMIC_PROXY}/{site_id}/atomic-auth-proxy/file"))
        .expect("the proxy URL is valid");
    proxy
        .query_pairs_mut()
        .append_pair("path", &format!("/wp-content/{}", segments.join("/")));
    proxy
}

/// A WordPress.com site's subdomain, such as `example` in `example.wordpress.com`.
fn is_site_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Decodes a file's path, as it appears in a URL, into its segments. Returns `None` for an empty
/// path, or one with a segment that could reach outside the uploads folder.
fn file_segments(path: &str) -> Option<Vec<String>> {
    path.split('/')
        .map(|segment| {
            let decoded = percent_decode_str(segment).decode_utf8().ok()?;
            is_file_segment(&decoded).then(|| decoded.into_owned())
        })
        .collect()
}

fn is_file_segment(segment: &str) -> bool {
    !matches!(segment, "" | "." | "..")
        && !segment
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '?' | '#') || c.is_control())
}

/// The parameters a WordPress.com file host reads to size and encode an image. Every other
/// parameter is dropped from an address sent the token, so it can only ever fetch the file.
fn is_sizing_parameter(name: &str, value: &str) -> bool {
    const SIZING: &[&str] = &[
        "w", "h", "resize", "fit", "crop", "zoom", "quality", "strip", "ssl",
    ];
    SIZING.contains(&name)
        && !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ',' || c == '.')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photon::PhotonSize;
    use rstest::rstest;

    const SITE_ID: u64 = 257104728;
    const SITE_HOST: &str = "example.wpcomstaging.com";

    fn request(url: &str, site: ImageSite) -> ImageRequest {
        image_request(
            url.to_string(),
            PhotonOptions {
                size: PhotonSize::Width { width: 400 },
                quality: None,
            },
            site,
            PhotonFormat::Jpeg,
        )
    }

    fn atomic() -> ImageSite {
        ImageSite::PrivateAtomic {
            site_id: WpComSiteId(SITE_ID),
            site_host: SITE_HOST.to_string(),
        }
    }

    fn proxied(path: &str) -> ImageRequest {
        ImageRequest {
            url: format!(
                "https://public-api.wordpress.com/wpcom/v2/sites/{SITE_ID}/atomic-auth-proxy/file?path={path}"
            ),
            sends_wpcom_token: true,
            accept: "image/*".to_string(),
        }
    }

    #[test]
    fn public_images_go_through_photon() {
        assert_eq!(
            request("https://example.com/a.jpg", ImageSite::Public),
            ImageRequest {
                url: "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=400&ssl=1"
                    .to_string(),
                sends_wpcom_token: false,
                accept: "image/*".to_string(),
            }
        );
    }

    #[rstest]
    #[case::https("https://site.wordpress.com/wp-content/uploads/a.jpg")]
    #[case::http_upgraded("http://site.wordpress.com/wp-content/uploads/a.jpg")]
    fn private_wordpress_com_images_keep_their_host_and_send_the_token(#[case] url: &str) {
        assert_eq!(
            request(url, ImageSite::PrivateWpCom),
            ImageRequest {
                url: "https://site.wordpress.com/wp-content/uploads/a.jpg?quality=80&strip=info&w=400"
                    .to_string(),
                sends_wpcom_token: true,
                accept: "image/*".to_string(),
            }
        );
    }

    #[rstest]
    #[case::private_wordpress_com(ImageSite::PrivateWpCom)]
    #[case::private_atomic(atomic())]
    fn images_on_other_hosts_are_public(#[case] site: ImageSite) {
        assert_eq!(
            request("https://other.example/a.jpg", site),
            request("https://other.example/a.jpg", ImageSite::Public)
        );
    }

    #[rstest]
    #[case::site_host("https://example.wpcomstaging.com/wp-content/uploads/2026/12/a.jpg?w=100")]
    #[case::uppercase_host("https://EXAMPLE.wpcomstaging.com/wp-content/uploads/2026/12/a.jpg")]
    #[case::through_photon(
        "https://i0.wp.com/example.wpcomstaging.com/wp-content/uploads/2026/12/a.jpg?w=100&ssl=1"
    )]
    #[case::subdirectory_install(
        "https://example.wpcomstaging.com/blog/wp-content/uploads/2026/12/a.jpg"
    )]
    fn private_atomic_files_go_through_the_proxy(#[case] url: &str) {
        assert_eq!(
            request(url, atomic()),
            proxied("%2Fwp-content%2Fuploads%2F2026%2F12%2Fa.jpg")
        );
    }

    #[test]
    fn private_atomic_site_host_is_compared_case_insensitively() {
        let site = ImageSite::PrivateAtomic {
            site_id: WpComSiteId(SITE_ID),
            site_host: "Example.WPComStaging.com".to_string(),
        };
        assert_eq!(
            request("https://example.wpcomstaging.com/wp-content/a.jpg", site),
            proxied("%2Fwp-content%2Fa.jpg")
        );
    }

    #[test]
    fn private_atomic_page_that_isnt_an_upload_is_public() {
        assert_eq!(
            request("https://example.wpcomstaging.com/a.jpg", atomic()),
            request("https://example.wpcomstaging.com/a.jpg", ImageSite::Public)
        );
    }

    #[test]
    fn private_atomic_wordpress_com_images_send_the_token() {
        assert_eq!(
            request("https://site.files.wordpress.com/a.jpg", atomic()),
            request(
                "https://site.files.wordpress.com/a.jpg",
                ImageSite::PrivateWpCom
            )
        );
    }

    #[test]
    fn private_self_hosted_images_are_unchanged() {
        assert_eq!(
            request(
                "https://example.com/wp-content/a.jpg",
                ImageSite::PrivateSelfHosted
            ),
            ImageRequest {
                url: "https://example.com/wp-content/a.jpg".to_string(),
                sends_wpcom_token: false,
                accept: "image/*".to_string(),
            }
        );
    }

    #[rstest]
    #[case::public(ImageSite::Public)]
    #[case::private_wordpress_com(ImageSite::PrivateWpCom)]
    #[case::private_atomic(atomic())]
    #[case::private_self_hosted(ImageSite::PrivateSelfHosted)]
    fn mshots_are_sized_without_the_token(#[case] site: ImageSite) {
        assert_eq!(
            request(
                "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?w=100",
                site
            ),
            ImageRequest {
                url: "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?w=400".to_string(),
                sends_wpcom_token: false,
                accept: "image/*".to_string(),
            }
        );
    }

    #[rstest]
    #[case::public(ImageSite::Public)]
    #[case::private_wordpress_com(ImageSite::PrivateWpCom)]
    #[case::private_atomic(atomic())]
    fn non_web_urls_are_unchanged(#[case] site: ImageSite) {
        assert_eq!(
            request("data:image/png;base64,AAAA", site),
            ImageRequest {
                url: "data:image/png;base64,AAAA".to_string(),
                sends_wpcom_token: false,
                accept: "image/*".to_string(),
            }
        );
    }

    const FILE: &str = "https://site.wordpress.com/wp-content/uploads/2026/12/a.jpg";

    #[rstest]
    #[case::uploaded_file(FILE)]
    #[case::uppercase_host("https://SITE.WordPress.COM/wp-content/uploads/2026/12/a.jpg")]
    #[case::http("http://site.wordpress.com/wp-content/uploads/2026/12/a.jpg")]
    #[case::files_host("https://site.files.wordpress.com/2026/12/a.jpg")]
    #[case::files_folder("https://site.wordpress.com/files/2026/12/a.jpg")]
    #[case::other_parameters_dropped(
        "https://site.wordpress.com/wp-content/uploads/2026/12/a.jpg?rest_route=/wp/v2/posts/1&_method=DELETE"
    )]
    #[case::fragment_dropped("https://site.wordpress.com/wp-content/uploads/2026/12/a.jpg#x")]
    fn uploaded_files_are_rebuilt_for_the_token(#[case] url: &str) {
        assert_eq!(wpcom_token_url(url.to_string()).as_deref(), Some(FILE));
    }

    #[test]
    fn sizing_parameters_are_kept_for_the_token() {
        assert_eq!(
            wpcom_token_url(format!(
                "{FILE}?w=400&ver=2&resize=300,200&quality=80&strip=info"
            ))
            .as_deref(),
            Some(format!("{FILE}?w=400&resize=300,200&quality=80&strip=info").as_str())
        );
    }

    #[test]
    fn file_names_are_decoded_once() {
        assert_eq!(
            wpcom_token_url(
                "https://site.files.wordpress.com/2026/12/caf%C3%A9%20a.jpg".to_string()
            )
            .as_deref(),
            Some("https://site.wordpress.com/wp-content/uploads/2026/12/caf%C3%A9%20a.jpg")
        );
    }

    #[rstest]
    #[case::api("https://public-api.wordpress.com/wp/v2/sites/1/posts/2?_method=DELETE")]
    #[case::api_file_name("https://public-api.wordpress.com/rest/v1.1/me/a.jpg")]
    #[case::site_page("https://site.wordpress.com/a.jpg")]
    #[case::site_api("https://site.wordpress.com/wp-json/wp/v2/posts/1")]
    #[case::bare_wordpress_com("https://wordpress.com/wp-content/uploads/a.jpg")]
    #[case::two_labels("https://a.b.wordpress.com/wp-content/uploads/a.jpg")]
    #[case::photon("https://i0.wp.com/site.wordpress.com/wp-content/uploads/a.jpg")]
    #[case::wp_com("https://s0.wp.com/wp-content/uploads/a.jpg")]
    #[case::lookalike_host("https://site.wordpress.com.evil.example/wp-content/uploads/a.jpg")]
    #[case::other_host("https://example.wpcomstaging.com/wp-content/uploads/a.jpg")]
    #[case::uploads_folder_only("https://site.wordpress.com/wp-content/uploads/")]
    #[case::encoded_slash("https://site.wordpress.com/wp-content/uploads/a%2F..%2F..%2Fwp-json")]
    #[case::encoded_backslash("https://site.wordpress.com/wp-content/uploads/a%5C..%5Cb.jpg")]
    #[case::empty_segment("https://site.wordpress.com/wp-content/uploads/2026//a.jpg")]
    #[case::not_a_url("not a url")]
    fn other_addresses_are_never_sent_the_token(#[case] url: &str) {
        assert_eq!(wpcom_token_url(url.to_string()), None);
    }

    #[test]
    fn dot_segments_cant_leave_the_uploads_folder() {
        // `Url` resolves `..` before the path is read, so this is no longer an uploaded file.
        assert_eq!(
            wpcom_token_url(
                "https://site.wordpress.com/wp-content/uploads/../../wp-json/a".to_string()
            ),
            None
        );
    }

    #[rstest]
    #[case::proxy(
        "https://public-api.wordpress.com/wpcom/v2/sites/257104728/atomic-auth-proxy/file?path=%2Fwp-content%2Fuploads%2Fa.jpg",
        true
    )]
    #[case::extra_parameter(
        "https://public-api.wordpress.com/wpcom/v2/sites/257104728/atomic-auth-proxy/file?path=%2Fwp-content%2Fa.jpg&_method=DELETE",
        false
    )]
    #[case::outside_wp_content(
        "https://public-api.wordpress.com/wpcom/v2/sites/257104728/atomic-auth-proxy/file?path=%2Fwp-config.php",
        false
    )]
    #[case::dot_segment(
        "https://public-api.wordpress.com/wpcom/v2/sites/257104728/atomic-auth-proxy/file?path=%2Fwp-content%2F..%2Fwp-config.php",
        false
    )]
    #[case::other_endpoint(
        "https://public-api.wordpress.com/wpcom/v2/sites/257104728/other/file?path=%2Fwp-content%2Fa.jpg",
        false
    )]
    fn only_proxy_urls_for_uploaded_files_are_sent_the_token(
        #[case] url: &str,
        #[case] sent: bool,
    ) {
        assert_eq!(
            wpcom_token_url(url.to_string()).as_deref(),
            sent.then_some(url)
        );
    }

    #[test]
    fn private_wordpress_com_files_load_from_the_uploads_folder() {
        assert_eq!(
            request(
                "https://site.files.wordpress.com/2026/12/a.jpg?w=100",
                ImageSite::PrivateWpCom
            ),
            ImageRequest {
                url: "https://site.wordpress.com/wp-content/uploads/2026/12/a.jpg?quality=80&strip=info&w=400"
                    .to_string(),
                sends_wpcom_token: true,
                accept: "image/*".to_string(),
            }
        );
    }

    #[rstest]
    #[case::api("https://public-api.wordpress.com/wp/v2/sites/1/posts/2.jpg?_method=DELETE")]
    #[case::site_page("https://site.wordpress.com/a.jpg")]
    fn private_wordpress_com_addresses_that_arent_files_get_no_token(#[case] url: &str) {
        assert!(!request(url, ImageSite::PrivateWpCom).sends_wpcom_token);
    }

    #[test]
    fn private_atomic_photon_url_for_a_longer_host_is_not_proxied() {
        let photon = "https://i0.wp.com/example.wpcomstaging.com.au/wp-content/uploads/a.jpg";
        assert!(!request(photon, atomic()).sends_wpcom_token);
    }

    #[test]
    fn private_atomic_file_names_are_encoded_once() {
        assert_eq!(
            request(
                "https://example.wpcomstaging.com/wp-content/uploads/caf%C3%A9.jpg",
                atomic()
            ),
            proxied("%2Fwp-content%2Fuploads%2Fcaf%C3%A9.jpg")
        );
    }

    #[rstest]
    #[case::jpeg(PhotonFormat::Jpeg, "image/*")]
    #[case::webp(PhotonFormat::Webp, "image/webp,image/*")]
    fn the_format_picks_the_accept_header(#[case] format: PhotonFormat, #[case] accept: &str) {
        let options = PhotonOptions {
            size: PhotonSize::Width { width: 400 },
            quality: None,
        };
        let request = image_request(
            "https://example.com/a.jpg".to_string(),
            options,
            ImageSite::Public,
            format,
        );
        assert_eq!(request.accept, accept);
    }
}
