// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
use serde::{Deserialize, Serialize};

pub use crate::wire::embeddings::EmbeddingsRequest;
use crate::wire::error::TranslateError;

/// Who a message is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Role {
    /// Instructions to the model.
    System,
    /// The person or host.
    User,
    /// The model.
    Assistant,
    /// A tool's result.
    Tool,
}

/// Where an image comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ImageSource {
    /// An http(s) URL, passed on as is.
    Url(String),
    /// `data:<media_type>;base64,<data>`, split.
    Base64 {
        /// The image media type.
        media_type: String,
        /// The base64 data.
        data: String,
    },
}

/// One part of a message's content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Part {
    /// Text.
    Text(String),
    /// An image.
    Image(ImageSource),
}

/// A tool call the model made.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// The provider's call id.
    pub id: String,
    /// The tool's name.
    pub name: String,
    /// The arguments as the JSON text the model produced.
    pub arguments: String,
}

impl ToolCall {
    /// The model's call `id` of the tool `name` with `arguments` (JSON text).
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: arguments.into(),
        }
    }
}

/// A tool the model may call.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    /// The name the model calls it by.
    pub name: String,
    /// What the tool does, for the model.
    pub description: Option<String>,
    /// JSON Schema of the arguments; `{"type":"object"}` when not given.
    pub parameters: serde_json::Value,
    /// OpenAI's `function.strict` (schema-enforced arguments). Only the
    /// OpenAI format sends it; Anthropic has no such setting and ignores it.
    #[serde(default)]
    pub strict: Option<bool>,
    /// A freeform (Codex `custom`) tool: its input is one text, not a JSON
    /// object. Every provider is given it as a function with one string
    /// parameter, `input`.
    #[serde(default)]
    pub freeform: bool,
}

impl Tool {
    /// The tool `name` whose input follows the JSON Schema `parameters`, with no description.
    pub fn new(name: impl Into<String>, parameters: serde_json::Value) -> Self {
        Tool {
            name: name.into(),
            description: None,
            parameters,
            strict: None,
            freeform: false,
        }
    }

    /// Sets the description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets [`strict`](Self::strict).
    #[must_use]
    pub fn with_strict(mut self, strict: bool) -> Self {
        self.strict = Some(strict);
        self
    }

    /// Sets [`freeform`](Self::freeform).
    #[must_use]
    pub fn with_freeform(mut self, freeform: bool) -> Self {
        self.freeform = freeform;
        self
    }

    /// The parameter schema of a freeform tool.
    pub fn freeform_parameters() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {"input": {"type": "string"}},
            "required": ["input"],
        })
    }

    /// The JSON Schema the provider is given: the tool's own, or the one
    /// string parameter of a freeform tool.
    pub fn wire_parameters(&self) -> std::borrow::Cow<'_, serde_json::Value> {
        if self.freeform {
            std::borrow::Cow::Owned(Self::freeform_parameters())
        } else {
            std::borrow::Cow::Borrowed(&self.parameters)
        }
    }
}

/// How the model must choose among the tools.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ToolChoice {
    /// The model decides.
    Auto,
    /// No tool may be called.
    None,
    /// Some tool must be called.
    Required,
    /// This tool must be called.
    Tool(String),
}

/// One message of a conversation.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// Who it is from.
    pub role: Role,
    /// May be empty for an assistant message with tool calls.
    pub content: Vec<Part>,
    /// An optional participant name.
    pub name: Option<String>,
    /// Assistant only.
    pub tool_calls: Vec<ToolCall>,
    /// `Role::Tool` only, required there.
    pub tool_call_id: Option<String>,
}

impl Message {
    /// A message of `role` with `content`.
    pub fn new(role: Role, content: Vec<Part>) -> Self {
        Message {
            role,
            content,
            name: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// Sets [`name`](Self::name).
    #[must_use]
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets the calls an assistant message makes.
    #[must_use]
    pub fn with_tool_calls(mut self, tool_calls: Vec<ToolCall>) -> Self {
        self.tool_calls = tool_calls;
        self
    }

    /// Sets the call a tool message answers.
    #[must_use]
    pub fn with_tool_call_id(mut self, tool_call_id: impl Into<String>) -> Self {
        self.tool_call_id = Some(tool_call_id.into());
        self
    }

    /// One text part, no tools.
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Message {
            role,
            content: vec![Part::Text(text.into())],
            name: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// Concatenation of the text parts.
    pub fn joined_text(&self) -> String {
        let mut out = String::new();
        for p in &self.content {
            if let Part::Text(t) = p {
                out.push_str(t);
            }
        }
        out
    }

    /// Whether any part is an image.
    pub fn has_images(&self) -> bool {
        self.content.iter().any(|p| matches!(p, Part::Image(_)))
    }
}

/// The image media types every provider accepts.
pub const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

/// The alphabet and the length: standard or URL-safe (not both), with `=`
/// padding (at most two) at the very end; a length of 1 mod 4 is impossible
/// and padded data is a multiple of 4.
fn valid_base64(data: &str) -> bool {
    let body = data.trim_end_matches('=');
    let padding = data.len() - body.len();
    if body.is_empty() || padding > 2 {
        return false;
    }
    // One character is never a whole byte; padded data fills its last group.
    if data.len() % 4 == 1 || (padding > 0 && !data.len().is_multiple_of(4)) {
        return false;
    }
    let std = body.bytes().any(|b| matches!(b, b'+' | b'/'));
    let url = body.bytes().any(|b| matches!(b, b'-' | b'_'));
    !(std && url)
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_'))
}

/// Checks the media type and the alphabet of base64 image data.
pub(crate) fn base64_source(media_type: &str, data: &str) -> Result<ImageSource, TranslateError> {
    if !IMAGE_TYPES.contains(&media_type) {
        return Err(TranslateError::InvalidRequest(format!(
            "image type '{media_type}' is not supported; use one of {}",
            IMAGE_TYPES.join(", ")
        )));
    }
    let valid = valid_base64(data);
    if !valid {
        return Err(TranslateError::InvalidRequest(
            "image data is not valid base64".to_string(),
        ));
    }
    Ok(ImageSource::Base64 {
        media_type: media_type.to_string(),
        data: data.to_string(),
    })
}

/// Parses `data:<type>;base64,<data>` or an http(s) URL.
pub fn image_source(url: &str) -> Result<ImageSource, TranslateError> {
    let bad = |m: &str| TranslateError::InvalidRequest(m.to_string());
    if let Some(rest) = url.strip_prefix("data:") {
        let (meta, data) = rest
            .split_once(',')
            .ok_or_else(|| bad("image data URL must be base64 encoded"))?;
        let media_type = meta
            .strip_suffix(";base64")
            .ok_or_else(|| bad("image data URL must be base64 encoded"))?;
        return base64_source(media_type, data);
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        return Ok(ImageSource::Url(url.to_string()));
    }
    Err(bad("image url must be an http(s) URL or a base64 data URL"))
}

/// A provider-neutral chat request.
///
/// More fields may be added, so other crates start from [`ChatRequest::new`] and set fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChatRequest {
    /// The model to call.
    pub model: String,
    /// The conversation, in order.
    pub messages: Vec<Message>,
    /// The most tokens the answer may hold.
    pub max_tokens: Option<u32>,
    /// Sampling temperature.
    pub temperature: Option<f32>,
    /// Nucleus sampling probability.
    pub top_p: Option<f32>,
    /// Sequences that end the answer.
    pub stop: Option<Vec<String>>,
    /// Whether the answer is streamed.
    pub stream: bool,
    /// Tools the model may call.
    pub tools: Vec<Tool>,
    /// How the model must choose among the tools.
    pub tool_choice: Option<ToolChoice>,
    /// Whether several tool calls may come in one answer.
    pub parallel_tool_calls: Option<bool>,
    /// How the answer text must be shaped (structured outputs).
    #[serde(default)]
    pub response_format: Option<ResponseFormat>,
    /// OpenAI's `reasoning_effort` (`none` .. `max`). OpenAI's two
    /// formats and Azure can express it; the Anthropic and Gemini paths refuse a call that sets it.
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// Names of what translation left out of the caller's request (fields,
    /// tools, content blocks), for the call's log row. Empty for a request
    /// that was taken whole. Forms: `context_management`, `cache_control`,
    /// `tools[2]:web_search_20250305`, `messages[1].content[0]:thinking`.
    #[serde(default)]
    pub dropped: Vec<String>,
}

impl ChatRequest {
    /// A request for `model` with `messages`; everything else is left to the provider's defaults.
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            messages,
            ..Self::default()
        }
    }
}

/// OpenAI's `response_format`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ResponseFormat {
    /// Plain text.
    Text,
    /// Any JSON object.
    JsonObject,
    /// JSON that matches `schema` (a full JSON Schema).
    JsonSchema {
        /// The schema's name.
        name: String,
        /// The JSON Schema.
        schema: serde_json::Value,
        /// OpenAI's `strict`; other providers cannot express it and ignore it.
        strict: Option<bool>,
        /// What the schema is for.
        description: Option<String>,
    },
}

/// `input_tokens` is the uncached input (Anthropic's meaning); tokens read
/// from or written to a prompt cache are counted apart.
///
/// `None` means the provider did not report the count; `Some(0)` means it reported zero.
/// Serialized, a count that was not reported is `null`.
/// A provider that does not report cache counts has them in `input_tokens`.
///
/// More counts may be added, so other crates start from `Usage::default()` and set fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Usage {
    /// Input tokens not read from or written to a cache.
    #[serde(default)]
    pub input_tokens: Option<u32>,
    /// Output tokens, reasoning included.
    #[serde(default)]
    pub output_tokens: Option<u32>,
    /// Input tokens read from a prompt cache.
    #[serde(default)]
    pub cache_read_input_tokens: Option<u32>,
    /// Input tokens written to a prompt cache.
    #[serde(default)]
    pub cache_write_input_tokens: Option<u32>,
    /// The part of `output_tokens` spent on reasoning; never added to it.
    #[serde(default)]
    pub reasoning_tokens: Option<u32>,
}

impl Usage {
    /// Every token the call sent in, cached or not: what limits, budgets
    /// and counters see as input volume. `None` if `input_tokens` was not
    /// reported; an unreported cache count adds nothing.
    pub fn input_volume(&self) -> Option<u64> {
        let cache = |n: Option<u32>| n.map_or(0, u64::from);
        Some(
            u64::from(self.input_tokens?)
                + cache(self.cache_read_input_tokens)
                + cache(self.cache_write_input_tokens),
        )
    }

    /// Input volume plus output. `None` if either was not reported.
    pub fn total_volume(&self) -> Option<u64> {
        Some(self.input_volume()? + u64::from(self.output_tokens?))
    }

    /// This usage, or `None` if it holds no count.
    pub(crate) fn reported(self) -> Option<Self> {
        (self != Self::default()).then_some(self)
    }
}

/// Why the answer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FinishReason {
    /// The model finished, or hit a stop sequence.
    Stop,
    /// The token limit was reached.
    Length,
    /// The model called tools.
    ToolCalls,
    /// A provider filter cut the answer.
    ContentFilter,
}

impl FinishReason {
    /// The reason's OpenAI name (`stop`, `length`, `tool_calls`, `content_filter`).
    pub fn as_openai(self) -> &'static str {
        match self {
            FinishReason::Stop => "stop",
            FinishReason::Length => "length",
            FinishReason::ToolCalls => "tool_calls",
            FinishReason::ContentFilter => "content_filter",
        }
    }
}

/// A provider-neutral chat answer.
///
/// More fields may be added, so other crates start from [`ChatResponse::new`] and set fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChatResponse {
    /// The provider's answer id.
    pub id: String,
    /// The model that answered.
    pub model: String,
    /// The answer text.
    pub content: String,
    /// Tool calls, in order.
    pub tool_calls: Vec<ToolCall>,
    /// Why the answer ended, if the provider said.
    pub finish_reason: Option<FinishReason>,
    /// Token counts, if the provider gave them.
    pub usage: Option<Usage>,
}

impl ChatResponse {
    /// `model`'s answer with the text and tool calls of `message`; no id, finish reason or usage.
    pub fn new(model: impl Into<String>, message: Message) -> Self {
        Self {
            id: String::new(),
            model: model.into(),
            content: message.joined_text(),
            tool_calls: message.tool_calls,
            finish_reason: None,
            usage: None,
        }
    }
}

/// One decoded event of a streamed answer.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum StreamEvent {
    /// More answer text.
    Delta {
        /// The text.
        text: String,
    },
    /// A tool call begins. `index` counts tool calls of this answer from 0.
    ToolCallStart {
        /// The call's index.
        index: u32,
        /// The provider's call id.
        id: String,
        /// The tool's name.
        name: String,
    },
    /// More argument text for the call at `index`.
    ToolCallDelta {
        /// The call's index.
        index: u32,
        /// The argument text.
        arguments: String,
    },
    /// The answer ended.
    Done {
        /// Why, if the provider said.
        finish_reason: Option<FinishReason>,
        /// Token counts, if the provider gave them.
        usage: Option<Usage>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_source_parses_both_forms() {
        assert_eq!(
            image_source("https://x.test/a.png").unwrap(),
            ImageSource::Url("https://x.test/a.png".into())
        );
        assert_eq!(
            image_source("http://x.test/a.png").unwrap(),
            ImageSource::Url("http://x.test/a.png".into())
        );
        assert_eq!(
            image_source("data:image/png;base64,QUJD").unwrap(),
            ImageSource::Base64 {
                media_type: "image/png".into(),
                data: "QUJD".into()
            }
        );
        assert!(image_source("ftp://x/a.png").is_err());
        assert!(image_source("data:image/svg+xml;base64,QQ==").is_err());
    }

    #[test]
    fn base64_padding_and_alphabet_are_checked() {
        for ok in ["QUJD", "QQ==", "QUI=", "QQ", "QUI", "a-b_", "a+b/"] {
            assert!(
                image_source(&format!("data:image/png;base64,{ok}")).is_ok(),
                "{ok}"
            );
        }
        for bad in [
            "=QUJD", "QU=JD", "QQ===", "=", "a+b_", "a-b/", "QUJDx", "Q", "QUJDx=", "QQ=", "QUJ=Q",
        ] {
            assert!(
                image_source(&format!("data:image/png;base64,{bad}")).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn volumes_need_the_counts_they_are_made_of() {
        let mut u = Usage::default();
        assert_eq!((u.input_volume(), u.total_volume()), (None, None));
        u.cache_read_input_tokens = Some(100);
        assert_eq!(u.input_volume(), None);
        u.input_tokens = Some(u32::MAX);
        assert_eq!(u.input_volume(), Some(u64::from(u32::MAX) + 100));
        assert_eq!(u.total_volume(), None);
        u.cache_write_input_tokens = Some(20);
        u.output_tokens = Some(5);
        // Reasoning is part of the output.
        u.reasoning_tokens = Some(4);
        assert_eq!(u.total_volume(), Some(u64::from(u32::MAX) + 125));
    }

    #[test]
    fn a_usage_of_zeros_is_reported_and_an_empty_one_is_not() {
        assert_eq!(Usage::default().reported(), None);
        let zero = Usage {
            output_tokens: Some(0),
            ..Default::default()
        };
        assert_eq!(zero.reported(), Some(zero));
    }

    #[test]
    fn a_new_response_takes_text_and_tool_calls_from_the_message() {
        let call = ToolCall {
            id: "t1".into(),
            name: "f".into(),
            arguments: "{}".into(),
        };
        let mut m = Message::text(Role::Assistant, "hi");
        m.tool_calls.push(call.clone());
        let r = ChatResponse::new("m", m);
        assert_eq!((r.model.as_str(), r.content.as_str()), ("m", "hi"));
        assert_eq!(r.tool_calls, [call]);
        assert_eq!((r.id.as_str(), r.finish_reason, r.usage), ("", None, None));
    }

    #[test]
    fn joined_text_skips_images() {
        let m = Message {
            role: Role::User,
            content: vec![
                Part::Text("a".into()),
                Part::Image(ImageSource::Url("https://x/y.png".into())),
                Part::Text("b".into()),
            ],
            name: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
        };
        assert_eq!(m.joined_text(), "ab");
        assert!(m.has_images());
        assert!(!Message::text(Role::User, "x").has_images());
    }
}
