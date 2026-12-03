//! Deciding how to load a remote image: through Photon, from a WordPress.com host with the
//! account's token, or through the authenticated proxy for private Atomic sites.

use crate::photon::{
    PhotonOptions, is_mshots, is_photon, is_wordpress_com_host, parse_web_url, photon_url,
};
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
    PrivateAtomic { site_id: u64, site_host: String },
    /// A private self-hosted site. Its images load as they are: Photon can't read them, and no
    /// WordPress.com proxy serves them.
    PrivateSelfHosted,
}

/// The format Photon sends resized images in. Photon picks it from the request's `Accept` header,
/// not from the URL.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ImageFormat {
    /// JPEG for photos and GIF for animated images, which every image view can show.
    #[default]
    Jpeg,
    /// WebP, which is about 60% smaller than JPEG. Animated GIFs become animated WebP, so only use
    /// this where the image view can animate WebP.
    Webp,
}

impl ImageFormat {
    fn accept_header(self) -> &'static str {
        match self {
            ImageFormat::Jpeg => "image/*",
            ImageFormat::Webp => "image/webp,image/*",
        }
    }
}

/// What to fetch for an image.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageRequest {
    pub url: String,
    /// Whether to send the account's WordPress.com token. Only ever true when
    /// [`may_send_wpcom_token`] allows `url`.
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
    format: ImageFormat,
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
            if url.host_str().is_some_and(is_wordpress_com_host) {
                with_token(photon_url(with_https(url), options))
            } else {
                public(photon_url(image_url, options))
            }
        }
        ImageSite::PrivateAtomic { site_id, site_host } => {
            match atomic_proxy_url(&url, site_id, &site_host) {
                Some(proxy_url) => with_token(proxy_url),
                None => image_url_and_token(image_url, options, ImageSite::PrivateWpCom),
            }
        }
    }
}

/// Returns true when `url` may be sent the account's WordPress.com token: an `https` URL on
/// `wordpress.com`, `wp.com`, or a subdomain of either.
///
/// Use this to decide whether to send the token again when a request is redirected.
#[uniffi::export]
pub fn may_send_wpcom_token(url: String) -> bool {
    parse_web_url(&url).is_some_and(|url| allows_token(&url))
}

pub(crate) fn allows_token(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|host| {
            is_wordpress_com_host(host) || host == "wp.com" || host.ends_with(".wp.com")
        })
}

fn public(url: String) -> (String, bool) {
    (url, false)
}

fn with_token(url: String) -> (String, bool) {
    let sends_wpcom_token = may_send_wpcom_token(url.clone());
    (url, sends_wpcom_token)
}

fn with_https(mut url: Url) -> String {
    // Only fails for schemes that can't become `https`; `parse_web_url` allows `http` only.
    let _ = url.set_scheme("https");
    url.into()
}

/// The proxy URL for a file on a private Atomic site, or `None` when `url` isn't one of the
/// site's uploaded files. A Photon URL for one of the site's files counts, because Photon can't
/// read private files.
fn atomic_proxy_url(url: &Url, site_id: u64, site_host: &str) -> Option<String> {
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
    let file = &path[path.find("/wp-content/")?..];

    let mut proxy = Url::parse(&format!("{ATOMIC_PROXY}/{site_id}/atomic-auth-proxy/file"))
        .expect("the proxy URL is valid");
    proxy.query_pairs_mut().append_pair("path", file);
    Some(proxy.into())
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
            ImageFormat::Jpeg,
        )
    }

    fn atomic() -> ImageSite {
        ImageSite::PrivateAtomic {
            site_id: SITE_ID,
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
            site_id: SITE_ID,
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

    #[rstest]
    #[case("https://wordpress.com/a", true)]
    #[case("https://site.wordpress.com/a", true)]
    #[case("https://site.files.wordpress.com/a", true)]
    #[case("https://public-api.wordpress.com/a", true)]
    #[case("https://wp.com/a", true)]
    #[case("https://i0.wp.com/a", true)]
    #[case("https://SITE.WordPress.COM/a", true)]
    #[case("http://site.wordpress.com/a", false)]
    #[case("https://wordpress.com.evil.example/a", false)]
    #[case("https://evilwordpress.com/a", false)]
    #[case("https://notwp.com/a", false)]
    #[case("https://example.wpcomstaging.com/a", false)]
    #[case("not a url", false)]
    fn decides_which_hosts_get_the_token(#[case] url: &str, #[case] expected: bool) {
        assert_eq!(may_send_wpcom_token(url.to_string()), expected);
    }

    #[rstest]
    #[case::jpeg(ImageFormat::Jpeg, "image/*")]
    #[case::webp(ImageFormat::Webp, "image/webp,image/*")]
    fn the_format_picks_the_accept_header(#[case] format: ImageFormat, #[case] accept: &str) {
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
