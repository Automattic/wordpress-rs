use self::endpoint::WpEndpointUrl;
use crate::{
    api_error::{ParsedRequestError, RequestExecutionError, WpApiError, WpErrorCode},
    auth::{WpAuthentication, WpAuthenticationProvider},
    log_redaction::{
        WpRequestUrlLogDetail, is_credential_header, redact_header_value_for_log,
        redact_json_body_for_log, redact_request_url_for_log,
    },
    url_query::{FromUrlQueryPairs, UrlQueryPairsMap},
};
use crate::{html_links::resolve_web_address, link_header};
use base64::Engine;
use chrono::{DateTime, Utc};
use endpoint::{
    ApiEndpointUrl, ApiUrlResolver,
    application_passwords_endpoint::{
        ApplicationPasswordsRequestBuilder,
        ApplicationPasswordsRequestRetrieveCurrentWithEditContextResponse,
    },
};
use http::{HeaderMap, HeaderName, HeaderValue, header::InvalidHeaderValue};
use regex::Regex;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    fmt::Debug,
    str::{FromStr, Utf8Error},
    sync::{Arc, Mutex},
};
use url::Url;
use uuid::Uuid;
use wp_localization::{MessageBundle, WpMessages, WpSupportsLocalization};
use wp_localization_macro::WpDeriveLocalizable;

pub mod endpoint;

const CONTENT_TYPE_JSON: &str = "application/json";
const CONTENT_TYPE_MULTIPART: &str = "multipart/form-data";
const HEADER_KEY_WP_TOTAL: &str = "X-WP-Total";
const HEADER_KEY_WP_TOTAL_PAGES: &str = "X-WP-TotalPages";
const MAYBE_HTML_REGEX: &str = r"<\/?[a-z][\s\S]*>";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParsedResponse<DataType, ParamsType> {
    pub data: DataType,
    #[serde(skip)]
    pub header_map: Arc<WpNetworkHeaderMap>,
    #[serde(skip)]
    pub next_page_params: Option<ParamsType>,
    #[serde(skip)]
    pub prev_page_params: Option<ParamsType>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaginationHeaderKey {
    Next,
    Prev,
}

impl PaginationHeaderKey {
    fn as_str(&self) -> &str {
        match self {
            Self::Next => "next",
            Self::Prev => "prev",
        }
    }
}

pub struct InnerRequestBuilder {
    auth_provider: Arc<WpAuthenticationProvider>,
}

impl InnerRequestBuilder {
    pub fn new(auth_provider: Arc<WpAuthenticationProvider>) -> Self {
        Self { auth_provider }
    }

    pub fn get(&self, url: ApiEndpointUrl) -> WpNetworkRequest {
        WpNetworkRequest {
            uuid: Uuid::new_v4().into(),
            retry_count: 0,
            method: RequestMethod::GET,
            url: url.into(),
            header_map: self.header_map().into(),
            body: None,
        }
    }

    pub fn post<T>(&self, url: ApiEndpointUrl, json_body: Option<&T>) -> WpNetworkRequest
    where
        T: ?Sized + Serialize,
    {
        WpNetworkRequest {
            uuid: Uuid::new_v4().into(),
            retry_count: 0,
            method: RequestMethod::POST,
            url: url.into(),
            header_map: self.header_map_for_post_request().into(),
            body: json_body.and_then(|j| {
                serde_json::to_vec(j)
                    .ok()
                    .map(|b| Arc::new(WpNetworkRequestBody::new(b)))
            }),
        }
    }

    pub fn delete(&self, url: ApiEndpointUrl) -> WpNetworkRequest {
        WpNetworkRequest {
            uuid: Uuid::new_v4().into(),
            retry_count: 0,
            method: RequestMethod::DELETE,
            url: url.into(),
            header_map: self.header_map().into(),
            body: None,
        }
    }

    pub fn post_multipart<T>(&self, url: ApiEndpointUrl, params: &T) -> WpMultipartFormRequest
    where
        T: ?Sized + Serialize + RequiresMultipartForm,
    {
        let mut form = Vec::new();

        if let Ok(serde_json::Value::Object(object)) = serde_json::to_value(params) {
            for (key, value) in object {
                form.extend(WpMultipartFormField::from_json(key, value));
            }
        }

        for (name, file) in params.multipart_form_files() {
            form.push(WpMultipartFormField::File { name, file });
        }

        let mut header_map = self.header_map_for_post_request();
        header_map.inner.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static(CONTENT_TYPE_MULTIPART),
        );

        WpMultipartFormRequest {
            uuid: Uuid::new_v4().into(),
            method: RequestMethod::POST,
            url: url.into(),
            header_map: header_map.into(),
            form,
        }
    }

    pub fn post_form_urlencoded<T>(&self, url: ApiEndpointUrl, params: &T) -> WpNetworkRequest
    where
        T: ?Sized + Serialize,
    {
        let mut header_map = self.header_map_for_post_request();
        header_map.inner.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );

        WpNetworkRequest {
            uuid: Uuid::new_v4().into(),
            retry_count: 0,
            method: RequestMethod::POST,
            url: url.into(),
            header_map: header_map.into(),
            body: serde_urlencoded::to_string(params)
                .ok()
                .map(|s| Arc::new(WpNetworkRequestBody::new(s.into_bytes()))),
        }
    }

    fn header_map(&self) -> WpNetworkHeaderMap {
        let mut header_map = HeaderMap::new();
        header_map.insert(
            http::header::ACCEPT,
            HeaderValue::from_static(CONTENT_TYPE_JSON),
        );
        self.auth_provider.insert_header(&mut header_map);
        header_map.into()
    }

    fn header_map_for_post_request(&self) -> WpNetworkHeaderMap {
        let mut header_map = self.header_map();
        header_map.inner.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static(CONTENT_TYPE_JSON),
        );
        header_map
    }
}

#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait RequestExecutor: Send + Sync {
    async fn execute(
        &self,
        request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError>;

    async fn upload(
        &self,
        request: Arc<WpMultipartFormRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError>;

    async fn sleep(&self, millis: u64);

    fn cancel(&self, context: Arc<RequestContext>);
}

#[derive(uniffi::Object)]
pub struct WpNetworkRequestBody {
    inner: Vec<u8>,
}

impl WpNetworkRequestBody {
    pub fn new(body: Vec<u8>) -> Self {
        Self { inner: body }
    }
}

#[uniffi::export]
impl WpNetworkRequestBody {
    pub fn contents(&self) -> Vec<u8> {
        self.inner.clone()
    }
}

// Has custom `Debug` trait implementation
#[derive(uniffi::Object)]
pub struct WpNetworkRequest {
    pub(crate) uuid: String,
    pub(crate) retry_count: u32,
    pub(crate) method: RequestMethod,
    pub(crate) url: WpEndpointUrl,
    pub(crate) header_map: Arc<WpNetworkHeaderMap>,
    pub(crate) body: Option<Arc<WpNetworkRequestBody>>,
}

#[uniffi::export]
impl WpNetworkRequest {
    /// Clones the request and increments the retry count
    pub fn clone_with_incremented_retry_count(&self) -> Self {
        Self {
            uuid: self.uuid.clone(),
            retry_count: self.retry_count + 1,
            method: self.method.clone(),
            url: self.url.clone(),
            header_map: Arc::clone(&self.header_map),
            body: self.body.clone(),
        }
    }

    /// How many times this request has this request been attempted?
    pub fn retry_count(&self) -> u32 {
        self.retry_count
    }

    pub fn body(&self) -> Option<Arc<WpNetworkRequestBody>> {
        self.body.clone()
    }

    pub fn body_as_string(&self) -> Option<String> {
        self.body
            .as_ref()
            .map(|b| request_or_response_body_as_string(&b.inner))
    }

    pub fn has_http_authentication(&self) -> bool {
        self.header_map.has_http_authentication()
    }

    pub fn adding_http_authentication(&self, username: &str, password: &str) -> Self {
        let encoded_credentials =
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));

        let mut new_header_map = self.header_map.inner.clone();

        let mut value: HeaderValue = format!("Basic {encoded_credentials}")
            .parse()
            .expect("base64 can only produce ASCII, so this string is guaranteed to be parseable");
        value.set_sensitive(true);
        new_header_map.insert(http::header::AUTHORIZATION, value);

        WpNetworkRequest {
            uuid: self.uuid.clone(),
            retry_count: self.retry_count + 1,
            method: self.method.clone(),
            url: self.url.clone(),
            header_map: Arc::new(new_header_map.into()),
            body: self.body.clone(),
        }
    }
}

impl WpNetworkRequest {
    pub fn get(url: WpEndpointUrl) -> Self {
        Self {
            uuid: Uuid::new_v4().into(),
            retry_count: 0,
            method: RequestMethod::GET,
            url,
            header_map: Arc::new(WpNetworkHeaderMap::default()),
            body: None,
        }
    }
}

/// Prints the URL through [`redact_request_url_for_log`], since its query can carry a
/// credential such as a `token` value, and the body as its size only, since a form body
/// can carry a password or an OAuth client secret.
impl Debug for WpNetworkRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let body = match &self.body {
            Some(body) => format!("<{} bytes, not printed>", body.inner.len()),
            None => "None".to_string(),
        };
        let mut s = format!(
            indoc::indoc! {"
                WpNetworkRequest {{
                    method: '{:?}',
                    url: '{}',
                    header_map: '{:?}',
                    body: '{}'
                }}
                "},
            self.method,
            redact_request_url_for_log(&self.url.0, WpRequestUrlLogDetail::Full),
            self.header_map,
            body
        );
        s.pop(); // Remove the new line at the end
        write!(f, "{s}")
    }
}

/// Unique identifier for this request – used for external record-keeping
#[uniffi::export(with_foreign)]
pub trait NetworkRequestAccessor: Send + Sync {
    fn request_id(&self) -> String;
    fn method(&self) -> RequestMethod;
    fn url(&self) -> WpEndpointUrl;
    fn header_map(&self) -> Arc<WpNetworkHeaderMap>;
}

#[uniffi::export]
impl NetworkRequestAccessor for WpNetworkRequest {
    fn request_id(&self) -> String {
        self.uuid.clone()
    }

    fn method(&self) -> RequestMethod {
        self.method.clone()
    }

    fn url(&self) -> WpEndpointUrl {
        self.url.clone()
    }

    fn header_map(&self) -> Arc<WpNetworkHeaderMap> {
        self.header_map.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WpMultipartFormField {
    Text {
        name: String,
        value: String,
    },
    File {
        name: String,
        file: MultipartFormFile,
    },
}

impl WpMultipartFormField {
    pub fn from_json(key: String, value: serde_json::Value) -> Vec<Self> {
        match value {
            serde_json::Value::String(s) => vec![Self::Text {
                name: key,
                value: s,
            }],
            serde_json::Value::Array(arr) => arr
                .into_iter()
                .enumerate()
                .flat_map(|(idx, v)| Self::from_json(format!("{key}[{idx}]"), v))
                .collect(),
            serde_json::Value::Object(obj) => obj
                .into_iter()
                .flat_map(|(nested_key, nested_value)| {
                    Self::from_json(format!("{key}[{nested_key}]"), nested_value)
                })
                .collect(),
            _ => vec![Self::Text {
                name: key,
                value: value.to_string(),
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum WpMultipartFormFieldValue {
    String(String),
    Array(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MultipartFormFile {
    pub file_path: String,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
}

pub trait RequiresMultipartForm {
    fn multipart_form_files(&self) -> HashMap<String, MultipartFormFile>;
}

#[derive(uniffi::Object)]
pub struct WpMultipartFormRequest {
    pub(crate) uuid: String,
    pub(crate) method: RequestMethod,
    pub(crate) url: WpEndpointUrl,
    pub(crate) header_map: Arc<WpNetworkHeaderMap>,
    pub(crate) form: Vec<WpMultipartFormField>,
}

#[uniffi::export]
impl WpMultipartFormRequest {
    pub fn form(&self) -> Vec<WpMultipartFormField> {
        self.form.clone()
    }
}

/// Prints the URL through [`redact_request_url_for_log`], since its query can carry a
/// credential such as a `token` value.
impl std::fmt::Debug for WpMultipartFormRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = format!(
            indoc::indoc! {"
                WpMultipartFormRequest {{
                    method: '{:?}',
                    url: '{}',
                    header_map: '{:?}',
                    form: '{:?}'
                }}
                "},
            self.method,
            redact_request_url_for_log(&self.url.0, WpRequestUrlLogDetail::Full),
            self.header_map,
            self.form
        );
        s.pop(); // Remove the new line at the end
        write!(f, "{s}")
    }
}

#[uniffi::export]
impl NetworkRequestAccessor for WpMultipartFormRequest {
    fn request_id(&self) -> String {
        self.uuid.clone()
    }

    fn method(&self) -> RequestMethod {
        self.method.clone()
    }

    fn url(&self) -> WpEndpointUrl {
        self.url.clone()
    }

    fn header_map(&self) -> Arc<WpNetworkHeaderMap> {
        self.header_map.clone()
    }
}

// Has custom `Debug` trait implementation
#[derive(uniffi::Record)]
pub struct WpNetworkResponse {
    pub body: Vec<u8>,
    pub status_code: u32,
    pub response_header_map: Arc<WpNetworkHeaderMap>,
    pub request_url: WpEndpointUrl,
    pub request_method: RequestMethod,
    pub request_header_map: Arc<WpNetworkHeaderMap>,
    /// The URL the response came from: where any redirects ended. `None` when the executor
    /// doesn't report it.
    #[uniffi(default = None)]
    pub response_url: Option<WpEndpointUrl>,
}

// Has custom `Debug` trait implementation, which leaves out credentials
#[derive(Default, Clone, uniffi::Object)]
pub struct WpNetworkHeaderMap {
    inner: HeaderMap,
}

/// Prints every header, with the value of one that carries a credential reduced by
/// [`redact_header_value_for_log`]. A request or response that is
/// `Debug`-formatted prints its headers this way.
impl Debug for WpNetworkHeaderMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map()
            .entries(
                self.inner
                    .iter()
                    .map(|(name, value)| (name.as_str(), DebugHeaderValue { name, value })),
            )
            .finish()
    }
}

struct DebugHeaderValue<'a> {
    name: &'a HeaderName,
    value: &'a HeaderValue,
}

impl Debug for DebugHeaderValue<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.name.as_str();
        if !is_credential_header(name) {
            return Debug::fmt(self.value, f);
        }
        // A value that isn't text has no scheme to keep, so it's redacted whole.
        let value = self.value.to_str().unwrap_or_default();
        Debug::fmt(&redact_header_value_for_log(name, value), f)
    }
}

/// Makes a header value from text that may not be ASCII, such as a token an app passes in or a
/// header a site sends. The value holds the text as UTF-8.
///
/// Use it in place of `HeaderValue::from_str`, which accepts only ASCII from `http` 1.6.0 on. A
/// control character other than a tab is an error, as it is there.
pub(crate) fn header_value_from_text(text: &str) -> Result<HeaderValue, InvalidHeaderValue> {
    HeaderValue::from_bytes(text.as_bytes())
}

impl WpNetworkHeaderMap {
    pub fn new(header_map: HeaderMap) -> Self {
        Self { inner: header_map }
    }

    pub fn wp_total_pages(&self) -> Option<u32> {
        self.header_value_as_u32(HEADER_KEY_WP_TOTAL_PAGES)
    }

    pub fn header_value_as_u32(&self, header_name: &str) -> Option<u32> {
        self.inner
            .get(header_name)
            .and_then(|h_v| h_v.to_str().ok())
            .and_then(|h| h.parse().ok())
    }

    // Splits the `header_value` by `,` then parses name & values into `HeaderName` & `HeaderValue`
    fn build_header_name_value(
        header_name: &str,
        header_value: &str,
    ) -> Vec<Result<(HeaderName, HeaderValue), WpNetworkHeaderMapError>> {
        header_value
            .split(',')
            .filter_map(|x| match x.trim() {
                "" => None,
                y => Some(y),
            })
            .map(|header_value| {
                if let Ok(header_name) = HeaderName::from_bytes(header_name.as_bytes()) {
                    if let Ok(header_value) = header_value_from_text(header_value) {
                        // Using [http::HeaderMap::append] is important here because `insert` will
                        // remove any existing values
                        Ok((header_name, header_value))
                    } else {
                        Err(WpNetworkHeaderMapError::InvalidHeaderValue {
                            header_value: header_value.to_string(),
                        })
                    }
                } else {
                    Err(WpNetworkHeaderMapError::InvalidHeaderName {
                        header_name: header_name.to_string(),
                    })
                }
            })
            .collect()
    }

    pub fn to_header_map(&self) -> HeaderMap {
        self.inner.clone()
    }

    /// The first value of `header_name`, if it's present and valid UTF-8.
    pub(crate) fn get_str(&self, header_name: &str) -> Option<&str> {
        self.inner.get(header_name).and_then(|v| v.to_str().ok())
    }

    /// Does this request specify HTTP login details of some kind?
    pub fn has_http_authentication(&self) -> bool {
        self.inner.get(http::header::AUTHORIZATION).is_some()
    }
}

#[uniffi::export]
impl WpNetworkHeaderMap {
    #[uniffi::constructor]
    fn from_multi_map(
        hash_map: HashMap<String, Vec<String>>,
    ) -> Result<Self, WpNetworkHeaderMapError> {
        let inner = hash_map
            .iter()
            .flat_map(|(header_name, values)| {
                values.iter().flat_map(|header_value| {
                    Self::build_header_name_value(header_name, header_value)
                })
            })
            .collect::<Result<HeaderMap, WpNetworkHeaderMapError>>()?;
        Ok(Self { inner })
    }

    #[uniffi::constructor]
    fn from_map(hash_map: HashMap<String, String>) -> Result<Self, WpNetworkHeaderMapError> {
        let inner = hash_map
            .iter()
            .flat_map(|(header_name, header_value)| {
                Self::build_header_name_value(header_name, header_value)
            })
            .collect::<Result<HeaderMap, WpNetworkHeaderMapError>>()?;
        Ok(Self { inner })
    }

    fn to_map(&self) -> HashMap<String, Vec<String>> {
        let mut header_hashmap = HashMap::new();
        self.inner.iter().for_each(|(k, v)| {
            let v = String::from_utf8_lossy(v.as_bytes()).into_owned();
            header_hashmap
                .entry(k.as_str().to_owned())
                .or_insert_with(Vec::new)
                .push(v)
        });
        header_hashmap
    }

    pub fn wp_total(&self) -> Option<u32> {
        self.header_value_as_u32(HEADER_KEY_WP_TOTAL)
    }
}

impl From<HeaderMap> for WpNetworkHeaderMap {
    fn from(header_map: HeaderMap) -> Self {
        Self::new(header_map)
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error, WpDeriveLocalizable)]
pub enum WpNetworkHeaderMapError {
    InvalidHeaderName { header_name: String },
    InvalidHeaderValue { header_value: String },
}

impl WpSupportsLocalization for WpNetworkHeaderMapError {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            WpNetworkHeaderMapError::InvalidHeaderName { header_name } => {
                WpMessages::invalid_header_name_error(header_name)
            }
            WpNetworkHeaderMapError::InvalidHeaderValue { header_value } => {
                WpMessages::invalid_header_value_error(header_value)
            }
        }
    }
}

impl WpNetworkResponse {
    /// Returns the URL the response came from: `response_url`, or `request_url` when the
    /// executor didn't report where any redirects ended.
    pub fn final_url(&self) -> &WpEndpointUrl {
        self.response_url.as_ref().unwrap_or(&self.request_url)
    }

    /// Returns the targets of the `Link` header entries with the relation type `name`, in
    /// order.
    ///
    /// A relative target, such as `</wp-json/>; rel="https://api.w.org/"`, is resolved against
    /// [`Self::final_url`], as RFC 8288 says.
    ///
    /// Left out: targets that aren't `http` or `https` once resolved, entries that aren't well
    /// formed (without affecting the others), and entries with an `anchor`, which describe
    /// another resource.
    pub fn get_link_header(&self, name: &str) -> Vec<Url> {
        self.link_header_targets(name, Url::parse(&self.final_url().0).ok().as_ref())
    }

    /// Returns what [`Self::get_link_header`] does, with relative targets resolved against
    /// `base_url` instead.
    pub(crate) fn get_link_header_relative_to(&self, name: &str, base_url: &Url) -> Vec<Url> {
        self.link_header_targets(name, Some(base_url))
    }

    fn link_header_targets(&self, name: &str, base_url: Option<&Url>) -> Vec<Url> {
        // Header names are case-insensitive, so this finds `Link`, `link` and `LINK`.
        //
        // `WpNetworkHeaderMap` splits header values at every comma, including the commas inside
        // a target like `<…?ids=1,2>`, trims the pieces, and drops empty ones. Several values of
        // one header mean the same as one value joined with commas (RFC 9110), so join them
        // back before parsing. That restores any URL without an empty piece: `?ids=1,,2` comes
        // back as `?ids=1,2`. A piece that isn't valid UTF-8 is kept, lossily, so its
        // neighbours aren't joined into a link the server never sent.
        let header = self
            .response_header_map
            .inner
            .get_all(http::header::LINK)
            .into_iter()
            .map(|value| String::from_utf8_lossy(value.as_bytes()))
            .collect::<Vec<_>>()
            .join(",");
        link_header::parse(&header)
            .into_iter()
            .filter(|link| link.has_rel(name))
            // An empty anchor names the response itself.
            .filter(|link| link.anchor.as_deref().is_none_or(str::is_empty))
            .filter_map(|link| match base_url {
                Some(base_url) => resolve_web_address(&link.target, base_url),
                None => Url::parse(&link.target)
                    .ok()
                    .filter(|url| matches!(url.scheme(), "http" | "https")),
            })
            .collect()
    }

    pub fn get_pagination_header<P: FromUrlQueryPairs>(
        &self,
        header_key: PaginationHeaderKey,
    ) -> Option<P> {
        self.get_link_header(header_key.as_str())
            .first()
            .and_then(|u| {
                P::from_url_query_pairs(UrlQueryPairsMap::new(
                    u.query_pairs().into_iter().collect(),
                ))
            })
    }

    /// Returns the `rel="next"`/`rel="prev"` page from the `Link` header, falling back to
    /// [`Self::pagination_params_from_total_pages`] when that rel is missing, even if other `Link`
    /// headers are present.
    fn pagination_params<P: FromUrlQueryPairs>(
        &self,
        header_key: PaginationHeaderKey,
    ) -> Option<P> {
        self.get_pagination_header(header_key)
            .or_else(|| self.pagination_params_from_total_pages(header_key))
    }

    /// Builds pagination params from the request's own query when the response's `Link` header has
    /// no rel="next"/"prev". The WP.com REST proxy replaces the site's `Link` header with its own
    /// API-discovery link for Atomic and Jetpack sites but keeps `X-WP-TotalPages`.
    fn pagination_params_from_total_pages<P: FromUrlQueryPairs>(
        &self,
        header_key: PaginationHeaderKey,
    ) -> Option<P> {
        let total_pages = self.response_header_map.wp_total_pages()?;
        let url = Url::parse(&self.request_url.0).ok()?;
        let mut query_pairs: HashMap<_, _> = url.query_pairs().collect();
        // A non-zero `offset` overrides `page` in WP_Query, so page arithmetic would be wrong.
        if query_pairs
            .get("offset")
            .is_some_and(|o| o.parse::<u32>().is_ok_and(|o| o > 0))
        {
            return None;
        }
        let current_page: u32 = query_pairs
            .get("page")
            .and_then(|p| p.parse().ok())
            .unwrap_or(1);
        let target_page = match header_key {
            PaginationHeaderKey::Next => current_page.checked_add(1).filter(|&p| p <= total_pages),
            // Like core's `Link` header, clamp `prev` to the last page.
            PaginationHeaderKey::Prev => {
                Some(current_page.saturating_sub(1).min(total_pages)).filter(|&p| p > 0)
            }
        }?;
        query_pairs.insert("page".into(), target_page.to_string().into());
        P::from_url_query_pairs(UrlQueryPairsMap::new(query_pairs))
    }

    pub fn body_as_string(&self) -> String {
        request_or_response_body_as_string(&self.body)
    }

    pub fn parse<ResponseType, DataType, ParamsType, E>(self) -> Result<ResponseType, E>
    where
        ResponseType: DeserializeOwned,
        ResponseType: From<ParsedResponse<DataType, ParamsType>>,
        ParsedResponse<DataType, ParamsType>: From<ResponseType>,
        ParamsType: FromUrlQueryPairs,
        E: ParsedRequestError,
    {
        if let Some(err) = E::try_parse(&self) {
            return Err(err);
        }

        let parse_error_url = self.request_url.0.clone();
        let parse_error_method = self.request_method.clone();
        serde_json::from_slice(&self.body)
            .map_err(|err| {
                E::as_parse_error(
                    err.to_string(),
                    self.body_as_string(),
                    parse_error_url,
                    parse_error_method,
                )
            })
            .map(|x| {
                let mut parsed_response = ParsedResponse::<DataType, ParamsType>::from(x);
                if ParamsType::supports_pagination() {
                    parsed_response.next_page_params =
                        self.pagination_params(PaginationHeaderKey::Next);
                    parsed_response.prev_page_params =
                        self.pagination_params(PaginationHeaderKey::Prev);
                }
                parsed_response.header_map = self.response_header_map;
                ResponseType::from(parsed_response)
            })
    }

    pub fn parse_with<F, T>(&self, parser: F) -> Result<T, WpApiError>
    where
        F: Fn(&WpNetworkResponse) -> Result<T, WpApiError>,
    {
        parser(self)
    }

    pub fn is_rate_limit_exceeded(&self) -> bool {
        self.status_code == 429
    }

    pub fn get_retry_after(&self) -> Option<u64> {
        self.response_header_map
            .inner
            .get(http::header::RETRY_AFTER)
            .and_then(|h_v| h_v.to_str().ok())
            .and_then(|s| HttpRetryDuration::from_str(s).ok())
            .map(|d| d.seconds)
    }

    pub fn get_http_auth_method(
        &self,
    ) -> Result<Option<HttpAuthMethod>, HttpAuthMethodParsingError> {
        let header_value = self
            .response_header_map
            .inner
            .get(http::header::WWW_AUTHENTICATE)
            .and_then(|h_v| h_v.to_str().ok());

        if let Some(header_value) = header_value {
            let result = HttpAuthMethod::from_str(header_value);

            return match result {
                Ok(method) => Ok(Some(method)),
                Err(e) => Err(e),
            };
        }

        Ok(None)
    }

    pub fn body_type(&self) -> Result<ResponseBodyType, Utf8Error> {
        std::str::from_utf8(&self.body).map(ResponseBodyType::new)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum ResponseBodyType {
    ValidJson,
    MaybeHtml,
    Other,
}

impl ResponseBodyType {
    pub fn new(body_as_string: impl AsRef<str>) -> Self {
        if is_valid_json(&body_as_string) {
            Self::ValidJson
        } else if is_maybe_html(&body_as_string) {
            Self::MaybeHtml
        } else {
            Self::Other
        }
    }
}

struct HttpRetryDuration {
    seconds: u64,
}

/// Parser based on https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Retry-After
///
impl FromStr for HttpRetryDuration {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Handle the simple case where the header is a number of seconds
        if let Ok(seconds) = s.parse::<u64>() {
            return Ok(HttpRetryDuration { seconds });
        }

        // Handle the case where the header is a date string
        let parsed = DateTime::parse_from_rfc2822(s).map_err(|_| ())?;

        let now = Utc::now();
        let duration = parsed.signed_duration_since(now);
        let seconds = duration.num_seconds();

        Ok(HttpRetryDuration {
            seconds: seconds as u64,
        })
    }
}

#[derive(PartialEq, Eq, Debug, Clone, uniffi::Record)]
pub struct BasicAuthenticationDetails {
    pub realm: Option<String>,
    pub requires_utf8: bool,
}

#[derive(PartialEq, Eq, Debug, Clone, uniffi::Record)]
pub struct DigestAuthenticationDetails {
    pub realm: Option<String>,
    pub nonce: String,
    pub qop: String,
    pub algorithm: Option<String>,
    pub opaque: String,
    pub requires_utf8: bool,
}

#[derive(PartialEq, Eq, Debug, Clone, uniffi::Enum)]
pub enum HttpAuthMethod {
    Basic(BasicAuthenticationDetails),
    Digest(DigestAuthenticationDetails),
    Other(String, HashMap<String, String>),
}

#[derive(PartialEq, Eq, Debug, Clone, thiserror::Error, uniffi::Error, WpDeriveLocalizable)]
pub enum HttpAuthMethodParsingError {
    MissingNonce,
    MissingQop,
    MissingAlgorithm,
    MissingOpaque,
    Unknown, // Some case we're not handling yet
}

impl WpSupportsLocalization for HttpAuthMethodParsingError {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            HttpAuthMethodParsingError::MissingNonce => {
                WpMessages::http_auth_method_missing_nonce()
            }
            HttpAuthMethodParsingError::MissingQop => WpMessages::http_auth_method_missing_qop(),
            HttpAuthMethodParsingError::MissingAlgorithm => {
                WpMessages::http_auth_method_missing_algorithm()
            }
            HttpAuthMethodParsingError::MissingOpaque => {
                WpMessages::http_auth_method_missing_opaque()
            }
            HttpAuthMethodParsingError::Unknown => WpMessages::http_auth_method_unknown(),
        }
    }
}

/// Parser based on <https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/WWW-Authenticate>
impl FromStr for HttpAuthMethod {
    type Err = HttpAuthMethodParsingError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts = s.splitn(2, ' ').collect::<Vec<&str>>();

        let method = parts[0];

        let mut details = HashMap::new();
        parts[1].split(',').for_each(|part| {
            let parts = part.splitn(2, "=").collect::<Vec<&str>>();
            details.insert(
                parts[0].trim(),
                parts[1].trim_matches('\"').trim_matches('"'),
            );
        });

        if method == "Basic" {
            return Ok(HttpAuthMethod::Basic(BasicAuthenticationDetails {
                realm: details.get("realm").map(|s| s.to_string()),
                requires_utf8: details
                    .get("charset")
                    .map(|s| s.to_string())
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .contains("utf-8"),
            }));
        }

        if method == "Digest" {
            return Ok(HttpAuthMethod::Digest(DigestAuthenticationDetails {
                realm: details.get("realm").map(|s| s.to_string()),
                nonce: details
                    .get("nonce")
                    .map(|s| s.to_string())
                    .ok_or(HttpAuthMethodParsingError::MissingNonce)?,
                qop: details
                    .get("qop")
                    .map(|s| s.to_string())
                    .ok_or(HttpAuthMethodParsingError::MissingQop)?,
                algorithm: details.get("algorithm").map(|s| s.to_string()),
                opaque: details
                    .get("opaque")
                    .map(|s| s.to_string())
                    .ok_or(HttpAuthMethodParsingError::MissingOpaque)?,
                requires_utf8: details
                    .get("charset")
                    .map(|s| s.to_string())
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .contains("utf-8"),
            }));
        }

        Ok(HttpAuthMethod::Other(
            method.to_string(),
            details
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        ))
    }
}

/// Prints the body through [`redact_json_body_for_log`], so a JSON body's secrets, such
/// as an `access_token`, are left out. A body that may hold JSON it can't redact, such
/// as JSON after a PHP notice, is printed as its size only.
impl Debug for WpNetworkResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = format!(
            indoc::indoc! {"
                WpNetworkResponse {{
                    status_code: '{}',
                    header_map: '{:?}',
                    body: '{}'
                }}
                "},
            self.status_code,
            self.response_header_map,
            redact_json_body_for_log(&self.body_as_string())
        );
        s.pop(); // Remove the new line at the end
        write!(f, "{s}")
    }
}

#[derive(Debug, PartialEq, Eq, Clone, uniffi::Enum)]
pub enum RequestMethod {
    GET,
    POST,
    PUT,
    DELETE,
    HEAD,
}

pub fn request_or_response_body_as_string(body: &[u8]) -> String {
    String::from_utf8_lossy(body).to_string()
}

#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct WpRedirect {
    pub source: String,
    pub destination: String,
}

impl WpRedirect {
    pub fn new(source: String, destination: String) -> Self {
        WpRedirect {
            source,
            destination,
        }
    }
}

pub fn is_maybe_html(value: impl AsRef<str>) -> bool {
    Regex::new(MAYBE_HTML_REGEX)
        .expect("This is a valid regex")
        .is_match(value.as_ref())
}

pub fn is_valid_json(value: impl AsRef<str>) -> bool {
    serde_json::from_str::<serde_json::Value>(value.as_ref()).is_ok()
}

#[uniffi::export]
pub async fn fetch_authentication_state(
    request_executor: Arc<dyn RequestExecutor>,
    api_url_resolver: Arc<dyn ApiUrlResolver>,
    authentication_provider: Arc<WpAuthenticationProvider>,
) -> Result<Option<AuthenticationState>, WpApiError> {
    // The introspection request below validates the application password used on
    // the current request, so it is only meaningful when the request actually
    // authenticates with one (HTTP Basic). For any other scheme (e.g. a bearer
    // token on WordPress.com) there is no application password to introspect, so
    // there is no authentication state to report (`Ok(None)`). This also avoids
    // resolving the `/wp/v2` namespace on resolvers that don't serve it (e.g.
    // `WpComApiClientInternalUrlResolver`), which would panic.
    if !matches!(
        authentication_provider.current_auth(),
        WpAuthentication::AuthorizationHeader { .. }
    ) {
        return Ok(None);
    }

    let request =
        ApplicationPasswordsRequestBuilder::new(api_url_resolver, authentication_provider, None)
            .retrieve_current_with_edit_context()
            .into();
    let response = request_executor.execute(request).await?;
    let parsed_res: Result<
        ApplicationPasswordsRequestRetrieveCurrentWithEditContextResponse,
        WpApiError,
    > = response.parse();
    match parsed_res {
        Ok(_) => Ok(Some(AuthenticationState::Authenticated)),
        Err(wp_api_error) => {
            if let WpApiError::WpError {
                error_code: WpErrorCode::Unauthorized,
                ..
            } = wp_api_error
            {
                Ok(Some(AuthenticationState::Unauthorized))
            } else {
                Err(wp_api_error)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum AuthenticationState {
    Authenticated,
    Unauthorized,
}

impl AuthenticationState {
    pub fn is_unauthorized(&self) -> bool {
        self == &Self::Unauthorized
    }
}

#[derive(Debug, Default, uniffi::Object)]
pub struct RequestContext {
    request_ids: Mutex<Vec<String>>,
}

#[uniffi::export]
impl RequestContext {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self {
            request_ids: Mutex::new(Vec::new()),
        }
    }

    pub fn add_request_id(&self, request_id: String) {
        if let Ok(mut ids) = self.request_ids.lock() {
            ids.push(request_id);
        }
    }

    pub fn request_ids(&self) -> Vec<String> {
        if let Ok(ids) = self.request_ids.lock() {
            return (*ids).clone();
        }

        vec![]
    }
}

pub mod user_agent {
    #[uniffi::export]
    pub fn default_user_agent(client_specific_postfix: &str) -> String {
        default_user_agent_with_version(client_specific_postfix, version())
    }

    fn default_user_agent_with_version(client_specific_postfix: &str, version: &str) -> String {
        format!(
            "wordpress-rs/{version} (https://github.com/automattic/wordpress-rs);{client_specific_postfix}"
        )
    }

    fn version() -> &'static str {
        crate::WORDPRESS_RS_VERSION
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn test_default_user_agent() {
            assert_eq!(
                default_user_agent_with_version("reqwest", "1.0"),
                "wordpress-rs/1.0 (https://github.com/automattic/wordpress-rs);reqwest"
            );
        }
    }

    #[cfg(feature = "reqwest-request-executor")]
    pub mod reqwest {
        use super::*;
        use http::HeaderValue;

        const REQWEST_REQUEST_EXECUTOR_USER_AGENT_POST_FIX: &str = "reqwest";

        pub fn user_agent_for_reqwest_request_executor() -> HeaderValue {
            user_agent_for_reqwest_request_executor_with_version(version())
        }

        fn user_agent_for_reqwest_request_executor_with_version(version: &str) -> HeaderValue {
            HeaderValue::from_str(
                default_user_agent_with_version(
                    REQWEST_REQUEST_EXECUTOR_USER_AGENT_POST_FIX,
                    version,
                )
                .as_str(),
            )
            .expect("Reqwest user agent is a valid header value as proven by its unit test")
        }

        #[cfg(test)]
        mod tests {
            use super::*;

            #[test]
            fn test_reqwest_user_agent() {
                assert_eq!(
                    user_agent_for_reqwest_request_executor_with_version("1.0")
                        .to_str()
                        .expect("Reqwest user agent header value can be converted to str"),
                    "wordpress-rs/1.0 (https://github.com/automattic/wordpress-rs);reqwest"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use endpoint::ApiEndpointUrl;
    use rstest::*;
    use std::ops::Add;
    use std::time::Duration;

    impl WpNetworkHeaderMap {
        pub fn insert(&mut self, header_name: HeaderName, header_value: String) {
            let value = header_value.parse().expect("Header Value must be ascii");
            self.inner.insert(header_name, value);
        }
    }

    const NOT_A_REAL_TOKEN: &str = "not-a-real-token";

    fn header_map_with_credentials() -> WpNetworkHeaderMap {
        WpNetworkHeaderMap::from_multi_map(
            [
                (
                    "Authorization".to_string(),
                    vec![format!("Bearer {NOT_A_REAL_TOKEN}")],
                ),
                (
                    "PROXY-AUTHORIZATION".to_string(),
                    vec![format!("Basic {NOT_A_REAL_TOKEN}")],
                ),
                (
                    "Cookie".to_string(),
                    vec![format!("wordpress_logged_in={NOT_A_REAL_TOKEN}")],
                ),
                (
                    "set-cookie".to_string(),
                    vec![format!("session={NOT_A_REAL_TOKEN}")],
                ),
                ("X-WP-Nonce".to_string(), vec![NOT_A_REAL_TOKEN.to_string()]),
                ("Accept".to_string(), vec!["application/json".to_string()]),
            ]
            .into(),
        )
        .expect("valid headers")
    }

    #[test]
    fn debug_of_a_header_map_leaves_out_credentials() {
        let printed = format!("{:?}", header_map_with_credentials());

        assert!(!printed.contains(NOT_A_REAL_TOKEN), "{printed}");
        assert!(
            printed.contains(r#""authorization": "Bearer REDACTED""#),
            "{printed}"
        );
        assert!(
            printed.contains(r#""proxy-authorization": "Basic REDACTED""#),
            "{printed}"
        );
        assert!(printed.contains(r#""cookie": "REDACTED""#), "{printed}");
        assert!(printed.contains(r#""set-cookie": "REDACTED""#), "{printed}");
        assert!(printed.contains(r#""x-wp-nonce": "REDACTED""#), "{printed}");
        assert!(
            printed.contains(r#""accept": "application/json""#),
            "{printed}"
        );
    }

    #[test]
    fn debug_of_a_request_and_its_response_leaves_out_credentials() {
        // The form body the cookie-and-nonce login sends.
        let form_body = format!("log=admin&pwd={NOT_A_REAL_TOKEN}");
        let request = WpNetworkRequest {
            uuid: "uuid".to_string(),
            retry_count: 0,
            method: RequestMethod::POST,
            url: WpEndpointUrl("https://example.com/wp-login.php".to_string()),
            header_map: Arc::new(header_map_with_credentials()),
            body: Some(Arc::new(WpNetworkRequestBody::new(
                form_body.clone().into_bytes(),
            ))),
        };
        let retried = request.adding_http_authentication("admin", NOT_A_REAL_TOKEN);
        // `GET /oauth2/token-info` sends the WordPress.com access token as `token`.
        let url_with_token = WpEndpointUrl(format!(
            "https://public-api.wordpress.com/oauth2/token-info?client_id=11&token={NOT_A_REAL_TOKEN}"
        ));
        let request_with_token = WpNetworkRequest::get(url_with_token.clone());
        let multipart_request_with_token = WpMultipartFormRequest {
            uuid: "uuid".to_string(),
            method: RequestMethod::POST,
            url: url_with_token,
            header_map: Arc::new(header_map_with_credentials()),
            form: vec![],
        };
        // The body `POST /oauth2/token` answers with.
        let response = WpNetworkResponse {
            body: format!(r#"{{"access_token":"{NOT_A_REAL_TOKEN}","token_type":"bearer"}}"#)
                .into_bytes(),
            status_code: 200,
            response_header_map: Arc::new(header_map_with_credentials()),
            request_url: request.url.clone(),
            request_method: RequestMethod::GET,
            request_header_map: Arc::new(header_map_with_credentials()),
            response_url: None,
        };
        let parsed: ParsedResponse<(), ()> = ParsedResponse {
            data: (),
            header_map: Arc::new(header_map_with_credentials()),
            next_page_params: None,
            prev_page_params: None,
        };

        for printed in [
            format!("{request:?}"),
            format!("{retried:?}"),
            format!("{request_with_token:?}"),
            format!("{multipart_request_with_token:?}"),
            format!("{response:?}"),
            format!("{parsed:?}"),
        ] {
            assert!(!printed.contains(NOT_A_REAL_TOKEN), "{printed}");
            assert!(printed.contains("REDACTED"), "{printed}");
        }
        let redacted_url =
            "url: 'https://public-api.wordpress.com/oauth2/token-info?client_id=11&token=REDACTED'";
        assert!(
            format!("{request_with_token:?}").contains(redacted_url),
            "{request_with_token:?}"
        );
        assert!(
            format!("{multipart_request_with_token:?}").contains(redacted_url),
            "{multipart_request_with_token:?}"
        );
        let body_size = format!("body: '<{} bytes, not printed>'", form_body.len());
        assert!(format!("{request:?}").contains(&body_size), "{request:?}");
        assert!(
            format!("{response:?}").contains(r#""access_token":"REDACTED""#),
            "{response:?}"
        );
        // The retry's `Basic` credentials are base64, so check for them as sent.
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(format!("admin:{NOT_A_REAL_TOKEN}"));
        assert!(!format!("{retried:?}").contains(&encoded));
    }

    #[rstest]
    #[case(serde_json::Value::String("test".to_string()), "test")]
    #[case(serde_json::json!(42), "42")]
    #[case(serde_json::json!(true), "true")]
    #[case(serde_json::Value::Null, "null")]
    fn test_multipart_form_field_from_json_primitives(
        #[case] value: serde_json::Value,
        #[case] expected: &str,
    ) {
        let result = WpMultipartFormField::from_json("key".to_string(), value);
        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0],
            WpMultipartFormField::Text {
                name: "key".to_string(),
                value: expected.to_string()
            }
        );
    }

    #[rstest]
    #[case(
        r#"{"key": ["a", "b", "c"]}"#,
        vec![
            ("key[0]", "a"),
            ("key[1]", "b"),
            ("key[2]", "c"),
        ]
    )]
    #[case(
        r#"{"key": [["a", "b"], ["c", "d"]]}"#,
        vec![
            ("key[0][0]", "a"),
            ("key[0][1]", "b"),
            ("key[1][0]", "c"),
            ("key[1][1]", "d"),
        ]
    )]
    #[case(
        r#"{"key": {"foo": "bar", "baz": "qux"}}"#,
        vec![
            ("key[baz]", "qux"),
            ("key[foo]", "bar"),
        ]
    )]
    #[case(
        r#"{"key": {"outer": {"inner": "value"}}}"#,
        vec![("key[outer][inner]", "value")]
    )]
    #[case(
        r#"{"key": {"tags": ["tag1", "tag2"], "metadata": {"author": "john"}}}"#,
        vec![
            ("key[metadata][author]", "john"),
            ("key[tags][0]", "tag1"),
            ("key[tags][1]", "tag2"),
        ]
    )]
    fn test_multipart_form_field_from_json_complex(
        #[case] json: serde_json::Value,
        #[case] expected: Vec<(&str, &str)>,
    ) {
        let serde_json::Value::Object(obj) = json else {
            panic!("Expected JSON object");
        };
        assert_eq!(obj.len(), 1, "Expected exactly one key-value pair");
        let (key, value) = obj.into_iter().next().unwrap();
        let result = WpMultipartFormField::from_json(key, value);
        assert_eq!(result.len(), expected.len());

        for (i, (expected_name, expected_value)) in expected.iter().enumerate() {
            assert_eq!(
                result[i],
                WpMultipartFormField::Text {
                    name: expected_name.to_string(),
                    value: expected_value.to_string()
                }
            );
        }
    }

    #[rstest]
    #[case(r#"<foo>"#, ResponseBodyType::MaybeHtml)]
    #[case(r#"</foo>"#, ResponseBodyType::MaybeHtml)]
    #[case(r#"{"foo": "bar"}"#, ResponseBodyType::ValidJson)]
    #[case("foo", ResponseBodyType::Other)]
    #[case("", ResponseBodyType::Other)]
    fn test_response_body_type(#[case] input: &str, #[case] expected: ResponseBodyType) {
        assert_eq!(ResponseBodyType::new(input), expected);
    }

    #[rstest]
    #[case(
        "<http://localhost/wp-json/wp/v2/posts?page=2>; rel=\"next\"",
        None,
        Some("http://localhost/wp-json/wp/v2/posts?page=2")
    )]
    #[case(
        "<http://localhost/wp-json/wp/v2/posts?page=1>; rel=\"prev\", <http://localhost/wp-json/wp/v2/posts?page=3>; rel=\"next\"",
        Some("http://localhost/wp-json/wp/v2/posts?page=1"),
        Some("http://localhost/wp-json/wp/v2/posts?page=3")
    )]
    #[case(
        "<http://localhost/wp-json/wp/v2/posts?page=5>; rel=\"prev\"",
        Some("http://localhost/wp-json/wp/v2/posts?page=5"),
        None
    )]
    fn test_link_header_can_be_parsed(
        #[case] link: &str,
        #[case] expected_prev_link_header: Option<&str>,
        #[case] expected_next_link_header: Option<&str>,
    ) {
        let response = WpNetworkResponse {
            body: Vec::with_capacity(0),
            status_code: 200,
            response_header_map: Arc::new(
                WpNetworkHeaderMap::from_map([("Link".to_string(), link.to_string())].into())
                    .unwrap(),
            ),
            request_url: WpEndpointUrl("http://example.com".to_string()),
            request_method: RequestMethod::GET,
            request_header_map: Arc::new(WpNetworkHeaderMap::default()),
            response_url: None,
        };
        assert_eq!(
            expected_prev_link_header
                .and_then(|s| Url::parse(s).ok())
                .as_ref(),
            response.get_link_header("prev").first(),
            "response headers: {:?}",
            response.response_header_map.inner
        );
        assert_eq!(
            expected_next_link_header
                .and_then(|s| Url::parse(s).ok())
                .as_ref(),
            response.get_link_header("next").first(),
            "response headers: {:?}",
            response.response_header_map.inner
        );
    }

    fn response_with_link_header(request_url: &str, link: &str) -> WpNetworkResponse {
        WpNetworkResponse {
            body: Vec::with_capacity(0),
            status_code: 200,
            response_header_map: Arc::new(
                WpNetworkHeaderMap::from_map([("Link".to_string(), link.to_string())].into())
                    .unwrap(),
            ),
            request_url: WpEndpointUrl(request_url.to_string()),
            request_method: RequestMethod::GET,
            request_header_map: Arc::new(WpNetworkHeaderMap::default()),
            response_url: None,
        }
    }

    #[rstest]
    #[case::absolute(
        "https://example.com/",
        "https://example.com/wp-json/",
        "https://example.com/wp-json/"
    )]
    #[case::root_relative(
        "https://example.com/",
        "/wp/wp-json/",
        "https://example.com/wp/wp-json/"
    )]
    #[case::protocol_relative(
        "https://example.com/",
        "//example.com/wp-json/",
        "https://example.com/wp-json/"
    )]
    #[case::path_relative(
        "https://example.com/blog/",
        "wp-json/",
        "https://example.com/blog/wp-json/"
    )]
    #[case::query_only(
        "https://example.com/",
        "?rest_route=/",
        "https://example.com/?rest_route=/"
    )]
    #[case::relative_to_request_path(
        "https://example.com/wp-json/wp/v2/posts?page=1",
        "posts?page=2",
        "https://example.com/wp-json/wp/v2/posts?page=2"
    )]
    fn test_link_header_resolves_against_request_url(
        #[case] request_url: &str,
        #[case] target: &str,
        #[case] expected: &str,
    ) {
        let response =
            response_with_link_header(request_url, &format!(r#"<{target}>; rel="next""#));
        assert_eq!(
            response.get_link_header("next"),
            [Url::parse(expected).unwrap()]
        );
    }

    #[test]
    fn test_link_header_resolves_against_where_a_redirect_ended() {
        let response = WpNetworkResponse {
            response_url: Some(WpEndpointUrl("https://www.example.com/blog/".to_string())),
            ..response_with_link_header("https://example.com/blog", r#"<wp-json/>; rel="next""#)
        };
        assert_eq!(
            response.get_link_header("next"),
            [Url::parse("https://www.example.com/blog/wp-json/").unwrap()]
        );
    }

    #[test]
    fn test_link_header_reads_the_rest_of_a_header_with_a_bad_entry() {
        // A malformed entry, and a comma inside a target, don't affect the other entries.
        let response = response_with_link_header(
            "https://example.com/",
            r#"junk, <https://example.com/?ids=1,2&page=2>; rel="next", </wp-json/>; rel="https://api.w.org/""#,
        );
        assert_eq!(
            response.get_link_header("next"),
            [Url::parse("https://example.com/?ids=1,2&page=2").unwrap()]
        );
        assert_eq!(
            response.get_link_header("https://api.w.org/"),
            [Url::parse("https://example.com/wp-json/").unwrap()]
        );
    }

    fn urls(urls: &[&str]) -> Vec<Url> {
        urls.iter().map(|url| Url::parse(url).unwrap()).collect()
    }

    // OkHttp's `toMultimap()` (Kotlin) gives one value per `Link` line.
    #[test]
    fn test_link_header_reads_every_line_in_order() {
        let response = WpNetworkResponse {
            response_header_map: Arc::new(
                WpNetworkHeaderMap::from_multi_map(
                    [(
                        "link".to_string(),
                        vec![
                            r#"</a>; rel="next""#.to_string(),
                            r#"<https://example.com/?ids=1,2>; rel="next", </c>; rel="prev""#
                                .to_string(),
                        ],
                    )]
                    .into(),
                )
                .unwrap(),
            ),
            ..response_with_link_header("https://example.com/", "")
        };
        assert_eq!(
            response.get_link_header("next"),
            urls(&["https://example.com/a", "https://example.com/?ids=1,2"])
        );
        assert_eq!(
            response.get_link_header("prev"),
            urls(&["https://example.com/c"])
        );
    }

    #[test]
    fn test_link_header_keeps_a_piece_that_isnt_ascii() {
        // `WpNetworkHeaderMap` splits this at both commas. The middle piece isn't ASCII; if it
        // were dropped, the pieces either side would join into `<https://example.com/?a=1,</p>`.
        let response = response_with_link_header(
            "https://example.com/",
            r#"<https://example.com/?a=1,é>; rel="next", </p>; rel="prev""#,
        );
        assert_eq!(
            response.get_link_header("next"),
            urls(&["https://example.com/?a=1,%C3%A9"])
        );
        assert_eq!(
            response.get_link_header("prev"),
            urls(&["https://example.com/p"])
        );
    }

    // `WpNetworkHeaderMap` splits these at the commas inside the quoted values and the query,
    // so this checks they survive the round trip.
    #[test]
    fn test_link_header_keeps_commas_in_quoted_params_and_queries() {
        let response = response_with_link_header(
            "https://sentry.io/api/0/projects/1/groups/",
            r#"<?&cursor=1420837590:0:1>; rel="previous"; results="false", <https://example.com/?ids=1,2>; rel="next"; csv="one,two", </last>; rel="last""#,
        );
        assert_eq!(
            response.get_link_header("previous"),
            urls(&["https://sentry.io/api/0/projects/1/groups/?&cursor=1420837590:0:1"])
        );
        assert_eq!(
            response.get_link_header("next"),
            urls(&["https://example.com/?ids=1,2"])
        );
        assert_eq!(
            response.get_link_header("last"),
            urls(&["https://sentry.io/last"])
        );
    }

    #[test]
    fn test_link_header_without_a_usable_request_url() {
        // There's nothing to resolve a relative target against, and only `http(s)` targets
        // are kept.
        let response = response_with_link_header(
            "not a url",
            r#"<https://example.com/a>; rel="next", </b>; rel="next", <mailto:a@example.com>; rel="next", <ftp://example.com/c>; rel="next""#,
        );
        assert_eq!(
            response.get_link_header("next"),
            urls(&["https://example.com/a"])
        );
    }

    #[test]
    fn test_link_header_leaves_out_links_about_another_resource() {
        let response = response_with_link_header(
            "https://example.com/",
            r##"</a>; rel="next"; anchor="#comments", </b>; rel="next"; anchor="/other", </c>; rel="next"; anchor="", </d>; rel="next""##,
        );
        assert_eq!(
            response.get_link_header("next"),
            urls(&["https://example.com/c", "https://example.com/d"])
        );
    }

    #[rstest]
    #[case::mailto("mailto:someone@example.com")]
    #[case::ftp("ftp://example.com/wp-json/")]
    fn test_link_header_ignores_targets_that_arent_http(#[case] target: &str) {
        let response = response_with_link_header(
            "https://example.com/",
            &format!(r#"<{target}>; rel="next""#),
        );
        assert_eq!(response.get_link_header("next"), Vec::<Url>::new());
    }

    fn pagination_test_response(
        query: &str,
        link: Option<&str>,
        total_pages: Option<u32>,
    ) -> WpNetworkResponse {
        let headers = [
            link.map(|l| ("Link".to_string(), l.to_string())),
            total_pages.map(|t| (HEADER_KEY_WP_TOTAL_PAGES.to_string(), t.to_string())),
        ];
        WpNetworkResponse {
            body: Vec::with_capacity(0),
            status_code: 200,
            response_header_map: Arc::new(
                WpNetworkHeaderMap::from_map(headers.into_iter().flatten().collect()).unwrap(),
            ),
            request_url: WpEndpointUrl(format!(
                "https://public-api.wordpress.com/wp/v2/sites/1/categories?{query}"
            )),
            request_method: RequestMethod::GET,
            request_header_map: Arc::new(WpNetworkHeaderMap::default()),
            response_url: None,
        }
    }

    #[rstest]
    #[case::first_page("page=1&per_page=100", None, Some(11), Some(2), None)]
    #[case::no_page_param("per_page=100", None, Some(11), Some(2), None)]
    #[case::middle_page("page=5&per_page=100", None, Some(11), Some(6), Some(4))]
    #[case::last_page("page=11&per_page=100", None, Some(11), None, Some(10))]
    #[case::single_page("per_page=100", None, Some(1), None, None)]
    #[case::link_header_wins(
        "page=1&per_page=100",
        Some(r#"<https://example.com/wp-json/wp/v2/categories?page=5>; rel="next""#),
        Some(11),
        Some(5),
        None
    )]
    #[case::wpcom_proxy_link_header(
        "page=1&per_page=100",
        Some(r#"<https://public-api.wordpress.com/>; rel="https://api.w.org/""#),
        Some(11),
        Some(2),
        None
    )]
    #[case::past_last_page("page=20&per_page=100", None, Some(11), None, Some(11))]
    #[case::page_zero("page=0&per_page=100", None, Some(11), Some(1), None)]
    #[case::offset("offset=10&per_page=100", None, Some(11), None, None)]
    #[case::zero_offset("offset=0&per_page=100", None, Some(11), Some(2), None)]
    #[case::no_total_pages("page=1&per_page=100", None, None, None, None)]
    fn test_pagination_params_falls_back_to_total_pages(
        #[case] query: &str,
        #[case] link: Option<&str>,
        #[case] total_pages: Option<u32>,
        #[case] expected_next_page: Option<u32>,
        #[case] expected_prev_page: Option<u32>,
    ) {
        let response = pagination_test_response(query, link, total_pages);
        let next: Option<crate::terms::TermListParams> =
            response.pagination_params(PaginationHeaderKey::Next);
        let prev: Option<crate::terms::TermListParams> =
            response.pagination_params(PaginationHeaderKey::Prev);
        assert_eq!(next.map(|p| p.page), expected_next_page.map(Some));
        assert_eq!(prev.map(|p| p.page), expected_prev_page.map(Some));
    }

    #[test]
    fn test_pagination_params_from_total_pages_keeps_request_filters() {
        use crate::terms::{TermId, TermListParams};

        let response = pagination_test_response(
            "page=1&per_page=100&search=x&include=1%2C2%2C3",
            None,
            Some(11),
        );
        assert_eq!(
            response.pagination_params(PaginationHeaderKey::Next),
            Some(TermListParams {
                page: Some(2),
                per_page: Some(100),
                search: Some("x".to_string()),
                include: vec![TermId(1), TermId(2), TermId(3)],
                ..Default::default()
            })
        );
    }

    #[test]
    fn test_header_map_from_map() {
        let hash_map = [
            ("Age".to_string(), "1,2".to_string()),
            (
                http::header::LINK.to_string(),
                "<https://one.example.com>; rel=\"preconnect\", <https://two.example.com>"
                    .to_string(),
            ),
            ("User-Agent".to_string(), "".to_string()),
        ]
        .into();
        let header_map = WpNetworkHeaderMap::from_map(hash_map).unwrap();
        assert_header_map_values(&header_map, "Age", vec!["1", "2"]);
        assert_header_map_values(
            &header_map,
            http::header::LINK.as_str(),
            vec![
                "<https://one.example.com>; rel=\"preconnect\"",
                "<https://two.example.com>",
            ],
        );
        assert_header_map_values(&header_map, "User-Agent", vec![]);
    }

    #[test]
    fn test_header_map_from_multi_map() {
        let hash_map = [
            ("Age".to_string(), vec!["1".to_string(), "2,3".to_string()]),
            (
                http::header::LINK.to_string(),
                vec![
                    "<https://one.example.com>; rel=\"preconnect\", <https://two.example.com>"
                        .to_string(),
                ],
            ),
            ("Retry-After".to_string(), vec!["120".to_string()]),
            ("User-Agent".to_string(), vec![]),
        ]
        .into();
        let header_map = WpNetworkHeaderMap::from_multi_map(hash_map).unwrap();
        assert_header_map_values(&header_map, "Age", vec!["1", "2", "3"]);
        assert_header_map_values(
            &header_map,
            http::header::LINK.as_str(),
            vec![
                "<https://one.example.com>; rel=\"preconnect\"",
                "<https://two.example.com>",
            ],
        );
        assert_header_map_values(&header_map, "Retry-After", vec!["120"]);
        assert_header_map_values(&header_map, "User-Agent", vec![]);
    }

    // The executors build a response's headers with `from_map` in Swift and `from_multi_map` in
    // Kotlin. A value that's rejected there fails the whole response.
    #[test]
    fn test_header_map_keeps_a_value_that_isnt_ascii() {
        let file_name = r#"attachment; filename="café.jpg""#.to_string();
        let header_map = WpNetworkHeaderMap::from_multi_map(
            [("Content-Disposition".to_string(), vec![file_name.clone()])].into(),
        )
        .expect("a non-ASCII value is valid");
        assert_eq!(
            header_map.to_map().get("content-disposition"),
            Some(&vec![file_name])
        );
    }

    // The Kotlin executor turns off OkHttp's checks of header values, and relies on the header map
    // to reject these.
    #[rstest]
    #[case::line_feed("a\nb")]
    #[case::carriage_return("a\rb")]
    #[case::nul("a\0b")]
    fn test_header_map_rejects_a_control_character(#[case] value: &str) {
        assert_eq!(
            WpNetworkHeaderMap::from_map([("X-Test".to_string(), value.to_string())].into())
                .expect_err("a control character isn't valid"),
            WpNetworkHeaderMapError::InvalidHeaderValue {
                header_value: value.to_string()
            }
        );
    }

    #[rstest]
    #[case(r#"Basic realm="example", charset="UTF-8""#, HttpAuthMethod::Basic(BasicAuthenticationDetails {
        realm: Some("example".to_string()),
        requires_utf8: true,
    }))]
    #[case(r#"Basic realm="example""#, HttpAuthMethod::Basic(BasicAuthenticationDetails {
        realm: Some("example".to_string()),
        requires_utf8: false,
    }))]
    #[case(r#"Digest realm="example", nonce="123", qop="auth", algorithm="MD5", opaque="123""#, HttpAuthMethod::Digest(DigestAuthenticationDetails {
        realm: Some("example".to_string()),
        nonce: "123".to_string(),
        qop: "auth".to_string(),
        algorithm: Some("MD5".to_string()),
        opaque: "123".to_string(),
        requires_utf8: false,
    }))]
    #[case(r#"Digest realm="secure", nonce="xyz789", qop="auth", algorithm="SHA-256", opaque="abc""#, HttpAuthMethod::Digest(DigestAuthenticationDetails {
        realm: Some("secure".to_string()),
        nonce: "xyz789".to_string(),
        qop: "auth".to_string(),
        algorithm: Some("SHA-256".to_string()),
        opaque: "abc".to_string(),
        requires_utf8: false,
    }))]
    #[case(r#"Digest realm="api", nonce="456def", qop="auth-int", algorithm="SHA-512", opaque="def""#, HttpAuthMethod::Digest(DigestAuthenticationDetails {
        realm: Some("api".to_string()),
        nonce: "456def".to_string(),
        qop: "auth-int".to_string(),
        algorithm: Some("SHA-512".to_string()),
        opaque: "def".to_string(),
        requires_utf8: false,
    }))]
    #[case(r#"Digest realm="test", nonce="789ghi", qop="auth", algorithm="SHA3-256", opaque="ghi", charset="UTF-8""#, HttpAuthMethod::Digest(DigestAuthenticationDetails {
        realm: Some("test".to_string()),
        nonce: "789ghi".to_string(),
        qop: "auth".to_string(),
        algorithm: Some("SHA3-256".to_string()),
        opaque: "ghi".to_string(),
        requires_utf8: true,
    }))]

    fn assert_get_http_auth_message_parses_valid_values(
        #[case] header_value: &str,
        #[case] expected_value: HttpAuthMethod,
    ) {
        let mut header_map: WpNetworkHeaderMap = WpNetworkHeaderMap::new(HeaderMap::new());
        header_map.insert(http::header::WWW_AUTHENTICATE, header_value.to_string());

        let response = WpNetworkResponse {
            body: Vec::with_capacity(0),
            status_code: 401,
            response_header_map: Arc::new(header_map),
            request_url: WpEndpointUrl("http://example.com".to_string()),
            request_method: RequestMethod::GET,
            request_header_map: Arc::new(WpNetworkHeaderMap::default()),
            response_url: None,
        };

        assert_eq!(response.get_http_auth_method(), Ok(Some(expected_value)));
    }

    #[rstest]
    #[case("120", 120)]
    #[case( Utc::now().add(Duration::from_secs(121)).to_rfc2822(), 120)]
    fn assert_get_http_retry_duration_parses_valid_values(
        #[case] header_value: String,
        #[case] expected_value: u64,
    ) {
        let mut header_map: WpNetworkHeaderMap = WpNetworkHeaderMap::new(HeaderMap::new());
        header_map.insert(http::header::RETRY_AFTER, header_value);

        let response = WpNetworkResponse {
            body: Vec::with_capacity(0),
            status_code: 429,
            response_header_map: Arc::new(header_map),
            request_url: WpEndpointUrl("http://example.com".to_string()),
            request_method: RequestMethod::GET,
            request_header_map: Arc::new(WpNetworkHeaderMap::default()),
            response_url: None,
        };

        assert_eq!(response.get_retry_after(), Some(expected_value));
    }

    fn assert_header_map_values(header_map: &WpNetworkHeaderMap, key: &str, values: Vec<&str>) {
        assert_eq!(
            header_map
                .inner
                .get_all(key)
                .iter()
                .map(|h| h.to_str().unwrap())
                .collect::<Vec<&str>>(),
            values
        );
    }

    fn test_url() -> ApiEndpointUrl {
        ApiEndpointUrl::new(Url::parse("https://example.com/api/endpoint").unwrap())
    }

    #[test]
    fn test_post_form_urlencoded_content_type() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            key: String,
        }

        let params = TestParams {
            key: "value".to_string(),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let content_type = request
            .header_map
            .inner
            .get(http::header::CONTENT_TYPE)
            .expect("Content-Type header should be set");
        assert_eq!(
            content_type.to_str().unwrap(),
            "application/x-www-form-urlencoded"
        );
    }

    #[test]
    fn test_post_form_urlencoded_body() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            foo: String,
            bar: String,
        }

        let params = TestParams {
            foo: "hello".to_string(),
            bar: "world".to_string(),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(body_str, "foo=hello&bar=world");
    }

    #[test]
    fn test_post_form_urlencoded_special_characters() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            url: String,
            data: String,
        }

        let params = TestParams {
            url: "https://example.com/path?query=1".to_string(),
            data: "a&b=c".to_string(),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(
            body_str,
            "url=https%3A%2F%2Fexample.com%2Fpath%3Fquery%3D1&data=a%26b%3Dc"
        );
    }

    #[test]
    fn test_post_form_urlencoded_method() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            key: String,
        }

        let params = TestParams {
            key: "value".to_string(),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        assert_eq!(request.method, RequestMethod::POST);
    }

    #[test]
    fn test_post_form_urlencoded_numeric_types() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            large_number: u64,
            negative: i32,
        }

        let params = TestParams {
            large_number: 12345678901234,
            negative: -42,
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(body_str, "large_number=12345678901234&negative=-42");
    }

    #[test]
    fn test_post_form_urlencoded_spaces() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            message: String,
        }

        let params = TestParams {
            message: "hello world".to_string(),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        // serde_urlencoded uses + for spaces (application/x-www-form-urlencoded standard)
        assert_eq!(body_str, "message=hello+world");
    }

    #[test]
    fn test_post_form_urlencoded_unicode() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            text: String,
        }

        let params = TestParams {
            text: "日本語".to_string(),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(body_str, "text=%E6%97%A5%E6%9C%AC%E8%AA%9E");
    }

    #[test]
    fn test_post_form_urlencoded_empty_string() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            empty: String,
            filled: String,
        }

        let params = TestParams {
            empty: "".to_string(),
            filled: "value".to_string(),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(body_str, "empty=&filled=value");
    }

    #[test]
    fn test_post_form_urlencoded_optional_none_skipped() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            required: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            optional: Option<String>,
        }

        let params = TestParams {
            required: "value".to_string(),
            optional: None,
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(body_str, "required=value");
    }

    #[test]
    fn test_post_form_urlencoded_optional_some_included() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            required: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            optional: Option<String>,
        }

        let params = TestParams {
            required: "value".to_string(),
            optional: Some("present".to_string()),
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(body_str, "required=value&optional=present");
    }

    #[test]
    fn test_post_form_urlencoded_boolean() {
        let builder = InnerRequestBuilder::new(WpAuthenticationProvider::none().into());

        #[derive(Serialize)]
        struct TestParams {
            enabled: bool,
            disabled: bool,
        }

        let params = TestParams {
            enabled: true,
            disabled: false,
        };

        let request = builder.post_form_urlencoded(test_url(), &params);

        let body = request.body.expect("Body should be set");
        let body_str = String::from_utf8(body.inner.clone()).expect("Body should be valid UTF-8");
        assert_eq!(body_str, "enabled=true&disabled=false");
    }
}
