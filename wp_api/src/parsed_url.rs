use std::fmt;
use std::fmt::Display;
use std::fmt::Write;
use std::str::FromStr;
use std::sync::Arc;
use url::{Position, Url};
use wp_localization::{MessageBundle, WpMessages, WpSupportsLocalization};
use wp_localization_macro::WpDeriveLocalizable;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, uniffi::Object)]
#[uniffi::export(Eq, Hash)]
pub struct ParsedUrl {
    pub inner: Url,
}

impl ParsedUrl {
    pub fn new(url: Url) -> Self {
        Self { inner: url }
    }

    pub fn as_str(&self) -> &str {
        self.inner.as_str()
    }

    pub fn by_extending_and_splitting_by_forward_slash<I>(&self, segments: I) -> Url
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        self.inner
            .clone()
            .extend(segments.into_iter().flat_map(|s| {
                s.as_ref()
                    .split('/')
                    .filter_map(|x| match x.trim() {
                        "" => None,
                        y => Some(y.to_string()),
                    })
                    .collect::<Vec<String>>()
            }))
            .expect("ParsedUrl is already parsed, so this can't result in an error")
    }

    /// Extend an API-root URL with REST API path segments, preserving the form
    /// the site advertises. On plain-permalink sites WordPress advertises the
    /// query-parameter form (`…/index.php?rest_route=/`); for those we append
    /// into the `rest_route` value rather than the path. Otherwise we extend
    /// the path as before.
    pub fn by_extending_rest_api_path<I>(&self, segments: I) -> Url
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        let appended_path = segments
            .into_iter()
            .flat_map(|s| {
                s.as_ref()
                    .split('/')
                    .filter_map(|x| match x.trim() {
                        "" => None,
                        y => Some(y.to_string()),
                    })
                    .collect::<Vec<String>>()
            })
            .collect::<Vec<_>>()
            .join("/");

        if self.inner.query_pairs().any(|(k, _)| k == "rest_route") {
            let pairs: Vec<(String, String)> = self
                .inner
                .query_pairs()
                .map(|(k, v)| {
                    if k == "rest_route" {
                        let base = v.trim_end_matches('/');
                        let new_value = if appended_path.is_empty() {
                            v.into_owned()
                        } else {
                            format!("{base}/{appended_path}")
                        };
                        (k.into_owned(), new_value)
                    } else {
                        (k.into_owned(), v.into_owned())
                    }
                })
                .collect();

            let mut url = self.inner.clone();
            url.query_pairs_mut().clear();
            for (k, v) in pairs {
                url.query_pairs_mut().append_pair(&k, &v);
            }
            return url;
        }

        self.by_extending_and_splitting_by_forward_slash([appended_path])
    }
}

impl Display for ParsedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.inner)
    }
}

trait UrlExtension {
    fn extend<I>(self, segments: I) -> Result<Url, ()>
    where
        I: IntoIterator,
        I::Item: AsRef<str>;
}

impl UrlExtension for Url {
    fn extend<I>(mut self, segments: I) -> Result<Url, ()>
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        // Drop the trailing slash, so that `foo/` and `bar` turn into `foo/bar` instead of `foo//bar`.
        if let Some(mut segments) = self.path_segments()
            && segments.next_back() == Some("")
        {
            self.path_segments_mut()?.pop();
        }

        self.path_segments_mut()?.extend(segments);
        Ok(self)
    }
}

/// A single `name=value` query parameter, used to attach endpoint query
/// parameters to a resolved REST URL across the UniFFI boundary.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QueryPair {
    pub name: String,
    pub value: String,
}

#[uniffi::export]
impl ParsedUrl {
    #[uniffi::constructor]
    pub fn parse(input: &str) -> Result<Self, ParseUrlError> {
        Url::parse(input)
            .map(Self::new)
            .map_err(ParseUrlError::from)
    }

    pub fn url(&self) -> String {
        self.inner.to_string()
    }

    /// Returns a copy of this URL with `pairs` appended to its query string,
    /// preserving any query that is already present.
    ///
    /// This works uniformly on both REST API root forms produced by
    /// `ApiUrlResolver::resolve`:
    /// - **Path root** (`…/wp-json/wp/v2/themes`) gains `?context=edit&status=active`.
    /// - **Query root** (`…/index.php?rest_route=%2Fwp%2Fv2%2Fthemes`) keeps its
    ///   existing `rest_route` value and gains `&context=edit&status=active`.
    ///
    /// Pairs are appended in order and duplicate keys are kept (not
    /// deduplicated). Names and values are serialized with
    /// `application/x-www-form-urlencoded` encoding — the same encoding
    /// `by_extending_rest_api_path` already uses — so a value like
    /// `core,gutenberg` is written as `core%2Cgutenberg`. An empty `pairs`
    /// returns the URL unchanged (no trailing `?` is added).
    ///
    /// # Errors
    ///
    /// Returns [`QueryPairError::ReservedName`] if any pair's name reaches
    /// WordPress as `rest_route` — including spellings PHP rewrites to it, such
    /// as `rest.route` or `rest route`. WordPress lets a query-string
    /// `rest_route` override the route on both root forms, so the request would
    /// silently go to a different endpoint. Choose the route with
    /// `ApiUrlResolver::resolve` instead.
    pub fn by_appending_query_pairs(
        &self,
        pairs: Vec<QueryPair>,
    ) -> Result<Arc<ParsedUrl>, QueryPairError> {
        if let Some(pair) = pairs
            .iter()
            .find(|pair| php_query_var_name(&pair.name) == "rest_route")
        {
            return Err(QueryPairError::ReservedName {
                name: pair.name.clone(),
            });
        }

        // Returning early keeps the URL byte-for-byte identical. `query_pairs_mut()`
        // pushes a `?` as soon as it is called, even if nothing is appended, so we
        // must avoid touching it when there is nothing to add.
        if pairs.is_empty() {
            return Ok(Arc::new(self.clone()));
        }

        let mut url = self.inner.clone();
        {
            let mut query_pairs = url.query_pairs_mut();
            for pair in &pairs {
                query_pairs.append_pair(&pair.name, &pair.value);
            }
        }
        Ok(Arc::new(ParsedUrl::new(url)))
    }

    /// A user-facing URL string that omits unnecessary details.
    pub fn pretty_url(&self) -> String {
        if self.inner.path() == "/" {
            self.inner
                .host_str()
                .unwrap_or(self.inner.as_str())
                .to_string()
        } else {
            self.inner.to_string()
        }
    }
}

/// `url` as a string that only uses characters RFC 3986 allows.
///
/// `url` follows the WHATWG URL standard, which leaves some characters as they
/// are, such as `{`, `}`, `|`, `^`, `[` and `]` in a query, or `{` in a host.
/// Stricter parsers reject them: Foundation's `URL(string:)` returns `nil`
/// (for a host, on every OS version), and Java's `URI` throws.
///
/// This percent-encodes those characters anywhere in the URL, except the
/// brackets around an IPv6 address. It also encodes a `%` that doesn't start
/// an escape, and a `#` inside the fragment. The result names the same
/// resource; for a URL that is already valid RFC 3986 it is unchanged.
pub(crate) fn rfc3986_serialization(url: &Url) -> String {
    let serialized = url.as_str();
    let path_start = url[..Position::BeforePath].len();
    let bytes = serialized.as_bytes();

    let mut result = String::with_capacity(serialized.len());
    let mut in_fragment = false;
    for (index, &byte) in bytes.iter().enumerate() {
        let in_authority = index < path_start;
        let is_escape = byte == b'%'
            && bytes.get(index + 1).is_some_and(u8::is_ascii_hexdigit)
            && bytes.get(index + 2).is_some_and(u8::is_ascii_hexdigit);
        let is_fragment_start = !in_authority && byte == b'#' && !in_fragment;
        if is_fragment_start {
            in_fragment = true;
        }
        let is_allowed = is_rfc3986_path_query_or_fragment_char(byte)
            // `url` only leaves brackets in the authority around an IPv6
            // address; it encodes them in the user name and password.
            || (in_authority && matches!(byte, b'[' | b']'));
        if is_escape || is_fragment_start || is_allowed {
            result.push(byte as char);
        } else {
            write!(result, "%{byte:02X}").expect("writing to a String succeeds");
        }
    }
    result
}

/// Whether RFC 3986 allows `byte` as it is in a path, query or fragment:
/// `unreserved`, `sub-delims`, `:`, `@`, `/` and `?`.
fn is_rfc3986_path_query_or_fragment_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?".contains(&byte)
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    thiserror::Error,
    uniffi::Error,
    WpDeriveLocalizable,
)]
pub enum ParseUrlError {
    Generic { reason: String },
    EmptyHost,
    IdnaError,
    InvalidPort,
    InvalidIpv4Address,
    InvalidIpv6Address,
    InvalidDomainCharacter,
    RelativeUrlWithoutBase,
    RelativeUrlWithCannotBeABaseBase,
    SetHostOnCannotBeABaseUrl,
    Overflow,
}

impl WpSupportsLocalization for ParseUrlError {
    fn message_bundle(&self) -> MessageBundle<'_> {
        WpMessages::url_parsing_error()
    }
}

impl From<url::ParseError> for ParseUrlError {
    fn from(value: url::ParseError) -> Self {
        use url::ParseError;
        match value {
            ParseError::EmptyHost => Self::EmptyHost,
            ParseError::IdnaError => Self::IdnaError,
            ParseError::InvalidPort => Self::InvalidPort,
            ParseError::InvalidIpv4Address => Self::InvalidIpv4Address,
            ParseError::InvalidIpv6Address => Self::InvalidIpv6Address,
            ParseError::InvalidDomainCharacter => Self::InvalidDomainCharacter,
            ParseError::RelativeUrlWithoutBase => Self::RelativeUrlWithoutBase,
            ParseError::RelativeUrlWithCannotBeABaseBase => Self::RelativeUrlWithCannotBeABaseBase,
            ParseError::SetHostOnCannotBeABaseUrl => Self::SetHostOnCannotBeABaseUrl,
            ParseError::Overflow => Self::Overflow,
            _ => Self::Generic {
                reason: value.to_string(),
            },
        }
    }
}

/// Why [`ParsedUrl::by_appending_query_pairs`] rejected its `pairs`.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    thiserror::Error,
    uniffi::Error,
    WpDeriveLocalizable,
)]
pub enum QueryPairError {
    /// A pair's name reaches WordPress as `rest_route`, which would override
    /// the resolved route. `name` is the name as the caller passed it.
    ReservedName { name: String },
}

impl WpSupportsLocalization for QueryPairError {
    fn message_bundle(&self) -> MessageBundle<'_> {
        WpMessages::url_parsing_error()
    }
}

/// The key PHP stores a query-string variable under in `$_GET`, given the
/// decoded name from the URL.
///
/// PHP rewrites incoming names before storing them: it ends the name at the
/// first NUL byte, drops leading spaces, treats a `[` that has a later `]` as
/// the start of an array index (so only the part before it is the key), and
/// turns `.`, ` ` and an unmatched `[` into `_`. Without this, `rest.route`,
/// `rest route` or `rest_route\0x` would slip past a plain
/// `== "rest_route"` check and still override the route.
fn php_query_var_name(name: &str) -> String {
    let name = name.split('\0').next().unwrap_or_default();
    let name = name.trim_start_matches(' ');
    let key = match name.find('[') {
        Some(open) if name[open..].contains(']') => &name[..open],
        _ => name,
    };
    key.replace(['.', ' ', '['], "_")
}

impl FromStr for ParsedUrl {
    type Err = ParseUrlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse(input)
    }
}

impl TryFrom<&str> for ParsedUrl {
    type Error = ParseUrlError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        Self::parse(input)
    }
}

impl From<Url> for ParsedUrl {
    fn from(input: Url) -> Self {
        Self::new(input)
    }
}

impl From<ParsedUrl> for String {
    fn from(input: ParsedUrl) -> Self {
        input.url()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use url::Url;

    #[rstest]
    #[case("http://example.com")]
    fn parse_url_success(#[case] input: &str) {
        let parsed_url = ParsedUrl::parse(input).unwrap();
        assert_eq!(parsed_url.url(), "http://example.com/");
        assert_eq!(parsed_url, Url::parse("http://example.com").unwrap().into());
    }

    #[rstest]
    #[case("https://", ParseUrlError::EmptyHost)]
    #[case("https://example.com:foo", ParseUrlError::InvalidPort)]
    #[case("https://1.2.3.4.5", ParseUrlError::InvalidIpv4Address)]
    #[case("https://[1", ParseUrlError::InvalidIpv6Address)]
    #[case("foo://example>", ParseUrlError::InvalidDomainCharacter)]
    #[case("", ParseUrlError::RelativeUrlWithoutBase)]
    // https://www.unicode.org/reports/tr46/#Validity_Criteria
    #[case("https://xn--u-ccb.com", ParseUrlError::IdnaError)]
    fn parse_url_error(#[case] input: &str, #[case] expected_err: ParseUrlError) {
        assert_eq!(ParsedUrl::try_from(input).unwrap_err(), expected_err);
    }

    #[rstest]
    #[case("https://example.com", "example.com")]
    #[case("http://example.com", "example.com")]
    #[case("http://example.com/path", "http://example.com/path")]
    #[case("http://subdomain.example.com", "subdomain.example.com")]
    fn pretty_url(#[case] input: &str, #[case] expected_display: &str) {
        let url = ParsedUrl::parse(input).unwrap();
        assert_eq!(url.pretty_url(), expected_display);
    }

    #[rstest]
    #[case::already_valid(
        "https://user:pw@example.com:8080/a/b.png?x=1&y=a+b#frag",
        "https://user:pw@example.com:8080/a/b.png?x=1&y=a+b#frag"
    )]
    #[case::ipv6_host("http://[2001:db8::1]:8080/", "http://[2001:db8::1]:8080/")]
    #[case::query_characters(
        "https://example.com/icon.png?v={hash}|2^x[0]",
        "https://example.com/icon.png?v=%7Bhash%7D%7C2%5Ex%5B0%5D"
    )]
    #[case::path_characters("https://example.com/a|b^c[d]", "https://example.com/a%7Cb%5Ec%5Bd%5D")]
    #[case::fragment_characters("https://example.com/#a{b}#c", "https://example.com/#a%7Bb%7D%23c")]
    #[case::existing_escapes_kept(
        "https://example.com/a%20b?q=%7B",
        "https://example.com/a%20b?q=%7B"
    )]
    #[case::stray_percent("https://example.com/100%?q=%zz", "https://example.com/100%25?q=%25zz")]
    #[case::non_ascii(
        "https://example.com/café?q=é",
        "https://example.com/caf%C3%A9?q=%C3%A9"
    )]
    #[case::cannot_be_a_base("mailto:someone@example.com", "mailto:someone@example.com")]
    #[case::host_placeholder("https://{{cdn}}/favicon.png", "https://%7B%7Bcdn%7D%7D/favicon.png")]
    #[case::host_quote_and_backtick("https://a\"b`c/", "https://a%22b%60c/")]
    #[case::userinfo_stray_percent("https://us%er@example.com/", "https://us%25er@example.com/")]
    #[case::query_backtick_and_backslash(
        "https://example.com/?a`b\\c",
        "https://example.com/?a%60b%5Cc"
    )]
    #[case::opaque_path("foo:a{b}|c", "foo:a%7Bb%7D%7Cc")]
    fn rfc3986_serialization(#[case] input: &str, #[case] expected: &str) {
        let url = Url::parse(input).unwrap();
        assert_eq!(super::rfc3986_serialization(&url), expected);
        // An RFC 3986 parser we didn't write accepts it.
        assert!(
            iri_string::types::UriStr::new(expected).is_ok(),
            "{expected} isn't valid RFC 3986"
        );
        // Encoding is stable: parsing the result again doesn't change it.
        let reparsed = Url::parse(expected).unwrap();
        assert_eq!(super::rfc3986_serialization(&reparsed), expected);
    }

    #[test]
    fn extend_url() {
        let url = Url::parse("https://example.com").unwrap();
        assert_eq!(
            url.extend(["bar", "baz"]).unwrap().as_str(),
            "https://example.com/bar/baz"
        );
    }

    #[rstest]
    #[case::pretty_permalinks(
        "https://example.com/wp-json",
        vec!["/wp/v2", "users", "me"],
        "https://example.com/wp-json/wp/v2/users/me"
    )]
    #[case::pretty_permalinks_trailing_slash(
        "https://example.com/wp-json/",
        vec!["/wp/v2", "users", "me"],
        "https://example.com/wp-json/wp/v2/users/me"
    )]
    #[case::rest_route_query_form(
        "https://example.com/index.php?rest_route=/",
        vec!["/wp/v2", "users", "me"],
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fusers%2Fme"
    )]
    #[case::rest_route_query_form_no_trailing_slash(
        "https://example.com/index.php?rest_route=",
        vec!["/wp/v2", "users", "me"],
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fusers%2Fme"
    )]
    #[case::rest_route_with_other_query_params(
        "https://example.com/index.php?rest_route=/&debug=1",
        vec!["/wp/v2", "users", "me"],
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fusers%2Fme&debug=1"
    )]
    #[case::rest_route_empty_segments_preserves_value(
        "https://example.com/index.php?rest_route=/",
        Vec::<&str>::new(),
        "https://example.com/index.php?rest_route=%2F"
    )]
    fn by_extending_rest_api_path(
        #[case] api_root: &str,
        #[case] segments: Vec<&str>,
        #[case] expected: &str,
    ) {
        let parsed = ParsedUrl::parse(api_root).unwrap();
        assert_eq!(
            parsed.by_extending_rest_api_path(segments).as_str(),
            expected
        );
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

    #[rstest]
    // --- Golden cases from the issue's behavior spec ---
    #[case::path_root_two_pairs(
        "https://example.com/wp-json/wp/v2/themes",
        vec![("context", "edit"), ("status", "active")],
        "https://example.com/wp-json/wp/v2/themes?context=edit&status=active"
    )]
    #[case::query_root_two_pairs(
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes",
        vec![("context", "edit"), ("status", "active")],
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&context=edit&status=active"
    )]
    #[case::query_root_preserves_existing_debug(
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&debug=1",
        vec![("context", "edit"), ("status", "active")],
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&debug=1&context=edit&status=active"
    )]
    // --- Path-root variations ---
    #[case::path_root_single_pair(
        "https://example.com/wp-json/wp/v2/themes",
        vec![("context", "edit")],
        "https://example.com/wp-json/wp/v2/themes?context=edit"
    )]
    #[case::path_root_trailing_slash(
        "https://example.com/wp-json/wp/v2/themes/",
        vec![("context", "edit")],
        "https://example.com/wp-json/wp/v2/themes/?context=edit"
    )]
    #[case::path_root_with_existing_query(
        "https://example.com/wp-json/wp/v2/themes?foo=bar",
        vec![("context", "edit")],
        "https://example.com/wp-json/wp/v2/themes?foo=bar&context=edit"
    )]
    #[case::api_root_only(
        "https://example.com/wp-json",
        vec![("context", "edit")],
        "https://example.com/wp-json?context=edit"
    )]
    // --- Query-root variations ---
    #[case::query_root_bare_slash_value(
        "https://example.com/index.php?rest_route=%2F",
        vec![("context", "edit")],
        "https://example.com/index.php?rest_route=%2F&context=edit"
    )]
    #[case::query_root_single_pair(
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes",
        vec![("status", "active")],
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes&status=active"
    )]
    // --- Encoding: a reserved character is form-urlencoded, matching `by_extending_rest_api_path` ---
    #[case::reserved_comma_encoded(
        "https://example.com/wp-json/wp/v2/themes",
        vec![("exclude", "core,gutenberg")],
        "https://example.com/wp-json/wp/v2/themes?exclude=core%2Cgutenberg"
    )]
    // --- Pairs are appended in order and duplicate keys are kept, not deduplicated ---
    #[case::order_preserved_duplicates_kept(
        "https://example.com/wp-json",
        vec![("z", "1"), ("status", "active"), ("a", "2"), ("status", "inactive")],
        "https://example.com/wp-json?z=1&status=active&a=2&status=inactive"
    )]
    fn by_appending_query_pairs(
        #[case] input: &str,
        #[case] pairs: Vec<(&str, &str)>,
        #[case] expected: &str,
    ) {
        let parsed = ParsedUrl::parse(input).expect("valid url");
        let result = parsed
            .by_appending_query_pairs(query_pairs(&pairs))
            .expect("no reserved names");
        assert_eq!(result.url(), expected);
    }

    /// A pair that reaches WordPress as `rest_route` would override the route
    /// it serves, on both root forms, so it is rejected rather than appended.
    #[rstest]
    #[case::path_root_exact("https://example.com/wp-json/wp/v2/themes", "rest_route")]
    #[case::query_root_exact(
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes",
        "rest_route"
    )]
    #[case::path_root_dot("https://example.com/wp-json/wp/v2/themes", "rest.route")]
    #[case::query_root_space(
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes",
        "rest route"
    )]
    #[case::path_root_nul("https://example.com/wp-json/wp/v2/themes", "rest_route\0x")]
    fn by_appending_rest_route_is_rejected(#[case] input: &str, #[case] name: &str) {
        let parsed = ParsedUrl::parse(input).expect("valid url");
        let result = parsed
            .by_appending_query_pairs(query_pairs(&[("context", "edit"), (name, "/wp/v2/users")]));
        assert_eq!(
            result,
            Err(QueryPairError::ReservedName {
                name: name.to_string()
            })
        );
    }

    /// The `$_GET` key PHP stores each name under. Every expected value was
    /// taken from PHP 8.5's `parse_str` on the form-urlencoded name, which
    /// applies the same rules as `$_GET`.
    #[rstest]
    // --- Reach WordPress as `rest_route` ---
    #[case::exact("rest_route", "rest_route")]
    #[case::dot("rest.route", "rest_route")]
    #[case::space("rest route", "rest_route")]
    #[case::unmatched_bracket("rest[route", "rest_route")]
    #[case::leading_space(" rest_route", "rest_route")]
    #[case::leading_spaces_and_dot("  rest.route", "rest_route")]
    #[case::empty_array_index("rest_route[]", "rest_route")]
    #[case::array_index("rest_route[x]", "rest_route")]
    #[case::dot_with_array_index("rest.route[x]", "rest_route")]
    #[case::nul_suffix("rest_route\0x", "rest_route")]
    #[case::trailing_nul("rest_route\0", "rest_route")]
    // --- Reach WordPress as some other name ---
    #[case::nested_brackets("rest[route[x]]", "rest")]
    #[case::array_of_rest("rest[route]", "rest")]
    #[case::trailing_underscore("rest_route_", "rest_route_")]
    #[case::stray_closing_bracket("rest_route]", "rest_route]")]
    #[case::unmatched_bracket_suffix("rest_route[x", "rest_route_x")]
    #[case::nul_in_array_index("rest_route[\0]", "rest_route_")]
    #[case::two_unmatched_brackets("a[b[c", "a_b_c")]
    #[case::trailing_space("rest_route ", "rest_route_")]
    #[case::trailing_dot("rest_route.", "rest_route_")]
    #[case::double_dot("rest..route", "rest__route")]
    #[case::uppercase("REST_ROUTE", "REST_ROUTE")]
    #[case::no_separator("restroute", "restroute")]
    #[case::unrelated("context", "context")]
    fn php_query_var_name_matches_php(#[case] name: &str, #[case] expected: &str) {
        assert_eq!(php_query_var_name(name), expected);
    }

    /// Appending an empty `pairs` must return the URL byte-for-byte unchanged —
    /// notably, it must not add a trailing `?` to a query-less URL.
    #[rstest]
    #[case::path_root_no_query("https://example.com/wp-json/wp/v2/themes")]
    #[case::path_root_trailing_slash("https://example.com/wp-json/wp/v2/themes/")]
    #[case::path_root_with_query("https://example.com/wp-json/wp/v2/themes?foo=bar")]
    #[case::query_root("https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes")]
    #[case::query_root_with_extra("https://example.com/index.php?rest_route=%2F&debug=1")]
    #[case::bare_host("https://example.com")]
    #[case::with_fragment("https://example.com/wp-json?foo=bar#section")]
    fn by_appending_empty_query_pairs_is_unchanged(#[case] input: &str) {
        let parsed = ParsedUrl::parse(input).expect("valid url");
        let result = parsed
            .by_appending_query_pairs(Vec::new())
            .expect("no reserved names");
        assert_eq!(result.url(), parsed.url());
        assert_eq!(*result, parsed);
    }

    /// A URL fragment must survive the append (the `url` crate detaches and
    /// restores it around the query edit).
    #[rstest]
    #[case::fragment_no_query(
        "https://example.com/wp-json/wp/v2/themes#section",
        vec![("context", "edit")],
        "https://example.com/wp-json/wp/v2/themes?context=edit#section"
    )]
    #[case::fragment_with_query(
        "https://example.com/wp-json/wp/v2/themes?foo=bar#section",
        vec![("context", "edit")],
        "https://example.com/wp-json/wp/v2/themes?foo=bar&context=edit#section"
    )]
    fn by_appending_query_pairs_preserves_fragment(
        #[case] input: &str,
        #[case] pairs: Vec<(&str, &str)>,
        #[case] expected: &str,
    ) {
        let parsed = ParsedUrl::parse(input).expect("valid url");
        let result = parsed
            .by_appending_query_pairs(query_pairs(&pairs))
            .expect("no reserved names");
        assert_eq!(result.url(), expected);
    }
}
