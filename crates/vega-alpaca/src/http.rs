//! The one place bytes leave the process: a minimal HTTP seam.
//!
//! [`crate::rest::RestClient`] builds every request in full, auth headers
//! included, and hands it to a [`Transport`]. [`ReqwestTransport`] sends it
//! over the network; tests send it to an in-memory server, which keeps
//! timing checks exact on Tokio's paused clock (a real socket would let the
//! paused clock jump ahead while bytes are in flight).

use std::fmt;
use std::future::Future;
use std::time::Duration;

use url::Url;

/// A header on an outgoing request. A sensitive value never appears in
/// `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub struct Header {
    pub name: &'static str,
    pub value: String,
    pub sensitive: bool,
}

impl fmt::Debug for Header {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value: &dyn fmt::Debug = if self.sensitive { &"***" } else { &self.value };
        f.debug_struct("Header")
            .field("name", &self.name)
            .field("value", value)
            .finish()
    }
}

/// An HTTP method. Market data and account reads are `GET`; orders are
/// placed with `POST`, replaced with `PATCH` and cancelled with `DELETE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Method {
    #[default]
    Get,
    Post,
    Patch,
    Delete,
}

/// An outgoing request. A `body` is sent as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: Method,
    pub url: Url,
    pub headers: Vec<Header>,
    pub body: Option<String>,
}

impl HttpRequest {
    /// A `GET` of `url` with no body.
    pub fn get(url: Url, headers: Vec<Header>) -> Self {
        Self {
            method: Method::Get,
            url,
            headers,
            body: None,
        }
    }

    /// The value of the first header named `name`, ignoring case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }
}

/// A response: status and body. Headers are not needed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// The request never got a response: no connection, a timeout, a reset.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransportError(pub String);

/// Sends a request and returns whatever status came back. A non-2xx status
/// is a response, not an error; only a missing response is.
pub trait Transport: Send + Sync {
    fn send(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, TransportError>> + Send;
}

/// [`Transport`] over the network.
#[derive(Debug, Clone)]
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    /// `timeout` covers a whole request, from connecting to the last byte.
    pub fn new(timeout: Duration) -> Result<Self, TransportError> {
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .user_agent(concat!("vega/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| TransportError(e.to_string()))?;
        Ok(Self { client })
    }
}

impl Transport for ReqwestTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut builder = match request.method {
            Method::Get => self.client.get(request.url),
            Method::Post => self.client.post(request.url),
            Method::Patch => self.client.patch(request.url),
            Method::Delete => self.client.delete(request.url),
        };
        if let Some(body) = request.body {
            builder = builder
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        }
        for header in request.headers {
            let mut value = reqwest::header::HeaderValue::from_str(&header.value)
                .map_err(|_| TransportError(format!("header `{}` is not valid", header.name)))?;
            value.set_sensitive(header.sensitive);
            builder = builder.header(header.name, value);
        }
        let response = builder
            .send()
            .await
            .map_err(|e| TransportError(e.to_string()))?;
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|e| TransportError(e.to_string()))?;
        Ok(HttpResponse { status, body })
    }
}
