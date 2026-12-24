// SPDX-License-Identifier: Apache-2.0
//! An Anthropic client in front of an Anthropic provider: the request and the answer keep their bytes.
//!
//! [`replace_model`] changes the value of the top-level `model` and nothing else, [`ForwardHeaders`] is the fixed
//! list of headers that cross, and [`UsageReader`] reads the token counts from a copy of the answer.

use std::borrow::Cow;
use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::wire::error::TranslateError;
use crate::wire::ingress::{MAX_REQUEST_BYTES, invalid, json_error};
use crate::wire::provider::saturate;
use crate::wire::sse::{SseEvent, SseParser};
use crate::wire::types::Usage;

/// The most of an answer that [`UsageReader`] holds: one JSON body, or one event of a stream.
const MAX_USAGE_BYTES: usize = 32 * 1024 * 1024;

/// The top-level `model` values of a JSON object, in order. A key spelled with escapes counts too.
struct Models<'a>(Vec<&'a RawValue>);

impl<'de> Deserialize<'de> for Models<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Keys;
        impl<'de> Visitor<'de> for Keys {
            type Value = Models<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Models<'de>, A::Error> {
                let mut found = Vec::new();
                while let Some(Key(key)) = map.next_key()? {
                    if key == "model" {
                        found.push(map.next_value()?);
                    } else {
                        map.next_value::<&RawValue>()?;
                    }
                }
                Ok(Models(found))
            }
        }
        d.deserialize_map(Keys)
    }
}

/// An object key, borrowed unless it has escapes.
#[derive(Deserialize)]
struct Key<'a>(#[serde(borrow)] Cow<'a, str>);

/// `body` with the value of its top-level `model` replaced by `model`; every other byte stays.
///
/// # Errors
/// [`TranslateError::InvalidRequest`] when the body is over [`MAX_REQUEST_BYTES`], is not a JSON object, or has no
/// top-level `model`, more than one, or one that is not a string.
pub fn replace_model(body: &[u8], model: &str) -> Result<Vec<u8>, TranslateError> {
    if body.len() > MAX_REQUEST_BYTES {
        return Err(invalid(&format!(
            "the request body is larger than {MAX_REQUEST_BYTES} bytes"
        )));
    }
    let Models(found) = serde_json::from_slice(body).map_err(|e| json_error(&e))?;
    let old = match found.as_slice() {
        [one] => one.get(),
        [] => return Err(invalid("the request has no `model`")),
        _ => return Err(invalid("the request has more than one `model`")),
    };
    if !old.starts_with('"') {
        return Err(invalid("`model` must be a string"));
    }
    // `old` is borrowed from `body`, so its address gives its place there.
    let start = (old.as_ptr() as usize).wrapping_sub(body.as_ptr() as usize);
    let (Some(before), Some(after)) = (body.get(..start), body.get(start + old.len()..)) else {
        return Err(invalid("`model` could not be located"));
    };
    let new = Value::from(model).to_string();
    let mut out = Vec::with_capacity(before.len() + new.len() + after.len());
    out.extend_from_slice(before);
    out.extend_from_slice(new.as_bytes());
    out.extend_from_slice(after);
    Ok(out)
}

/// The headers that cross a pass-through, and no others: a client's key or cookie never reaches the provider.
///
/// On the way in [`Client::forward_messages`](crate::Client::forward_messages) sends `anthropic_version` and
/// `anthropic_beta`; on the way out an answer fills `content_type`, `retry_after` and `request_id`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ForwardHeaders {
    /// `anthropic-version`, from the client.
    pub anthropic_version: Option<String>,
    /// `anthropic-beta`, from the client; several header lines are joined with commas.
    pub anthropic_beta: Option<String>,
    /// `content-type`, from the provider. It tells an event stream from JSON.
    pub content_type: Option<String>,
    /// `retry-after`, from the provider.
    pub retry_after: Option<String>,
    /// `request-id`, from the provider.
    pub request_id: Option<String>,
}

impl ForwardHeaders {
    /// Picks the listed headers out of `(name, value)` pairs, whatever the case of the names. A value that is not
    /// printable ASCII is left out. All `anthropic-beta` lines are joined; of the others the first counts.
    pub fn pick<'a>(headers: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Self {
        let mut out = Self::default();
        for (name, value) in headers {
            let Some(value) = printable(value) else {
                continue;
            };
            let name = name.to_ascii_lowercase();
            if name == "anthropic-beta" {
                match &mut out.anthropic_beta {
                    Some(all) => {
                        all.push(',');
                        all.push_str(value);
                    }
                    none => *none = Some(value.to_string()),
                }
                continue;
            }
            let slot = match name.as_str() {
                "anthropic-version" => &mut out.anthropic_version,
                "content-type" => &mut out.content_type,
                "retry-after" => &mut out.retry_after,
                "request-id" => &mut out.request_id,
                _ => continue,
            };
            slot.get_or_insert_with(|| value.to_string());
        }
        out
    }

    /// The headers that are set, with their names on the wire.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("anthropic-version", &self.anthropic_version),
            ("anthropic-beta", &self.anthropic_beta),
            ("content-type", &self.content_type),
            ("retry-after", &self.retry_after),
            ("request-id", &self.request_id),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value.as_deref()?)))
    }

    /// Whether the headers announce an event stream.
    pub fn is_event_stream(&self) -> bool {
        self.content_type.as_deref().is_some_and(|t| {
            let kind = t.split(';').next().unwrap_or_default();
            kind.trim().eq_ignore_ascii_case("text/event-stream")
        })
    }
}

fn printable(value: &[u8]) -> Option<&str> {
    let ok = value.iter().all(|b| matches!(b, b' '..=b'~'));
    if ok {
        std::str::from_utf8(value).ok()
    } else {
        None
    }
}

/// Reads the token counts of an answer that is passed through, from a copy of its bytes. It never fails: what it
/// cannot read is not reported.
#[derive(Debug)]
pub struct UsageReader(Reader);

enum Reader {
    /// One JSON body; `None` once it is over the limit.
    Json(Option<Vec<u8>>),
    Stream {
        parser: SseParser,
        /// `message_start.message.usage`.
        start: Option<Counts>,
        /// The last `message_delta.usage`.
        delta: Option<Counts>,
    },
}

/// Without the body, which holds what the model wrote.
impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reader::Json(body) => f
                .debug_struct("Json")
                .field("bytes", &body.as_ref().map(Vec::len))
                .finish(),
            Reader::Stream { start, delta, .. } => f
                .debug_struct("Stream")
                .field("start", start)
                .field("delta", delta)
                .finish_non_exhaustive(),
        }
    }
}

impl UsageReader {
    /// A reader for the answer that `headers` belong to: an event stream or one JSON body.
    pub fn new(headers: &ForwardHeaders) -> Self {
        Self(if headers.is_event_stream() {
            Reader::Stream {
                parser: SseParser::with_max_event_bytes(MAX_USAGE_BYTES),
                start: None,
                delta: None,
            }
        } else {
            Reader::Json(Some(Vec::new()))
        })
    }

    /// The next bytes of the answer, cut anywhere.
    pub fn feed(&mut self, chunk: &[u8]) {
        match &mut self.0 {
            Reader::Json(body) => {
                if let Some(held) = body {
                    if held.len().saturating_add(chunk.len()) > MAX_USAGE_BYTES {
                        *body = None;
                    } else {
                        held.extend_from_slice(chunk);
                    }
                }
            }
            Reader::Stream {
                parser,
                start,
                delta,
            } => {
                for event in parser.feed(chunk) {
                    match read_event(&event) {
                        Some(Event::Start(c)) => *start = Some(c),
                        Some(Event::Delta(c)) => *delta = Some(c),
                        None => {}
                    }
                }
            }
        }
    }

    /// The counts, or `None` when the answer reported none. A count the answer left out stays `None`. A stream that
    /// was cut before its last counts has no output count, because the first event only holds a provisional one.
    pub fn finish(self) -> Option<Usage> {
        let counts = match self.0 {
            Reader::Json(body) => {
                let body: Body = serde_json::from_slice(&body?).ok()?;
                Counts::read(&body.usage?)
            }
            Reader::Stream { start, delta, .. } => {
                let mut c = delta.unwrap_or_default();
                if let Some(start) = start {
                    c.input = c.input.or(start.input);
                    c.cache_read = c.cache_read.or(start.cache_read);
                    c.cache_write = c.cache_write.or(start.cache_write);
                }
                c
            }
        };
        let usage = counts.usage();
        (usage != Usage::default()).then_some(usage)
    }
}

/// The part of an answer, or of a `message_start` event's message, that holds the counts.
#[derive(Deserialize)]
struct Body {
    #[serde(default)]
    usage: Option<Value>,
}

enum Event {
    Start(Counts),
    Delta(Counts),
}

fn read_event(event: &SseEvent) -> Option<Event> {
    #[derive(Deserialize)]
    struct Data {
        #[serde(rename = "type")]
        kind: String,
        #[serde(default)]
        message: Option<Body>,
        #[serde(default)]
        usage: Option<Value>,
    }
    // Most events are content; their name says so without parsing them.
    if let Some(name) = event.event.as_deref()
        && !matches!(name, "message_start" | "message_delta")
    {
        return None;
    }
    let data: Data = serde_json::from_str(&event.data).ok()?;
    match data.kind.as_str() {
        "message_start" => Some(Event::Start(Counts::read(&data.message?.usage?))),
        "message_delta" => Some(Event::Delta(Counts::read(&data.usage?))),
        _ => None,
    }
}

/// Anthropic's counts, each as reported.
#[derive(Debug, Default, Clone)]
struct Counts {
    input: Option<u64>,
    output: Option<u64>,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
}

impl Counts {
    /// The counts at the top of `usage` plus those of each compaction in `usage.iterations`, which the top leaves
    /// out. The other iterations are already in the top's.
    fn read(usage: &Value) -> Self {
        let mut sum = Self::flat(usage);
        let iterations = usage.get("iterations").and_then(Value::as_array);
        for it in iterations.into_iter().flatten() {
            if it.get("type").and_then(Value::as_str) != Some("compaction") {
                continue;
            }
            let it = Self::flat(it);
            // A total with a part missing is not a total.
            let both = |a: Option<u64>, b: Option<u64>| Some(a?.saturating_add(b?));
            sum.input = both(sum.input, it.input);
            sum.output = both(sum.output, it.output);
            // The cache counts are left out where nothing was cached.
            let either = |a: Option<u64>, b: Option<u64>| match (a, b) {
                (None, None) => None,
                _ => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
            };
            sum.cache_read = either(sum.cache_read, it.cache_read);
            sum.cache_write = either(sum.cache_write, it.cache_write);
        }
        sum
    }

    fn flat(v: &Value) -> Self {
        let count = |name: &str| v.get(name).and_then(Value::as_u64);
        Self {
            input: count("input_tokens"),
            output: count("output_tokens"),
            cache_read: count("cache_read_input_tokens"),
            cache_write: count("cache_creation_input_tokens"),
        }
    }

    fn usage(&self) -> Usage {
        Usage {
            input_tokens: self.input.map(saturate),
            output_tokens: self.output.map(saturate),
            cache_read_input_tokens: self.cache_read.map(saturate),
            cache_write_input_tokens: self.cache_write.map(saturate),
            reasoning_tokens: None,
        }
    }
}
