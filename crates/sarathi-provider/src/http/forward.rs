// SPDX-License-Identifier: Apache-2.0
//! `forward_messages`: an Anthropic request sent as given, and its answer handed back as received.

use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use futures::{Stream, StreamExt};

use crate::http::client::{Client, check_redirect};
use crate::http::error::{Error, ErrorKind};
use crate::http::native::native_url;
use crate::wire::native::{API_VERSION, Endpoint};
use crate::wire::passthrough::ForwardHeaders;
use crate::wire::sse::SseParser;

/// A provider's answer as received, whatever its status.
#[derive(Debug)]
#[non_exhaustive]
pub struct RawResponse {
    /// The HTTP status. A provider's error is an answer here, not an [`Error`].
    pub status: u16,
    /// `content-type`, `retry-after` and `request-id`, where the provider sent them.
    pub headers: ForwardHeaders,
    /// The body.
    pub body: RawBody,
}

/// The bytes of a [`RawResponse`] as they arrive. After an error it ends.
pub struct RawBody(Pin<Box<dyn Stream<Item = Result<Bytes, Error>> + Send>>);

impl Stream for RawBody {
    type Item = Result<Bytes, Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.as_mut().poll_next(cx)
    }
}

impl fmt::Debug for RawBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RawBody")
    }
}

impl Client {
    /// Sends `body` to the Messages API byte for byte, with this client's key, and returns the answer unread: status,
    /// body and stream events are the provider's own. Of `headers` only `anthropic_version` (by default the version
    /// this crate speaks) and `anthropic_beta` are sent. [`replace_model`](crate::wire::passthrough::replace_model)
    /// sets the model first. The client's timeout applies to the wait for the answer's headers, then to each wait for
    /// more of its body.
    ///
    /// A successful event stream must end with a `message_stop` or an `error` event. One that closes before that gives
    /// all its bytes, then a retryable [`ErrorKind::Network`] error.
    ///
    /// # Errors
    /// The target is not Anthropic or a gateway, a header value is not valid, the call got no answer, or the answer is
    /// a redirect. A provider's error status is not an error: it is [`RawResponse::status`].
    pub async fn forward_messages(
        &self,
        body: Vec<u8>,
        headers: &ForwardHeaders,
    ) -> Result<RawResponse, Error> {
        self.forward_inner(body, headers)
            .await
            .map_err(|e| self.scrub(e))
    }

    async fn forward_inner(
        &self,
        body: Vec<u8>,
        headers: &ForwardHeaders,
    ) -> Result<RawResponse, Error> {
        let url = native_url(&self.target, Endpoint::Messages)?;
        let version = headers.anthropic_version.as_deref().unwrap_or(API_VERSION);
        let mut request = self
            .http
            .post(url)
            .header("content-type", "application/json")
            .header("anthropic-version", version)
            .body(body);
        if let Some(beta) = &headers.anthropic_beta {
            request = request.header("anthropic-beta", beta);
        }
        let key = self.target.key();
        if !key.is_empty() {
            request = request.header("x-api-key", key);
        }
        let resp = match tokio::time::timeout(self.timeout, request.send()).await {
            Ok(resp) => resp.map_err(Error::from_reqwest)?,
            Err(_) => return Err(Error::new(ErrorKind::Timeout, "the request timed out")),
        };
        let status = resp.status().as_u16();
        check_redirect(status)?;
        let received = ForwardHeaders::pick(
            resp.headers()
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_bytes())),
        );
        // Only the outbound ones, should a provider ever send the others back.
        let headers = ForwardHeaders {
            anthropic_version: None,
            anthropic_beta: None,
            ..received
        };
        let key = key.to_string();
        let idle = self.timeout;
        let mut events =
            ((200..300).contains(&status) && headers.is_event_stream()).then(SseParser::new);
        let body = async_stream::stream! {
            let mut chunks = Box::pin(resp.bytes_stream());
            let mut ended = false;
            loop {
                let e = match tokio::time::timeout(idle, chunks.next()).await {
                    Ok(Some(Ok(chunk))) => {
                        if let Some(events) = &mut events {
                            ended |= events.feed(&chunk).iter().any(|e| {
                                matches!(e.event.as_deref(), Some("message_stop" | "error"))
                            });
                        }
                        yield Ok(chunk);
                        continue;
                    }
                    Ok(Some(Err(e))) => Error::from_reqwest(e),
                    // After an event too long to read, the end cannot be told: no error then.
                    Ok(None) if events.as_ref().is_some_and(|p| !ended && !p.overflowed()) => {
                        Error::new(ErrorKind::Network, "the stream ended before its end event")
                    }
                    Ok(None) => return,
                    Err(_) => Error::new(ErrorKind::Timeout, "the stream went quiet"),
                };
                yield Err(e.scrubbed(Some(&key)));
                return;
            }
        };
        Ok(RawResponse {
            status,
            headers,
            body: RawBody(Box::pin(body)),
        })
    }
}
