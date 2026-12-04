//! Building image URLs for Photon, WordPress.com's image CDN.
//!
//! Photon serves `https://i0.wp.com/<host><path>` as a resized copy of `https://<host><path>`,
//! controlled by query parameters. See <https://developer.wordpress.com/docs/photon/>.

use url::{Position, Url};

/// The quality Photon uses when [`PhotonOptions::quality`] is `None`.
const DEFAULT_QUALITY: u8 = 80;

/// The file extensions Photon resizes, compared case-insensitively.
///
/// SVG is left out because it's already small and scales without resizing. Photon refuses ICO
/// files, and sends BMP files back as JPEG.
const RESIZABLE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "heic", "avif", "bmp"];

/// Query parameters that can be dropped without changing which image the server sends. All but
/// `ver` size or encode the image. `ver` is the version WordPress adds to break caches.
const DROPPABLE_PARAMETERS: &[&str] = &[
    "w", "h", "resize", "fit", "s", "crop", "zoom", "quality", "strip", "ssl", "ver",
];

/// How Photon should size an image. All sizes are in pixels.
///
/// A size of 0 means "no size". When only one value of `Crop` or `Fit` is 0, the image is scaled
/// to the other value instead.
///
/// Photon never enlarges an image to a `Width`, `Height` or `Fit`: a smaller image keeps its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PhotonSize {
    /// Scale to this width, keeping the aspect ratio (`w=`).
    Width { width: u32 },
    /// Scale to this height, keeping the aspect ratio (`h=`).
    Height { height: u32 },
    /// Crop to exactly this size (`resize=w,h`), enlarging the image if needed. Photon only
    /// enlarges a crop up to 2,000 pixels a side: past that, a smaller image comes back uncropped.
    Crop { width: u32, height: u32 },
    /// Scale to fit inside this box, keeping the aspect ratio (`fit=w,h`).
    Fit { width: u32, height: u32 },
}

/// How [`photon_url`] should resize an image.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhotonOptions {
    pub size: PhotonSize,
    /// The JPEG and WebP quality, from 1 to 100. Values outside that range are clamped. `None`
    /// means 80.
    #[uniffi(default = None)]
    pub quality: Option<u8>,
}

/// Returns a URL for `image_url` resized by Photon, or `image_url` unchanged when Photon can't
/// resize it.
///
/// - A URL that isn't `http` or `https`, or whose file extension isn't an image type Photon
///   resizes, is returned unchanged.
/// - A URL with a port other than the scheme's default is returned unchanged, so that image isn't
///   resized. This is a Photon limitation: Photon can't fetch from other ports.
/// - A WordPress.com site screenshot (see [`is_mshots_url`]) keeps its own host and gets `w` and
///   `h` parameters, because it sizes itself.
/// - A URL already on Photon (see [`is_photon_url`]) keeps its Photon host and gets new
///   parameters.
/// - A file hosted on `wordpress.com` or one of its subdomains keeps its host, and its size
///   parameters are replaced. Photon can't fetch images from private WordPress.com sites, and
///   these hosts take the same parameters.
/// - Any other image goes through `i0.wp.com`, without its size and `ver` parameters or fragment. If its
///   query has any other parameter, it is returned unchanged: Photon ignores the query, so the
///   parameter might be needed to fetch the right image.
///
/// Photon can only fetch public images. Don't use this for an image on a private self-hosted
/// site.
#[uniffi::export]
pub fn photon_url(image_url: String, options: PhotonOptions) -> String {
    let Some(url) = parse_web_url(&image_url) else {
        return image_url;
    };

    if is_mshots(&url) {
        return mshots_url(url, options.size).unwrap_or(image_url);
    }

    if is_photon(&url) {
        let ssl = url
            .query_pairs()
            .any(|(key, value)| key == "ssl" && value == "1");
        return with_query(&url[..Position::AfterPath], &[], &options, ssl);
    }

    if !has_resizable_extension(&url) {
        return image_url;
    }

    let other_parameters = kept_parameters(&url);

    if url.host_str().is_some_and(is_wordpress_com_host) {
        return with_query(
            &url[..Position::AfterPath],
            &other_parameters,
            &options,
            false,
        );
    }

    if !other_parameters.is_empty() || url.port().is_some() {
        return image_url;
    }

    let address = &url[Position::BeforeHost..Position::AfterPath];
    with_query(
        &format!("https://i0.wp.com/{address}"),
        &[],
        &options,
        url.scheme() == "https",
    )
}

/// Returns true when `url`'s host is a Photon server, such as `i0.wp.com`.
#[uniffi::export]
pub fn is_photon_url(url: String) -> bool {
    parse_web_url(&url).is_some_and(|url| is_photon(&url))
}

/// Returns true when `url` is a WordPress.com site screenshot (mShots), which sizes itself.
#[uniffi::export]
pub fn is_mshots_url(url: String) -> bool {
    parse_web_url(&url).is_some_and(|url| is_mshots(&url))
}

pub(crate) fn parse_web_url(url: &str) -> Option<Url> {
    Url::parse(url)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
}

/// `Url` lowercases the host, so these comparisons are case-insensitive.
pub(crate) fn is_photon(url: &Url) -> bool {
    url.host_str()
        .and_then(|host| host.strip_suffix(".wp.com"))
        .and_then(|server| server.strip_prefix('i'))
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

pub(crate) fn is_mshots(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| host == "wp.com" || host.ends_with(".wp.com"))
        && url.path().contains("/mshots/")
}

pub(crate) fn is_wordpress_com_host(host: &str) -> bool {
    host == "wordpress.com" || host.ends_with(".wordpress.com")
}

fn has_resizable_extension(url: &Url) -> bool {
    url.path_segments()
        .and_then(|mut segments| segments.next_back())
        .and_then(|file_name| file_name.rsplit_once('.'))
        .is_some_and(|(_, extension)| {
            RESIZABLE_EXTENSIONS
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

/// Returns `(w, h)` for a size, either of which may be absent. `None` means no size at all.
fn width_and_height(size: PhotonSize) -> (Option<u32>, Option<u32>) {
    let non_zero = |value: u32| (value > 0).then_some(value);
    match size {
        PhotonSize::Width { width } => (non_zero(width), None),
        PhotonSize::Height { height } => (None, non_zero(height)),
        PhotonSize::Crop { width, height } | PhotonSize::Fit { width, height } => {
            (non_zero(width), non_zero(height))
        }
    }
}

/// The Photon size parameter, such as `w=800` or `resize=300,200`, if the size isn't zero.
fn size_parameter(size: PhotonSize) -> Option<String> {
    match (size, width_and_height(size)) {
        (PhotonSize::Crop { width, height }, (Some(_), Some(_))) => {
            Some(format!("resize={width},{height}"))
        }
        (PhotonSize::Fit { width, height }, (Some(_), Some(_))) => {
            Some(format!("fit={width},{height}"))
        }
        (_, (Some(width), _)) => Some(format!("w={width}")),
        (_, (None, Some(height))) => Some(format!("h={height}")),
        (_, (None, None)) => None,
    }
}

/// The query's parameters, as written, without those in [`DROPPABLE_PARAMETERS`].
fn kept_parameters(url: &Url) -> Vec<&str> {
    url.query()
        .unwrap_or_default()
        .split('&')
        .filter(|parameter| {
            let name = parameter
                .split_once('=')
                .map_or(*parameter, |(name, _)| name);
            !name.is_empty() && !DROPPABLE_PARAMETERS.contains(&name)
        })
        .collect()
}

/// Appends `kept` and then the Photon query to `base`, a URL with no query or fragment.
fn with_query(base: &str, kept: &[&str], options: &PhotonOptions, ssl: bool) -> String {
    let quality = options.quality.unwrap_or(DEFAULT_QUALITY).clamp(1, 100);
    let mut parameters: Vec<String> = kept.iter().map(|parameter| parameter.to_string()).collect();
    parameters.push(format!("quality={quality}"));
    // Photon already drops EXIF, including location, whenever it re-encodes an image. Ask for it
    // anyway, in case that ever changes.
    parameters.push("strip=info".to_string());
    parameters.extend(size_parameter(options.size));
    if ssl {
        parameters.push("ssl=1".to_string());
    }
    format!("{base}?{}", parameters.join("&"))
}

/// Replaces the `w` and `h` parameters of an mShots URL. Returns `None` for a zero size, so the
/// URL is left as it is.
fn mshots_url(mut url: Url, size: PhotonSize) -> Option<String> {
    let (width, height) = width_and_height(size);
    if width.is_none() && height.is_none() {
        return None;
    }
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| key != "w" && key != "h")
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    {
        let mut query = url.query_pairs_mut();
        query.clear();
        query.extend_pairs(kept);
        if let Some(width) = width {
            query.append_pair("w", &width.to_string());
        }
        if let Some(height) = height {
            query.append_pair("h", &height.to_string());
        }
    }
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn width(width: u32) -> PhotonOptions {
        options(PhotonSize::Width { width })
    }

    fn options(size: PhotonSize) -> PhotonOptions {
        PhotonOptions {
            size,
            quality: None,
        }
    }

    fn photon(url: &str, options: PhotonOptions) -> String {
        photon_url(url.to_string(), options)
    }

    #[rstest]
    #[case::https_image(
        "https://example.com/a.jpg",
        "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::http_image(
        "http://example.com/a.png",
        "https://i0.wp.com/example.com/a.png?quality=80&strip=info&w=800"
    )]
    #[case::size_parameters_and_fragment_dropped(
        "https://example.com/a.jpg?w=100&h=50&resize=1,2&fit=1,2&s=5&crop=1&zoom=2&quality=60&strip=info&ssl=1#x",
        "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::version_dropped(
        "https://example.com/a.jpg?ver=6.4&w=100",
        "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::spec_example(
        "https://example.com/a/b.JPG#top",
        "https://i0.wp.com/example.com/a/b.JPG?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::default_port_dropped(
        "https://example.com:443/a.jpg",
        "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::uppercase_host(
        "https://EXAMPLE.com/a.jpg",
        "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::already_photon_keeps_ssl(
        "https://i2.wp.com/example.com/a.jpg?w=100&ssl=1",
        "https://i2.wp.com/example.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::already_photon_without_ssl(
        "https://i1.wp.com/example.com/a.jpg?w=100#x",
        "https://i1.wp.com/example.com/a.jpg?quality=80&strip=info&w=800"
    )]
    #[case::already_photon_without_extension(
        "https://i0.wp.com/example.com/image?w=100",
        "https://i0.wp.com/example.com/image?quality=80&strip=info&w=800"
    )]
    #[case::photon_like_suffix_is_ordinary_host(
        "https://i0.wp.com.evil.example/a.jpg",
        "https://i0.wp.com/i0.wp.com.evil.example/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::photon_like_prefix_is_ordinary_host(
        "https://xi0.wp.com/a.jpg",
        "https://i0.wp.com/xi0.wp.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::wordpress_com_file(
        "https://example.files.wordpress.com/2024/01/a.jpg?w=100#x",
        "https://example.files.wordpress.com/2024/01/a.jpg?quality=80&strip=info&w=800"
    )]
    #[case::wordpress_com_file_keeps_other_parameters(
        "https://example.files.wordpress.com/a.jpg?w=100&ver=2&h=5&token=a%26b",
        "https://example.files.wordpress.com/a.jpg?token=a%26b&quality=80&strip=info&w=800"
    )]
    #[case::wordpress_com_itself(
        "https://wordpress.com/a.jpg",
        "https://wordpress.com/a.jpg?quality=80&strip=info&w=800"
    )]
    #[case::wordpress_com_lookalike_is_ordinary_host(
        "https://notwordpress.com/a.jpg",
        "https://i0.wp.com/notwordpress.com/a.jpg?quality=80&strip=info&w=800&ssl=1"
    )]
    #[case::mshots(
        "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?w=100&vpw=1200",
        "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?vpw=1200&w=800"
    )]
    #[case::mshots_over_http(
        "http://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com",
        "http://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?w=800"
    )]
    fn resizes_to_a_width(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(photon(input, width(800)), expected);
    }

    #[rstest]
    #[case::width(PhotonSize::Width { width: 300 }, "w=300")]
    #[case::height(PhotonSize::Height { height: 200 }, "h=200")]
    #[case::crop(PhotonSize::Crop { width: 300, height: 200 }, "resize=300,200")]
    #[case::fit(PhotonSize::Fit { width: 300, height: 200 }, "fit=300,200")]
    #[case::crop_without_height(PhotonSize::Crop { width: 300, height: 0 }, "w=300")]
    #[case::crop_without_width(PhotonSize::Crop { width: 0, height: 200 }, "h=200")]
    #[case::fit_without_height(PhotonSize::Fit { width: 300, height: 0 }, "w=300")]
    #[case::fit_without_width(PhotonSize::Fit { width: 0, height: 200 }, "h=200")]
    fn sends_the_size(#[case] size: PhotonSize, #[case] parameter: &str) {
        assert_eq!(
            photon("https://example.com/a.jpg", options(size)),
            format!("https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&{parameter}&ssl=1")
        );
    }

    #[rstest]
    #[case::width(PhotonSize::Width { width: 0 })]
    #[case::height(PhotonSize::Height { height: 0 })]
    #[case::crop(PhotonSize::Crop { width: 0, height: 0 })]
    #[case::fit(PhotonSize::Fit { width: 0, height: 0 })]
    fn sends_no_size_for_zero(#[case] size: PhotonSize) {
        assert_eq!(
            photon("https://example.com/a.jpg", options(size)),
            "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&ssl=1"
        );
    }

    #[rstest]
    #[case::crop(PhotonSize::Crop { width: 300, height: 200 }, "w=300&h=200")]
    #[case::fit(PhotonSize::Fit { width: 300, height: 200 }, "w=300&h=200")]
    #[case::height(PhotonSize::Height { height: 200 }, "h=200")]
    #[case::crop_without_height(PhotonSize::Crop { width: 300, height: 0 }, "w=300")]
    fn sizes_mshots_with_w_and_h(#[case] size: PhotonSize, #[case] parameters: &str) {
        assert_eq!(
            photon(
                "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?h=1&w=1&vpw=1200",
                options(size)
            ),
            format!("https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?vpw=1200&{parameters}")
        );
    }

    #[test]
    fn leaves_mshots_unchanged_for_zero_size() {
        let url = "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com?w=100";
        assert_eq!(photon(url, width(0)), url);
    }

    #[rstest]
    #[case::default(None, "quality=80")]
    #[case::zero(Some(0), "quality=1")]
    #[case::in_range(Some(65), "quality=65")]
    #[case::above_range(Some(255), "quality=100")]
    fn clamps_quality(#[case] quality: Option<u8>, #[case] parameter: &str) {
        let options = PhotonOptions {
            quality,
            ..width(800)
        };
        assert_eq!(
            photon("https://example.com/a.jpg", options),
            format!("https://i0.wp.com/example.com/a.jpg?{parameter}&strip=info&w=800&ssl=1")
        );
    }

    #[rstest]
    fn resizes_each_image_type(
        #[values(
            "jpg", "jpeg", "png", "gif", "webp", "heic", "avif", "bmp", "JPG", "Png", "HEIC",
            "AVIF", "BMP"
        )]
        extension: &str,
    ) {
        assert_eq!(
            photon(&format!("https://example.com/A.{extension}"), width(800)),
            format!(
                "https://i0.wp.com/example.com/A.{extension}?quality=80&strip=info&w=800&ssl=1"
            )
        );
    }

    #[rstest]
    #[case::no_extension("https://example.com/page")]
    #[case::svg("https://example.com/a.svg")]
    #[case::svg_uppercase("https://example.com/a.SVG")]
    #[case::ico("https://example.com/favicon.ico")]
    #[case::wordpress_com_svg("https://example.files.wordpress.com/a.svg")]
    #[case::pdf("https://example.com/a.pdf")]
    #[case::extension_in_directory("https://example.com/a.jpg/page")]
    #[case::extension_in_query("https://example.com/page?file=a.jpg")]
    #[case::other_parameter("https://example.com/a.jpg?id=5")]
    #[case::other_parameter_with_size("https://example.com/a.jpg?w=100&id=5#x")]
    #[case::signed_url("https://cdn.example.com/a.jpg?X-Amz-Signature=abc&X-Amz-Expires=300")]
    #[case::empty_value("https://example.com/a.jpg?download")]
    #[case::wordpress_com_non_image("https://example.files.wordpress.com/a.pdf")]
    #[case::empty("")]
    #[case::not_a_url("not a url")]
    #[case::relative("/a.jpg")]
    #[case::data("data:image/png;base64,iVBORw0KGgo=")]
    #[case::file("file:///a.jpg")]
    #[case::ftp("ftp://example.com/a.jpg")]
    #[case::non_default_port("https://example.com:8443/a.jpg")]
    #[case::local_dev_site("http://localhost:8888/wp-content/uploads/a.jpg")]
    fn leaves_unchanged(#[case] input: &str) {
        assert_eq!(photon(input, width(800)), input);
    }

    #[rstest]
    #[case::i0("https://i0.wp.com/example.com/a.jpg", true)]
    #[case::i12("https://i12.wp.com/example.com/a.jpg", true)]
    #[case::uppercase("https://I1.WP.COM/example.com/a.jpg", true)]
    #[case::http("http://i0.wp.com/example.com/a.jpg", true)]
    #[case::no_digits("https://i.wp.com/example.com/a.jpg", false)]
    #[case::other_server("https://files.wp.com/a.jpg", false)]
    #[case::letters_after_digits("https://i0a.wp.com/a.jpg", false)]
    #[case::prefix("https://xi0.wp.com/a.jpg", false)]
    #[case::suffix("https://i0.wp.com.evil.example/a.jpg", false)]
    #[case::path_only("https://example.com/i0.wp.com/a.jpg", false)]
    #[case::not_a_url("i0.wp.com/a.jpg", false)]
    fn recognises_photon_urls(#[case] url: &str, #[case] expected: bool) {
        assert_eq!(is_photon_url(url.to_string()), expected);
    }

    #[rstest]
    #[case::s0("https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com", true)]
    #[case::uppercase_host("https://S0.WP.COM/mshots/v1/example.com", true)]
    #[case::other_path("https://s0.wp.com/i/a.png", false)]
    #[case::other_host("https://example.com/mshots/v1/example.com", false)]
    #[case::lookalike_host("https://evilwp.com/mshots/v1/example.com", false)]
    fn recognises_mshots_urls(#[case] url: &str, #[case] expected: bool) {
        assert_eq!(is_mshots_url(url.to_string()), expected);
    }
}
