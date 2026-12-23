// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! The formats a client can speak to a server built on this crate: OpenAI
//! Chat Completions, Anthropic Messages and OpenAI Responses.
//!
//! [`parse_request`] turns a request body into a [`ChatRequest`], and
//! [`write_response`] or a [`ResponseStream`] writes the answer in the format
//! of the client, whichever provider gave it. Nothing here does IO or reads
//! the clock.
//!
//! No setting is lost in silence: one that a [`ChatRequest`] cannot hold is
//! named in [`ChatRequest::dropped`], or refused when leaving it out would
//! change what the request means. A count the provider did not report is left
//! out of the answer and not written as 0.

mod anthropic;
mod openai;
mod responses;

use std::collections::HashSet;

use serde_json::{Map, Value};

use super::error::TranslateError;
use super::types::{ChatRequest, ChatResponse, StreamEvent};

/// The largest request body [`parse_request`] reads, in bytes. Nesting is
/// limited to 128 levels.
pub const MAX_REQUEST_BYTES: usize = 32 * 1024 * 1024;

/// The most text, call names, call ids and arguments of one streamed answer,
/// in bytes: some formats repeat all of it in their last event.
const MAX_STREAM_BYTES: usize = 32 * 1024 * 1024;

/// The most tool calls of one streamed answer.
const MAX_STREAM_CALLS: usize = 1024;

/// How much of a string sent by the client an error or a `dropped` entry
/// repeats, in characters.
const MAX_SHOWN: usize = 64;

/// The format a client speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ClientFormat {
    /// OpenAI Chat Completions.
    OpenAiChat,
    /// Anthropic Messages.
    Anthropic,
    /// OpenAI Responses, without stored responses or conversations.
    Responses,
}

/// What an answer needs beside the provider's: its id and time, and the
/// settings of the request that the format repeats.
#[derive(Debug, Clone)]
pub struct Reply {
    id: String,
    model: String,
    created: u64,
    echo: responses::Echo,
}

impl Reply {
    /// The reply to `request`. `id` names it, `created` is in Unix seconds.
    /// The answer names the model `request` names, so call this before a
    /// route changes it.
    #[must_use]
    pub fn new(request: &ChatRequest, id: impl Into<String>, created: u64) -> Self {
        Self {
            id: id.into(),
            model: request.model.clone(),
            created,
            echo: responses::Echo::of(request),
        }
    }
}

/// Reads a request body.
///
/// # Errors
/// `InvalidRequest` for a body that is too large, is not JSON or does not
/// have the shape of the format; `Unsupported` for a request whose meaning
/// cannot be kept.
pub fn parse_request(format: ClientFormat, body: &[u8]) -> Result<ChatRequest, TranslateError> {
    if body.len() > MAX_REQUEST_BYTES {
        return Err(invalid(&format!(
            "the request body is larger than {MAX_REQUEST_BYTES} bytes"
        )));
    }
    match format {
        ClientFormat::OpenAiChat => openai::parse_request(body),
        ClientFormat::Anthropic => anthropic::parse_request(body),
        ClientFormat::Responses => responses::parse_request(body),
    }
}

/// Writes a whole answer.
///
/// # Errors
/// `Malformed` when the answer cannot be written in the format: Anthropic
/// Messages needs the arguments of a tool call to be a JSON object.
pub fn write_response(
    format: ClientFormat,
    response: &ChatResponse,
    reply: &Reply,
) -> Result<Vec<u8>, TranslateError> {
    let v = match format {
        ClientFormat::OpenAiChat => openai::render_response(response, reply),
        ClientFormat::Anthropic => anthropic::render_response(response, reply)?,
        ClientFormat::Responses => responses::render_response(response, reply),
    };
    Ok(v.to_string().into_bytes())
}

/// Writes an error body for an answer with this HTTP status. `message` is
/// written as it is: the caller keeps secrets out of it.
#[must_use]
pub fn write_error(format: ClientFormat, status: u16, message: &str) -> Vec<u8> {
    let v = match format {
        ClientFormat::OpenAiChat | ClientFormat::Responses => openai::render_error(status, message),
        ClientFormat::Anthropic => anthropic::render_error(status, message),
    };
    v.to_string().into_bytes()
}

/// Writes a streamed answer as server-sent events.
///
/// Every stream ends well formed: with the end of the answer, or with an
/// error in the client's format when the provider's events fail, stop early
/// or come in an order that has no meaning. Nothing is written after that.
///
/// An answer of more than 32 MiB of text and tool calls, or of more than
/// 1,024 tool calls, ends with an error too, so the memory a stream takes
/// has a limit.
#[derive(Debug)]
pub struct ResponseStream {
    renderer: Renderer,
    /// The tool calls that were started, by index.
    calls: HashSet<u32>,
    /// The bytes of text and tool calls so far.
    bytes: usize,
    ended: bool,
}

#[derive(Debug)]
enum Renderer {
    OpenAiChat { reply: Reply, first: bool },
    Anthropic(anthropic::StreamRenderer),
    Responses(responses::StreamRenderer),
}

impl ResponseStream {
    /// A stream that has written nothing yet.
    #[must_use]
    pub fn new(format: ClientFormat, reply: Reply) -> Self {
        let renderer = match format {
            ClientFormat::OpenAiChat => Renderer::OpenAiChat { reply, first: true },
            ClientFormat::Anthropic => Renderer::Anthropic(anthropic::StreamRenderer::new(&reply)),
            ClientFormat::Responses => Renderer::Responses(responses::StreamRenderer::new(reply)),
        };
        Self {
            renderer,
            calls: HashSet::new(),
            bytes: 0,
            ended: false,
        }
    }

    /// The bytes to send for one event; may be empty.
    #[must_use]
    pub fn push(&mut self, event: &StreamEvent) -> Vec<u8> {
        if self.ended {
            return Vec::new();
        }
        let in_order = match event {
            StreamEvent::ToolCallStart { index, .. } => self.calls.insert(*index),
            StreamEvent::ToolCallDelta { index, .. } => self.calls.contains(index),
            StreamEvent::Delta { .. } => true,
            StreamEvent::Done { .. } => {
                self.ended = true;
                true
            }
        };
        if !in_order {
            return self.fail("the provider sent the parts of a tool call in the wrong order");
        }
        self.bytes = self.bytes.saturating_add(match event {
            StreamEvent::Delta { text } => text.len(),
            StreamEvent::ToolCallStart { id, name, .. } => id.len() + name.len(),
            StreamEvent::ToolCallDelta { arguments, .. } => arguments.len(),
            StreamEvent::Done { .. } => 0,
        });
        if self.bytes > MAX_STREAM_BYTES || self.calls.len() > MAX_STREAM_CALLS {
            return self.fail("the provider's answer is too large");
        }
        match &mut self.renderer {
            Renderer::OpenAiChat { reply, first } => {
                openai::render_event(event, reply, std::mem::take(first))
            }
            Renderer::Anthropic(r) => r.render(event),
            Renderer::Responses(r) => r.render(event),
        }
        .into_bytes()
    }

    /// Ends the stream with an error; empty when it has already ended.
    /// `message` is written as it is: the caller keeps secrets out of it.
    #[must_use]
    pub fn fail(&mut self, message: &str) -> Vec<u8> {
        if std::mem::replace(&mut self.ended, true) {
            return Vec::new();
        }
        match &mut self.renderer {
            Renderer::OpenAiChat { .. } => openai::render_stream_error(message),
            Renderer::Anthropic(_) => anthropic::render_stream_error(message),
            Renderer::Responses(r) => r.error(message),
        }
        .into_bytes()
    }

    /// Call it when the provider's events are over: an answer that did not
    /// reach its end gets an error, any other nothing.
    #[must_use]
    pub fn finish(&mut self) -> Vec<u8> {
        self.fail("the provider's answer stopped before its end")
    }
}

pub(super) fn invalid(message: &str) -> TranslateError {
    TranslateError::InvalidRequest(message.to_string())
}

pub(super) fn unsupported_field(field: &str) -> TranslateError {
    TranslateError::Unsupported(format!("field '{}' is not supported yet", shown(field)))
}

/// Refuses the first field that is set and not in `allowed`.
pub(super) fn reject_unknown(
    fields: &Map<String, Value>,
    allowed: &[&str],
) -> Result<(), TranslateError> {
    match fields
        .iter()
        .find(|(k, v)| !v.is_null() && !allowed.contains(&k.as_str()))
    {
        Some((k, _)) => Err(unsupported_field(k)),
        None => Ok(()),
    }
}

/// Names those of the fields `names` that are set, with `prefix` in front.
pub(super) fn note_ignored(
    fields: &Map<String, Value>,
    names: &[&str],
    prefix: &str,
    dropped: &mut Vec<String>,
) {
    for name in names {
        if fields.get(*name).is_some_and(|v| !v.is_null()) {
            dropped.push(format!("{prefix}{name}"));
        }
    }
}

/// A string of the client as an error or a `dropped` entry repeats it: short,
/// and without control characters.
fn shown(text: &str) -> String {
    let mut out = String::new();
    for (n, c) in text.chars().enumerate() {
        if n == MAX_SHOWN {
            out.push('…');
            break;
        }
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// Where a body is not JSON or has a field of the wrong type. It repeats
/// nothing of the body, which serde's own message can.
pub(super) fn json_error(e: &serde_json::Error) -> TranslateError {
    let what = if e.is_data() {
        "a field of the request body is missing or has the wrong type"
    } else {
        "the request body is not valid JSON"
    };
    invalid(&format!(
        "{what} (line {}, column {})",
        e.line(),
        e.column()
    ))
}
