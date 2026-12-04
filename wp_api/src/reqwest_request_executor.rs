use crate::{
    api_error::{InvalidSslErrorReason, RequestExecutionError, RequestExecutionErrorReason},
    log_redaction::{WpRequestUrlLogDetail, redact_request_url_for_log},
    request::{
        NetworkRequestAccessor, RequestContext, RequestExecutor, RequestMethod,
        WpMultipartFormField, WpMultipartFormRequest, WpNetworkHeaderMap, WpNetworkRequest,
        WpNetworkResponse, endpoint::WpEndpointUrl, user_agent,
    },
};
use async_trait::async_trait;
use h2::Error as Http2Error;
use http::{HeaderMap, HeaderValue};
use hyper::Error as HyperError;
use reqwest::multipart::Part;
use rustls::{CertificateError, Error as TlsError};
use std::{error::Error, sync::Arc, time::Duration};

const DEFAULT_TIMEOUT: u64 = 10;

#[derive(Debug)]
pub struct ReqwestRequestExecutor {
    client: reqwest::Client,
}

impl Default for ReqwestRequestExecutor {
    fn default() -> Self {
        Self::new_with_default_timeout(false)
    }
}

impl ReqwestRequestExecutor {
    pub fn new(danger_accept_invalid_certs: bool, timeout: Duration) -> Self {
        Self {
            client: reqwest::Client::builder()
                .danger_accept_invalid_certs(danger_accept_invalid_certs)
                .timeout(timeout)
                .tls_backend_rustls()
                .build()
                .expect("We should be able to build the reqwest client with this configuration"),
        }
    }

    pub fn new_with_default_timeout(danger_accept_invalid_certs: bool) -> Self {
        Self::new(
            danger_accept_invalid_certs,
            Duration::from_secs(DEFAULT_TIMEOUT),
        )
    }

    pub fn new_with_cookie_store() -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(DEFAULT_TIMEOUT))
                .tls_backend_rustls()
                .cookie_store(true)
                .build()
                .expect("We should be able to build the reqwest client with this configuration"),
        }
    }
}

impl ReqwestRequestExecutor {
    pub async fn async_request(
        &self,
        wp_request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, reqwest::Error> {
        let mut response = self.request_builder(&wp_request).send().await?;
        let response_url = response.url().to_string();
        let response_header_map = std::mem::take(response.headers_mut());

        let status = response.status();
        let body = response.bytes().await?;

        Ok(WpNetworkResponse {
            status_code: status.as_u16() as u32,
            body: body.to_vec(),
            response_header_map: Arc::new(WpNetworkHeaderMap::new(response_header_map)),
            request_url: wp_request.url(),
            request_method: wp_request.method(),
            request_header_map: wp_request.header_map(),
            response_url: Some(WpEndpointUrl(response_url)),
        })
    }

    fn request_builder(&self, wp_request: &WpNetworkRequest) -> reqwest::RequestBuilder {
        let mut request_header_map = wp_request.header_map().to_header_map();
        request_header_map.insert(
            http::header::USER_AGENT,
            user_agent::reqwest::user_agent_for_reqwest_request_executor(),
        );
        let mut request = self
            .client
            .request(
                Self::request_method(wp_request.method()),
                wp_request.url().0.as_str(),
            )
            .headers(request_header_map);
        if let Some(body) = wp_request.body() {
            request = request.body(body.contents());
        }
        request
    }

    pub fn request_method(method: RequestMethod) -> http::Method {
        match method {
            RequestMethod::GET => reqwest::Method::GET,
            RequestMethod::POST => reqwest::Method::POST,
            RequestMethod::PUT => reqwest::Method::PUT,
            RequestMethod::DELETE => reqwest::Method::DELETE,
            RequestMethod::HEAD => reqwest::Method::HEAD,
        }
    }
}

#[async_trait]
impl RequestExecutor for ReqwestRequestExecutor {
    async fn execute(
        &self,
        request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        let url = request.url().0.clone();
        let method = request.method();
        self.async_request(request)
            .await
            .map_err(|e| request_execution_error_from_reqwest(e, url, method))
    }

    async fn upload(
        &self,
        upload_request: Arc<WpMultipartFormRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        let request = self
            .client
            .request(
                Self::request_method(upload_request.method()),
                upload_request.url().0.as_str(),
            )
            .headers(upload_request.header_map().to_header_map());
        let mut form = reqwest::multipart::Form::new();

        for field in upload_request.form() {
            match field {
                WpMultipartFormField::Text { name, value } => {
                    form = form.text(name, value);
                }
                WpMultipartFormField::File { name, file } => {
                    let file_path = file.file_path;
                    let mut file_header_map = HeaderMap::new();
                    if let Some(mime_type) = &file.mime_type {
                        file_header_map.insert(
                            http::header::CONTENT_TYPE,
                            HeaderValue::from_str(mime_type).unwrap(),
                        );
                    }
                    let part = Part::file(file_path)
                        .await
                        .unwrap()
                        .headers(file_header_map);
                    form = form.part(name, part);
                }
            }
        }

        let url = upload_request.url().0.clone();
        let method = upload_request.method();
        let request = request.multipart(form);
        let mut response = request
            .send()
            .await
            .map_err(|e| request_execution_error_from_reqwest(e, url, method))?;

        let response_url = response.url().to_string();
        let header_map = std::mem::take(response.headers_mut());
        Ok(WpNetworkResponse {
            status_code: response.status().as_u16() as u32,
            body: response.bytes().await.unwrap().to_vec(),
            response_header_map: Arc::new(WpNetworkHeaderMap::new(header_map)),
            request_url: upload_request.url(),
            request_method: upload_request.method(),
            request_header_map: upload_request.header_map(),
            response_url: Some(WpEndpointUrl(response_url)),
        })
    }

    async fn download(
        &self,
        request: Arc<WpNetworkRequest>,
        destination_path: String,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        use tokio::io::AsyncWriteExt;

        let url = request.url().0.clone();
        let method = request.method();
        let failed =
            |error| request_execution_error_from_reqwest(error, url.clone(), method.clone());
        let unwritable = |_| RequestExecutionError::DownloadFileUnwritable {
            file_path: destination_path.clone(),
        };
        let mut response = self
            .request_builder(&request)
            .send()
            .await
            .map_err(&failed)?;
        let response_url = response.url().to_string();
        let response_header_map = std::mem::take(response.headers_mut());
        let status = response.status();

        let mut file = tokio::fs::File::create(&destination_path)
            .await
            .map_err(&unwritable)?;
        while let Some(chunk) = response.chunk().await.map_err(&failed)? {
            file.write_all(&chunk).await.map_err(&unwritable)?;
        }
        file.flush().await.map_err(&unwritable)?;

        Ok(WpNetworkResponse {
            status_code: status.as_u16() as u32,
            body: Vec::new(),
            response_header_map: Arc::new(WpNetworkHeaderMap::new(response_header_map)),
            request_url: request.url(),
            request_method: request.method(),
            request_header_map: request.header_map(),
            response_url: Some(WpEndpointUrl(response_url)),
        })
    }

    async fn sleep(&self, millis: u64) {
        tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
    }

    fn cancel(&self, _context: Arc<RequestContext>) {
        // No-op for reqwest
    }
}

fn request_execution_error_from_reqwest(
    error: reqwest::Error,
    request_url: String,
    request_method: RequestMethod,
) -> RequestExecutionError {
    let status_code = error.status().map(|s| s.as_u16() as u32);
    let reason = if error.is_timeout() {
        RequestExecutionErrorReason::HttpTimeoutError
    } else if let Some(tls_error) = error.as_tls_error() {
        tls_error.into()
    } else if let Some(io_error) = error.as_io_error() {
        match io_error.kind() {
            // The host resolved, but the connection couldn't be established. This
            // is caught here (before `is_connect()` below, which is the DNS
            // `NXDOMAIN` fallback) because a refused/unreachable connection
            // carries an inner `io::Error`.
            std::io::ErrorKind::ConnectionRefused
            | std::io::ErrorKind::HostUnreachable
            | std::io::ErrorKind::NetworkUnreachable => {
                RequestExecutionErrorReason::ConnectionError {
                    reason: io_error.to_string(),
                }
            }
            std::io::ErrorKind::UnexpectedEof => RequestExecutionErrorReason::HttpError {
                reason: "The server terminated the connection unexpectedly".to_string(),
            },
            _ => RequestExecutionErrorReason::HttpError {
                reason: io_error.to_string(),
            },
        }
    } else if let Some(hyper_error) = error.as_hyper_error() {
        hyper_error.into()
    } else if error.is_connect() {
        // DNS resolution failures surface here: reqwest performs name resolution as
        // part of establishing the connection, so a failed lookup is a connect error.
        RequestExecutionErrorReason::NonExistentSiteError {
            error_message: Some(error_message(&error)),
            suggested_action: None,
        }
    } else {
        RequestExecutionErrorReason::GenericError {
            error_message: error_message(&error),
        }
    };

    RequestExecutionError::RequestExecutionFailed {
        status_code,
        redirects: None,
        reason,
        request_url,
        request_method,
    }
}

/// Returns reqwest's text for `error`, which ends with the request's URL. The URL is
/// redacted by `redact_request_url_for_log`, since its query can carry a credential such
/// as a `token` value.
fn error_message(error: &reqwest::Error) -> String {
    let message = error.to_string();
    match error.url() {
        Some(url) => message.replace(url.as_str(), &error.url_for_log()),
        None => message,
    }
}

/// Converts all HTTPS errors to a RequestExecutionErrorReason
impl From<&TlsError> for RequestExecutionErrorReason {
    fn from(error: &TlsError) -> Self {
        match error {
            TlsError::InvalidCertificate(CertificateError::NotValidForNameContext {
                expected,
                presented,
            }) => RequestExecutionErrorReason::InvalidSslError {
                reason: InvalidSslErrorReason::CertificateNotValidForName {
                    hostname: expected.to_str().to_string(),
                    presented_hostnames: presented.to_vec(),
                },
            },
            _ => RequestExecutionErrorReason::GenericError {
                error_message: error.to_string(),
            },
        }
    }
}

/// Converts from the Hyper frameworks underlying errors to a RequestExecutionErrorReason
impl From<&HyperError> for RequestExecutionErrorReason {
    fn from(error: &HyperError) -> Self {
        if let Some(http2_error) = error.find::<Http2Error>() {
            if let Some(reason) = http2_error.reason() {
                return RequestExecutionErrorReason::HttpError {
                    reason: reason.description().to_string(),
                };
            } else {
                return RequestExecutionErrorReason::GenericError {
                    error_message: http2_error.to_string(),
                };
            }
        }

        if error.is_closed() {
            return RequestExecutionErrorReason::GenericError {
                error_message: error.to_string(),
            };
        }

        if error.is_incomplete_message() {
            // The server terminated the connection unexpectedly
            return RequestExecutionErrorReason::GenericError {
                error_message: error.to_string(),
            };
        }

        RequestExecutionErrorReason::GenericError {
            error_message: error.to_string(),
        }
    }
}

trait ExaminableError {
    /// Returns the request's URL as it can be printed: without the secrets
    /// `redact_request_url_for_log` removes, such as a `token` query value.
    fn url_for_log(&self) -> String;
    fn as_io_error(&self) -> Option<&std::io::Error>;
    fn as_tls_error(&self) -> Option<&TlsError>;
    fn as_hyper_error(&self) -> Option<&HyperError>;
}

impl ExaminableError for reqwest::Error {
    fn url_for_log(&self) -> String {
        self.url().map_or_else(
            || "<no URL>".to_string(),
            |url| redact_request_url_for_log(url.as_str(), WpRequestUrlLogDetail::Full),
        )
    }

    fn as_io_error(&self) -> Option<&std::io::Error> {
        self.find::<std::io::Error>()
    }

    fn as_tls_error(&self) -> Option<&TlsError> {
        if let Some(error) = self.as_io_error() {
            let Some(inner_error) = error.get_ref() else {
                println!("No inner error found for {}", self.url_for_log());
                return None;
            };

            let Some(io_error) = inner_error.downcast_ref::<std::io::Error>()?.get_ref() else {
                println!("No inner error found for {}", self.url_for_log());
                return None;
            };

            let Some(tls_error) = io_error.downcast_ref::<TlsError>() else {
                println!("No inner error found for {}", self.url_for_log());
                return None;
            };

            return Some(tls_error);
        }

        None
    }

    fn as_hyper_error(&self) -> Option<&HyperError> {
        self.find::<HyperError>()
    }
}

// It's probably possible to have a single implementation for all of these, but we can do that later
trait FindsError {
    fn find<E: Error + 'static>(&self) -> Option<&E>;
}

impl FindsError for reqwest::Error {
    fn find<E: Error + 'static>(&self) -> Option<&E> {
        find_error::<E>(self)
    }
}
impl FindsError for HyperError {
    fn find<E: Error + 'static>(&self) -> Option<&E> {
        find_error::<E>(self)
    }
}
impl FindsError for Http2Error {
    fn find<E: Error + 'static>(&self) -> Option<&E> {
        find_error::<E>(self)
    }
}

// From https://github.com/hyperium/hyper-util/blob/master/src/error.rs
pub(crate) fn find_error<'a, E: Error + 'static>(top: &'a (dyn Error + 'static)) -> Option<&'a E> {
    let mut err = Some(top);
    while let Some(src) = err {
        if src.is::<E>() {
            return src.downcast_ref();
        }
        err = src.source();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn response_url_is_where_a_redirect_ended() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            // `Connection: close`, so the client opens a new connection for the redirect.
            for response in [
                "HTTP/1.1 301 Moved Permanently\r\nLocation: /end/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let _ = socket.read(&mut request).await.unwrap();
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });

        let request = WpNetworkRequest::get(WpEndpointUrl(format!("{origin}/start")));
        let response = ReqwestRequestExecutor::new_with_default_timeout(false)
            .execute(request.into())
            .await
            .unwrap();
        server.await.unwrap();

        assert_eq!(response.status_code, 200);
        assert_eq!(response.request_url.0, format!("{origin}/start"));
        assert_eq!(response.final_url().0, format!("{origin}/end/"));
    }

    /// Serves one response made of `head` and `body` on a local port, and returns its origin.
    async fn serve_once(head: String, body: Vec<u8>) -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let _ = socket.read(&mut request).await.unwrap();
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        });
        (origin, server)
    }

    #[tokio::test]
    async fn a_download_writes_the_body_to_the_file() {
        // Bigger than one chunk, so the body arrives in several.
        let body: Vec<u8> = (0..300_000u32).map(|i| i as u8).collect();
        let (origin, server) = serve_once(
            format!(
                "HTTP/1.1 404 Not Found\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            ),
            body.clone(),
        )
        .await;
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("download");
        std::fs::write(&destination, b"an earlier download").unwrap();

        let request = WpNetworkRequest::get(WpEndpointUrl(format!("{origin}/a.png")));
        let response = ReqwestRequestExecutor::new_with_default_timeout(false)
            .download(request.into(), destination.to_string_lossy().into_owned())
            .await
            .unwrap();
        server.await.unwrap();

        // Written whatever the status, replacing what was there.
        assert_eq!(response.status_code, 404);
        assert!(response.body.is_empty());
        assert_eq!(
            response
                .response_header_map
                .to_header_map()
                .get(http::header::CONTENT_TYPE)
                .unwrap(),
            "image/png"
        );
        assert_eq!(std::fs::read(&destination).unwrap(), body);
    }

    #[tokio::test]
    async fn a_download_to_a_missing_folder_is_unwritable() {
        let (origin, server) = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\n".to_string(),
            vec![0],
        )
        .await;
        let destination = "/nonexistent-folder/download".to_string();

        let request = WpNetworkRequest::get(WpEndpointUrl(format!("{origin}/a.png")));
        let error = ReqwestRequestExecutor::new_with_default_timeout(false)
            .download(request.into(), destination.clone())
            .await
            .unwrap_err();
        server.abort();

        assert_eq!(
            error,
            RequestExecutionError::DownloadFileUnwritable {
                file_path: destination
            }
        );
    }

    // A refused connection — the host resolves (here, loopback), but nothing is
    // listening on the port — must classify as `ConnectionError`, not
    // `NonExistentSiteError` (which is reserved for DNS failures) and not the
    // generic `HttpError` (which is a failure *after* a connection is
    // established). Keeping the two apart lets `is_site_unreachable` cover both
    // consistently while callers can still tell a bad domain from a down server
    // across the Swift, Kotlin, and reqwest executors (#1495).
    //
    // The branch ordering in `request_execution_error_from_reqwest` is
    // load-bearing: `ECONNREFUSED` carries an inner `io::Error`, so it is caught
    // by the `as_io_error` branch *before* `is_connect()` — the DNS-`NXDOMAIN`
    // fallback that maps to `NonExistentSiteError`. This test guards that
    // ordering so a refactor can't silently reclassify a refused connection as
    // an unreachable site.
    #[tokio::test]
    async fn refused_connection_is_connection_error() {
        // Port 1 on loopback is privileged, so nothing is bound in any test
        // environment, and the OS refuses the connection immediately.
        let request = WpNetworkRequest::get(WpEndpointUrl("http://127.0.0.1:1".to_string()));
        let executor = ReqwestRequestExecutor::new_with_default_timeout(false);

        let error = executor
            .execute(request.into())
            .await
            .expect_err("connecting to a closed port must fail");

        let RequestExecutionError::RequestExecutionFailed { reason, .. } = error else {
            panic!("expected RequestExecutionFailed, got: {error:?}");
        };
        assert!(
            matches!(reason, RequestExecutionErrorReason::ConnectionError { .. }),
            "a refused connection must be ConnectionError, got: {reason:?}"
        );
    }

    #[tokio::test]
    async fn an_error_message_has_its_url_redacted() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let url_path = "/loop?token=not-a-real-token";
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port is free");
        let origin = format!(
            "http://{}",
            listener.local_addr().expect("the listener has an address")
        );
        // Redirects every request back to itself, until reqwest gives up with an error
        // that ends with the URL.
        let server = tokio::spawn(async move {
            let response = format!(
                "HTTP/1.1 302 Found\r\nLocation: {url_path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0; 4096];
                let _ = socket.read(&mut request).await;
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });

        let request = WpNetworkRequest::get(WpEndpointUrl(format!("{origin}{url_path}")));
        let error = ReqwestRequestExecutor::new_with_default_timeout(false)
            .execute(request.into())
            .await
            .expect_err("a redirect loop must fail");
        server.abort();

        let RequestExecutionError::RequestExecutionFailed {
            reason: RequestExecutionErrorReason::GenericError { error_message },
            ..
        } = error
        else {
            panic!("expected a GenericError, got: {error:?}");
        };
        assert!(
            !error_message.contains("not-a-real-token"),
            "{error_message}"
        );
        assert!(error_message.contains("token=REDACTED"), "{error_message}");
    }
}
