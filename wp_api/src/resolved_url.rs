use crate::parsed_url::{ParsedUrl, QueryPair, QueryPairError};
use std::sync::Arc;
use url::Url;

/// A REST URL resolved against a specific site, retaining enough context to emit
/// both halves a preloading editor needs: the request URL to fetch, and the
/// canonical, origin-less route key that `@wordpress/api-fetch`'s preload
/// middleware matches on.
///
/// `ApiUrlResolver::resolve` returns this instead of a bare [`ParsedUrl`]. The
/// request URL and the cache key are two projections of the same resolved
/// endpoint: [`ResolvedUrl::url`] for the request, and
/// [`ResolvedUrl::canonical_route_key`] for the preload key.
#[derive(Debug, Clone, uniffi::Object)]
pub struct ResolvedUrl {
    /// Request URL in the site's advertised form (`…/wp-json/…` or
    /// `…?rest_route=…`). This is the URL to actually fetch.
    inner: Url,
    /// The route as the editor's `api-fetch` sees it, such as `/wp/v2/themes`:
    /// one leading slash, no trailing slash, and on WordPress.com no
    /// `sites/{id}` segment, because the editor adds that after preloading.
    preload_path: String,
}

impl ResolvedUrl {
    /// The request URL as a borrowed string slice — the Rust-side, zero-copy
    /// counterpart to [`url`](Self::url), mirroring [`ParsedUrl::as_str`]. Not
    /// exported across the FFI (a borrow can't cross it), so Swift/Kotlin use
    /// `url()` instead.
    pub fn as_str(&self) -> &str {
        self.inner.as_str()
    }
}

#[uniffi::export]
impl ResolvedUrl {
    /// Assembles a `ResolvedUrl` from its parts.
    ///
    /// Exported so foreign [`ApiUrlResolver`](crate::request::endpoint::ApiUrlResolver)
    /// implementations can build the value their `resolve` returns. `url` is the
    /// request URL. `preload_path` is the route the editor requests, such as
    /// `/wp/v2/themes`, without any WordPress.com `sites/{id}` segment. Leading
    /// and trailing slashes are normalized, so `wp/v2/themes/` works too.
    #[uniffi::constructor]
    pub fn new(url: Arc<ParsedUrl>, preload_path: String) -> Arc<Self> {
        Arc::new(Self {
            inner: url.inner.clone(),
            preload_path: format!("/{}", preload_path.trim_matches('/')),
        })
    }

    /// The request URL to actually fetch, as a string. Mirrors
    /// [`ParsedUrl::url`], so a `resolve(...).url()` call site keeps returning
    /// the same string it did when `resolve` returned a `ParsedUrl`.
    pub fn url(&self) -> String {
        self.inner.to_string()
    }

    /// The request URL to actually fetch, as a [`ParsedUrl`] — the escape hatch
    /// for anywhere a `ParsedUrl` is needed (further query edits, comparisons).
    pub fn parsed_url(&self) -> Arc<ParsedUrl> {
        Arc::new(ParsedUrl::new(self.inner.clone()))
    }

    /// A copy with `pairs` appended to the request URL's query. The canonical
    /// route key gains the same pairs and keeps its path.
    ///
    /// Delegates to [`ParsedUrl::by_appending_query_pairs`] so the encoding
    /// matches the request URL exactly.
    ///
    /// # Errors
    ///
    /// Returns [`QueryPairError::ReservedName`] for a pair named `rest_route`,
    /// or any spelling PHP reads as `rest_route`, for the same reason
    /// [`ParsedUrl::by_appending_query_pairs`] does.
    pub fn by_appending_query_pairs(
        &self,
        pairs: Vec<QueryPair>,
    ) -> Result<Arc<ResolvedUrl>, QueryPairError> {
        let appended = ParsedUrl::new(self.inner.clone()).by_appending_query_pairs(pairs)?;
        Ok(Arc::new(Self {
            inner: appended.inner.clone(),
            preload_path: self.preload_path.clone(),
        }))
    }

    /// The origin-less `path[?query]` that `@wordpress/api-fetch`'s preload
    /// middleware matches a request against, such as
    /// `/wp/v2/themes?context=edit`.
    ///
    /// The key is the same on pretty (`…/wp-json/…`) and plain
    /// (`…?rest_route=…`) permalink sites. It has no `?` when there is no query.
    /// The query leaves out `rest_route` and encodes names and values the way
    /// JavaScript's `encodeURIComponent` does, as `api-fetch`'s `normalizePath`
    /// does. Form encoding would write a space as `+`, which `normalizePath`
    /// turns into `%2B`, so the key would never match.
    pub fn canonical_route_key(&self) -> String {
        let query = self
            .inner
            .query_pairs()
            .filter(|(name, _)| name != "rest_route")
            .map(|(name, value)| {
                format!(
                    "{}={}",
                    encode_uri_component(&name),
                    encode_uri_component(&value)
                )
            })
            .collect::<Vec<_>>()
            .join("&");

        if query.is_empty() {
            self.preload_path.clone()
        } else {
            format!("{}?{}", self.preload_path, query)
        }
    }
}

/// Percent-encodes `value` like JavaScript's `encodeURIComponent`, which leaves
/// only ASCII letters, digits and `-_.!~*'()` unescaped.
fn encode_uri_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    /// Builds a `ResolvedUrl` the way a resolver would, for exercising the
    /// projections in isolation from `ApiUrlResolver::resolve`.
    fn resolved(request_url: &str, preload_path: &str) -> Arc<ResolvedUrl> {
        ResolvedUrl::new(
            ParsedUrl::parse(request_url)
                .expect("valid request url")
                .into(),
            preload_path.to_string(),
        )
    }

    fn query_pairs(pairs: &[(&str, &str)]) -> Vec<QueryPair> {
        pairs
            .iter()
            .map(|(name, value)| QueryPair {
                name: name.to_string(),
                value: value.to_string(),
            })
            .collect()
    }

    #[test]
    fn url_accessors_return_the_request_url() {
        let resolved = resolved(
            "https://example.com/wp-json/wp/v2/themes?context=edit",
            "/wp/v2/themes",
        );
        let expected = "https://example.com/wp-json/wp/v2/themes?context=edit";
        // `url()` mirrors `ParsedUrl::url()` — the owned URL string.
        assert_eq!(resolved.url(), expected);
        // `as_str()` mirrors `ParsedUrl::as_str()` — the same value, borrowed.
        assert_eq!(resolved.as_str(), expected);
        // `parsed_url()` is the escape hatch to the `ParsedUrl` object; its own
        // `url()` returns the same string.
        assert_eq!(resolved.parsed_url().url(), expected);
    }

    #[test]
    fn appending_query_pairs_preserves_route_path_and_extends_the_request_url() {
        let resolved = resolved("https://example.com/wp-json/wp/v2/themes", "/wp/v2/themes");
        let appended = resolved
            .by_appending_query_pairs(query_pairs(&[("context", "edit"), ("status", "active")]))
            .expect("no reserved names");
        assert_eq!(
            appended.url(),
            "https://example.com/wp-json/wp/v2/themes?context=edit&status=active"
        );
        assert_eq!(
            appended.canonical_route_key(),
            "/wp/v2/themes?context=edit&status=active"
        );
    }

    #[rstest]
    #[case::pretty("https://example.com/wp-json/wp/v2/themes")]
    #[case::plain("https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes")]
    fn appending_a_rest_route_pair_is_rejected(#[case] request_url: &str) {
        let resolved = resolved(request_url, "/wp/v2/themes");
        assert_eq!(
            resolved
                .by_appending_query_pairs(query_pairs(&[("rest.route", "/wp/v2/users")]))
                .map(|appended| appended.url()),
            Err(QueryPairError::ReservedName {
                name: "rest.route".to_string()
            })
        );
    }

    /// A query-less resolved URL keys on the bare path — no trailing `?`.
    #[rstest]
    #[case::pretty("https://example.com/wp-json/wp/v2/themes")]
    #[case::plain("https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes")]
    fn canonical_route_key_without_query_is_the_bare_path(#[case] request_url: &str) {
        let resolved = resolved(request_url, "/wp/v2/themes");
        assert_eq!(resolved.canonical_route_key(), "/wp/v2/themes");
    }

    /// The crux: pretty and plain request URLs for the same endpoint produce a
    /// byte-identical key. `rest_route` is dropped; the remaining pairs re-encode
    /// identically.
    #[rstest]
    #[case::two_pairs(
        "https://example.com/wp-json/wp/v2/themes?context=edit&status=active",
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&context=edit&status=active",
        "/wp/v2/themes?context=edit&status=active"
    )]
    #[case::encoded_value(
        "https://example.com/wp-json/wp/v2/themes?exclude=core%2Cgutenberg",
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&exclude=core%2Cgutenberg",
        "/wp/v2/themes?exclude=core%2Cgutenberg"
    )]
    #[case::space(
        "https://example.com/wp-json/wp/v2/themes?search=hello+world",
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&search=hello+world",
        "/wp/v2/themes?search=hello%20world"
    )]
    #[case::characters_encode_uri_component_keeps(
        "https://example.com/wp-json/wp/v2/themes?search=it%27s%21%2A%28x%29~",
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&search=it%27s%21%2A%28x%29~",
        "/wp/v2/themes?search=it's!*(x)~"
    )]
    #[case::non_ascii_and_array_name(
        "https://example.com/wp-json/wp/v2/themes?tags%5B%5D=caf%C3%A9",
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&tags%5B%5D=caf%C3%A9",
        "/wp/v2/themes?tags%5B%5D=caf%C3%A9"
    )]
    fn canonical_route_key_is_identical_across_permalink_forms(
        #[case] pretty_url: &str,
        #[case] plain_url: &str,
        #[case] expected_key: &str,
    ) {
        let pretty = resolved(pretty_url, "/wp/v2/themes");
        let plain = resolved(plain_url, "/wp/v2/themes");
        assert_eq!(pretty.canonical_route_key(), expected_key);
        assert_eq!(plain.canonical_route_key(), expected_key);
    }

    #[rstest]
    #[case::no_leading_slash("wp/v2/themes")]
    #[case::trailing_slash("/wp/v2/themes/")]
    #[case::both("wp/v2/themes/")]
    fn preload_path_slashes_are_normalized(#[case] preload_path: &str) {
        let resolved = resolved("https://example.com/wp-json/wp/v2/themes", preload_path);
        assert_eq!(resolved.canonical_route_key(), "/wp/v2/themes");
    }
}
