// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
use std::fmt;
use std::time::Duration;

use crate::wire::classify::{REDIRECT_MESSAGE, parse_retry_after};
use crate::wire::provider::{self, HttpRequest};
use crate::wire::types::{ChatResponse, StreamEvent};
use futures::Stream;

use crate::http::error::{Error, ErrorKind};
use crate::http::request::{ChatRequest, tags_header};
use crate::http::stream;
use crate::http::target::Target;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// The most a non-streaming answer (or an error body) may hold, as in the gateway.
pub const DEFAULT_MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

/// A client for one target. Cheap to clone (the HTTP pool is shared).
#[derive(Clone)]
pub struct Client {
    pub(super) target: Target,
    pub(super) http: reqwest::Client,
    pub(super) timeout: Duration,
    pub(super) max_response_bytes: usize,
}

/// Never prints the key.
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("target", &self.target)
            .field("timeout", &self.timeout)
            .field("max_response_bytes", &self.max_response_bytes)
            .finish()
    }
}

/// The error for a client that could not be built: a network-layer failure, but deterministic, so not retryable.
fn build_error(e: &dyn std::fmt::Display) -> Error {
    Error {
        retryable: false,
        ..Error::new(
            ErrorKind::Network,
            format!("the HTTP client could not be built (TLS backend): {e}"),
        )
    }
}

impl Client {
    /// A client for `target`, with the default timeout and response cap. Redirects are never followed.
    ///
    /// The base URL must be `https`, or `http` to this machine (`localhost`, `127.0.0.1` or `[::1]`). For a gateway
    /// on a private network without TLS, see [`Client::new_allowing_http`].
    ///
    /// An `http` URL is reached directly; the proxy settings of the environment apply to `https` only. To choose the
    /// proxy yourself, use [`Client::with_http`].
    ///
    /// # Errors
    /// - [`ErrorKind::InvalidRequest`]: the base URL is not one of those. The message names only its scheme, host and
    ///   port.
    /// - [`ErrorKind::Network`]: the HTTP client cannot be built (the TLS backend failed to initialise).
    ///
    /// Neither is retryable: building again fails the same way.
    pub fn new(target: Target) -> Result<Client, Error> {
        let url = target.check_url(false)?;
        Client::build(target, &url)
    }

    /// [`Client::new`], but the base URL may be `http` to any host. The key and every message then cross the network
    /// unencrypted, so use it only on a network you trust. As with [`Client::new`], an `http` URL is reached directly.
    ///
    /// # Errors
    /// As [`Client::new`]; a base URL that is neither `http` nor `https` is still refused.
    pub fn new_allowing_http(target: Target) -> Result<Client, Error> {
        let url = target.check_url(true)?;
        Client::build(target, &url)
    }

    fn build(target: Target, url: &reqwest::Url) -> Result<Client, Error> {
        // Redirects are not followed: a provider key header would go along.
        let mut http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        if url.scheme() == "http" {
            http = http.no_proxy();
        }
        let http = http.build().map_err(|e| build_error(&e))?;
        Ok(Client {
            target,
            http,
            timeout: DEFAULT_TIMEOUT,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        })
    }

    /// For `chat` and `embed`, the whole call; for `chat_stream`, the wait
    /// for the answer and the longest silence between two chunks.
    pub fn with_timeout(mut self, timeout: Duration) -> Client {
        self.timeout = timeout;
        self
    }

    /// The most a `chat` or `embed` answer, or any error body, may hold
    /// (default 32 MiB). A larger one is a `Malformed` error. Streams are
    /// not capped in total; each event is.
    pub fn with_max_response_bytes(mut self, max: usize) -> Client {
        self.max_response_bytes = max;
        self
    }

    /// Uses your own HTTP client (proxy, TLS roots, pooling). It is yours to
    /// make safe: do not let it follow redirects with credentials.
    pub fn with_http(mut self, http: reqwest::Client) -> Client {
        self.http = http;
        self
    }

    /// One non-streaming chat call.
    ///
    /// # Errors
    /// Any transport, provider or translation failure, classified (see [`Error`]).
    pub async fn chat(&self, request: impl Into<ChatRequest>) -> Result<ChatResponse, Error> {
        self.chat_inner(request.into())
            .await
            .map_err(|e| self.scrub(e))
    }

    async fn chat_inner(&self, mut request: ChatRequest) -> Result<ChatResponse, Error> {
        request.inner.stream = false;
        let target = self.target.translate(&request.inner.model);
        let http = provider::build_request(&target, &request.inner)
            .map_err(|e| Error::from_translate(e, None))?;
        let tags = self.tags(&request.tags)?;
        let resp = self.send(http, tags, Some(self.timeout), false).await?;
        let (status, retry_after, body) = read(resp, self.max_response_bytes).await?;
        check_redirect(status)?;
        provider::parse_response(self.target.kind(), status, &body)
            .map_err(|e| Error::from_translate(e, retry_after))
    }

    /// Events in order, then at most one error. A stream that ends before
    /// its `Done` ends with an error, never silently.
    pub async fn chat_stream(
        &self,
        request: impl Into<ChatRequest>,
    ) -> Result<impl Stream<Item = Result<StreamEvent, Error>>, Error> {
        self.stream_inner(request.into())
            .await
            .map_err(|e| self.scrub(e))
    }

    async fn stream_inner(
        &self,
        mut request: ChatRequest,
    ) -> Result<impl Stream<Item = Result<StreamEvent, Error>>, Error> {
        request.inner.stream = true;
        let target = self.target.translate(&request.inner.model);
        let http = provider::build_request(&target, &request.inner)
            .map_err(|e| Error::from_translate(e, None))?;
        let tags = self.tags(&request.tags)?;
        let resp = match tokio::time::timeout(self.timeout, self.send(http, tags, None, true)).await
        {
            Ok(r) => r?,
            Err(_) => return Err(Error::new(ErrorKind::Timeout, "the request timed out")),
        };
        let status = resp.status().as_u16();
        if status >= 300 {
            // The error body is bounded by the timeout too: a server that
            // promises a body and stalls must not hold the caller.
            let read = read(resp, self.max_response_bytes);
            let (status, retry_after, body) = match tokio::time::timeout(self.timeout, read).await {
                Ok(r) => r?,
                Err(_) => return Err(Error::new(ErrorKind::Timeout, "the request timed out")),
            };
            check_redirect(status)?;
            return Err(
                match provider::parse_response(self.target.kind(), status, &body) {
                    Err(e) => Error::from_translate(e, retry_after),
                    Ok(_) => Error::new(ErrorKind::Malformed, "unexpected answer"),
                },
            );
        }
        let key = Some(self.target.key().to_string());
        Ok(stream::events(self.target.kind(), resp, self.timeout, key))
    }

    /// The tags header, for a gateway target only; providers never see tags.
    pub(super) fn tags(
        &self,
        tags: &std::collections::BTreeMap<String, String>,
    ) -> Result<Option<String>, Error> {
        if !self.target.is_gateway() {
            return Ok(None);
        }
        tags_header(tags)
    }

    pub(super) async fn send(
        &self,
        http: HttpRequest,
        tags: Option<String>,
        timeout: Option<Duration>,
        sse: bool,
    ) -> Result<reqwest::Response, Error> {
        let mut builder = self.http.post(&http.url).body(http.body);
        for (k, v) in &http.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if sse {
            builder = builder.header("accept", "text/event-stream");
        }
        if let Some(tags) = tags {
            builder = builder.header(crate::wire::tags::HEADER, tags);
        }
        if let Some(t) = timeout {
            builder = builder.timeout(t);
        }
        builder.send().await.map_err(Error::from_reqwest)
    }

    pub(super) fn scrub(&self, e: Error) -> Error {
        e.scrubbed(Some(self.target.key()))
    }
}

pub(super) fn check_redirect(status: u16) -> Result<(), Error> {
    if (300..400).contains(&status) {
        return Err(Error::from_status(status, REDIRECT_MESSAGE, None));
    }
    Ok(())
}

pub(super) async fn read(
    mut resp: reqwest::Response,
    max: usize,
) -> Result<(u16, Option<Duration>, bytes::Bytes), Error> {
    let status = resp.status().as_u16();
    let retry_after = retry_after_of(resp.headers());
    let too_big = || {
        Error::new(
            ErrorKind::Malformed,
            format!("the response is larger than the limit of {max} bytes"),
        )
    };
    if resp.content_length().is_some_and(|n| n > max as u64) {
        return Err(too_big());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(Error::from_reqwest)? {
        if body.len() + chunk.len() > max {
            return Err(too_big());
        }
        body.extend_from_slice(&chunk);
    }
    Ok((status, retry_after, body.into()))
}

/// `Retry-After` as seconds; an HTTP date is not read.
fn retry_after_of(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let value = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    parse_retry_after(value).map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_build_failure_is_not_retryable() {
        let e = build_error(&"no TLS backend");
        assert_eq!(e.kind, ErrorKind::Network);
        assert!(!e.retryable);
        assert!(e.message.contains("no TLS backend"), "{e}");
    }
}
