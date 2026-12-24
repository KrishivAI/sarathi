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

/// The longest line start [`EndWatch`] keeps: longer than any line it looks for.
const LINE_START_BYTES: usize = 32;

/// Finds the event that ends an Anthropic stream (`message_stop` or `error`). It keeps only the start of
/// the current line, so an event may have any size.
#[derive(Default)]
struct EndWatch {
    /// The first bytes of the current line, one more than [`LINE_START_BYTES`] at most.
    line: Vec<u8>,
    /// The last byte was a `\r`: a `\n` after it belongs to the same line ending.
    after_cr: bool,
    /// The current event is named as an end event.
    named_end: bool,
    /// An end event is complete.
    ended: bool,
}

impl EndWatch {
    fn feed(&mut self, chunk: &[u8]) {
        for &byte in chunk {
            let same_ending = byte == b'\n' && self.after_cr;
            self.after_cr = byte == b'\r';
            if same_ending {
                continue;
            }
            if !matches!(byte, b'\n' | b'\r') {
                if self.line.len() <= LINE_START_BYTES {
                    self.line.push(byte);
                }
                continue;
            }
            if self.line.is_empty() {
                self.ended |= self.named_end;
                self.named_end = false;
            } else if let Some(name) = self.line.strip_prefix(b"event:") {
                let name = name.strip_prefix(b" ").unwrap_or(name);
                self.named_end = matches!(name, b"message_stop" | b"error");
            }
            self.line.clear();
        }
    }
}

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
            ((200..300).contains(&status) && headers.is_event_stream()).then(EndWatch::default);
        let body = async_stream::stream! {
            let mut chunks = Box::pin(resp.bytes_stream());
            loop {
                let e = match tokio::time::timeout(idle, chunks.next()).await {
                    Ok(Some(Ok(chunk))) => {
                        if let Some(events) = &mut events {
                            events.feed(&chunk);
                        }
                        yield Ok(chunk);
                        continue;
                    }
                    Ok(Some(Err(e))) => Error::from_reqwest(e),
                    Ok(None) if events.as_ref().is_some_and(|e| !e.ended) => {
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

#[cfg(test)]
mod tests {
    use super::EndWatch;

    fn ended(parts: &[&[u8]]) -> bool {
        let mut watch = EndWatch::default();
        for part in parts {
            watch.feed(part);
        }
        watch.ended
    }

    #[test]
    fn an_end_event_is_found_wherever_the_stream_is_cut() {
        for name in ["message_stop", "error"] {
            for eol in ["\n", "\r\n", "\r"] {
                let whole = format!(
                    "event: ping{eol}data: {{}}{eol}{eol}event: {name}{eol}data: {{}}{eol}"
                );
                let stream = format!("{whole}{eol}");
                for cut in 0..stream.len() {
                    let (a, b) = stream.as_bytes().split_at(cut);
                    assert!(ended(&[a, b]), "{stream:?} cut at {cut}");
                }
                assert!(!ended(&[whole.as_bytes()]), "{whole:?} has no blank line");
            }
        }
    }

    #[test]
    fn other_events_are_not_an_end() {
        for stream in [
            "event: message_stopped\ndata: {}\n\n",
            "event: message_delta\ndata: event: message_stop\n\n",
            "event: message_stop\nevent: ping\ndata: {}\n\n",
            "event: message_stop_with_a_name_longer_than_the_line_start\n\n",
            ": event: error\n\n",
        ] {
            assert!(!ended(&[stream.as_bytes()]), "{stream:?}");
        }
    }
}
