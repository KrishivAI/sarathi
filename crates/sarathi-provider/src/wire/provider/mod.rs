// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Outbound side: turning a common request into a provider call and back.

mod anthropic;
#[cfg(feature = "server")]
mod azure;
#[cfg(feature = "server")]
mod gemini;
mod openai;
#[cfg(feature = "server")]
mod responses;

use std::fmt;

use serde_json::Value;

use crate::wire::error::TranslateError;
use crate::wire::sse::SseParser;
use crate::wire::types::{ChatRequest, ChatResponse, FinishReason, StreamEvent, ToolChoice, Usage};

/// Without tools, `tool_choice` auto/none and `parallel_tool_calls` mean
/// nothing and are left out; a choice that demands a tool cannot be met.
pub(crate) fn check_tool_choice(req: &ChatRequest) -> Result<(), TranslateError> {
    if !req.tools.is_empty() {
        if let Some(ToolChoice::Tool(name)) = &req.tool_choice
            && !req.tools.iter().any(|t| &t.name == name)
        {
            return Err(TranslateError::InvalidRequest(format!(
                "tool_choice names '{name}', which is not in tools"
            )));
        }
        return Ok(());
    }
    let what = match &req.tool_choice {
        Some(ToolChoice::Required) => "required",
        Some(ToolChoice::Tool(name)) => name.as_str(),
        None | Some(ToolChoice::Auto | ToolChoice::None) => return Ok(()),
    };
    Err(TranslateError::InvalidRequest(format!(
        "tool_choice '{what}' needs tools"
    )))
}

/// Some providers end an answer that has tool calls as a plain stop
/// (OpenAI-compatibles now and then); callers expect `ToolCalls`.
pub(crate) fn with_calls(reason: Option<FinishReason>, has_calls: bool) -> Option<FinishReason> {
    if has_calls && reason == Some(FinishReason::Stop) {
        Some(FinishReason::ToolCalls)
    } else {
        reason
    }
}

/// A provider wire format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderKind {
    /// OpenAI and every OpenAI-compatible API (Groq, Mistral, OpenRouter, Ollama).
    OpenAi,
    /// Anthropic's Messages API.
    Anthropic,
    /// Azure OpenAI: OpenAI's chat format under a deployment's address. Calls need the `server` feature; without it
    /// they are refused as unsupported.
    Azure,
    /// Google Gemini's `generateContent` API. Calls need the `server` feature, as Azure's do.
    Gemini,
    /// OpenAI's Responses API, without stored state. Calls need the `server` feature, as Azure's do.
    Responses,
}

impl ProviderKind {
    /// The kind named `s` (`openai`, `anthropic`, `azure`, `gemini`, `responses`), or `None`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "openai" => Some(ProviderKind::OpenAi),
            "anthropic" => Some(ProviderKind::Anthropic),
            "azure" => Some(ProviderKind::Azure),
            "gemini" => Some(ProviderKind::Gemini),
            "responses" => Some(ProviderKind::Responses),
            _ => None,
        }
    }

    /// The kind's name, as [`Self::parse`] reads it.
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::OpenAi => "openai",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Azure => "azure",
            ProviderKind::Gemini => "gemini",
            ProviderKind::Responses => "responses",
        }
    }
}

/// Where a gateway's OpenAI API lives: the address a caller gave, without a
/// trailing `/` or `/v1`, plus `/v1`.
pub fn gateway_base(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let root = base.strip_suffix("/v1").unwrap_or(base);
    format!("{}/v1", root.trim_end_matches('/'))
}

const REDACTED: &str = "[redacted]";

/// Provider token counts are u64 on the wire; clamp rather than wrap.
pub(crate) fn saturate(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A resolved call target: format, address, key and model. `Debug` never prints the key.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct Target {
    /// The wire format.
    pub kind: ProviderKind,
    /// The API's base URL.
    pub base_url: String,
    /// The API key, if the target needs one.
    pub api_key: Option<String>,
    /// The model the call names. Azure's address names a deployment instead, so its requests leave the model out.
    pub model: String,
    /// Azure only: the deployment that answers.
    pub deployment: Option<String>,
    /// Azure only: the API version, such as `2024-10-21`.
    pub api_version: Option<String>,
}

impl Target {
    /// A target for calls to `model` at `base_url`, in `kind`'s format.
    pub fn new(
        kind: ProviderKind,
        base_url: impl Into<String>,
        api_key: Option<String>,
        model: impl Into<String>,
    ) -> Self {
        Target {
            kind,
            base_url: base_url.into(),
            api_key,
            model: model.into(),
            deployment: None,
            api_version: None,
        }
    }

    /// This target with the deployment and API version that Azure's address needs.
    pub fn with_deployment(
        mut self,
        deployment: impl Into<String>,
        api_version: impl Into<String>,
    ) -> Self {
        self.deployment = Some(deployment.into());
        self.api_version = Some(api_version.into());
        self
    }
}

/// The refusal of a format this build leaves out.
#[cfg(not(feature = "server"))]
pub(crate) fn needs_server(kind: ProviderKind) -> TranslateError {
    TranslateError::Unsupported(format!(
        "calls to {} need the `server` feature",
        kind.as_str()
    ))
}

/// Never prints the API key.
impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Target")
            .field("kind", &self.kind)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| REDACTED))
            .field("model", &self.model)
            .field("deployment", &self.deployment)
            .field("api_version", &self.api_version)
            .finish()
    }
}

/// An HTTP request ready to send. `Debug` never prints credentials or the body.
#[derive(Clone, PartialEq)]
pub struct HttpRequest {
    /// The HTTP method.
    pub method: &'static str,
    /// The full URL.
    pub url: String,
    /// Headers, credentials included.
    pub headers: Vec<(String, String)>,
    /// The body bytes.
    pub body: Vec<u8>,
}

/// Never prints credential header values or the body, which may hold user content.
impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(k, v)| {
                let secret = ["authorization", "x-api-key", "api-key", "x-goog-api-key"]
                    .iter()
                    .any(|name| k.eq_ignore_ascii_case(name));
                (k.as_str(), if secret { REDACTED } else { v.as_str() })
            })
            .collect();
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body", &format_args!("{} bytes", self.body.len()))
            .finish()
    }
}

/// Builds the HTTP request for `req` in the target's format.
///
/// # Errors
/// The request cannot be expressed in the target's format.
pub fn build_request(target: &Target, req: &ChatRequest) -> Result<HttpRequest, TranslateError> {
    match target.kind {
        ProviderKind::OpenAi => openai::build(target, req),
        ProviderKind::Anthropic => anthropic::build(target, req),
        #[cfg(feature = "server")]
        ProviderKind::Azure => azure::build(target, req),
        #[cfg(feature = "server")]
        ProviderKind::Gemini => gemini::build(target, req),
        #[cfg(feature = "server")]
        ProviderKind::Responses => responses::build(target, req),
        #[cfg(not(feature = "server"))]
        ProviderKind::Azure | ProviderKind::Gemini | ProviderKind::Responses => {
            Err(needs_server(target.kind))
        }
    }
}

/// The chat-completions request for an OpenAI-kind `target`, with an empty body.
pub(crate) fn openai_endpoint(target: &Target) -> HttpRequest {
    openai::endpoint(target)
}

/// Whether `base_url` is OpenAI itself, which names the output limit `max_completion_tokens`.
pub(crate) fn uses_completion_tokens(base_url: &str) -> bool {
    openai::uses_completion_tokens(base_url)
}

/// Reads a provider answer into the common response.
///
/// # Errors
/// An error status, or a body that cannot be read.
pub fn parse_response(
    kind: ProviderKind,
    status: u16,
    body: &[u8],
) -> Result<ChatResponse, TranslateError> {
    if status >= 400 {
        return Err(provider_error(status, body));
    }
    match kind {
        ProviderKind::OpenAi => openai::parse(body),
        ProviderKind::Anthropic => anthropic::parse(body),
        #[cfg(feature = "server")]
        ProviderKind::Azure => openai::parse(body),
        #[cfg(feature = "server")]
        ProviderKind::Gemini => gemini::parse(body),
        #[cfg(feature = "server")]
        ProviderKind::Responses => responses::parse(body),
        #[cfg(not(feature = "server"))]
        ProviderKind::Azure | ProviderKind::Gemini | ProviderKind::Responses => {
            Err(needs_server(kind))
        }
    }
}

/// Builds a provider error from any body, JSON or not.
pub(crate) fn provider_error(status: u16, body: &[u8]) -> TranslateError {
    let message = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["message"].as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            let text = String::from_utf8_lossy(body);
            text.chars().take(500).collect()
        });
    TranslateError::Provider {
        status,
        retryable: status == 408 || status == 429 || status >= 500,
        message,
    }
}

#[derive(Debug, Default)]
pub(crate) struct StreamState {
    pub finish: Option<FinishReason>,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub cache_read_tokens: Option<u32>,
    pub cache_write_tokens: Option<u32>,
    pub reasoning_tokens: Option<u32>,
    /// OpenAI tool calls: the id of each started call, by our tool index.
    pub tool_call_ids: Vec<String>,
    /// OpenAI tool calls: provider `index` -> our tool index of its newest call.
    pub tool_call_slots: std::collections::HashMap<u32, u32>,
    /// Anthropic: (content block index, tool call index) of each tool block.
    pub tool_blocks: Vec<(u64, u32)>,
    /// Anthropic: tool call indexes that have had argument text.
    pub tool_args_seen: Vec<u32>,
    /// Gemini: the calls started so far.
    #[cfg(feature = "server")]
    pub tool_calls_started: u32,
    /// Gemini: what the ids of this answer's calls start with.
    #[cfg(feature = "server")]
    pub call_prefix: Option<String>,
    /// Gemini: the finish reason has come, and `Done` waits for the stream to close.
    pub ended: bool,
}

impl StreamState {
    pub(crate) fn usage(&self) -> Option<Usage> {
        Usage {
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            cache_read_input_tokens: self.cache_read_tokens,
            cache_write_input_tokens: self.cache_write_tokens,
            reasoning_tokens: self.reasoning_tokens,
        }
        .reported()
    }
}

/// Decodes a provider's SSE stream into [`StreamEvent`]s, chunk by chunk.
pub struct StreamDecoder {
    kind: ProviderKind,
    sse: SseParser,
    state: StreamState,
    /// Set once an error has been hit; nothing is decoded afterwards.
    failed: bool,
    /// An error hit after events were already produced in the same `feed`.
    pending_error: Option<TranslateError>,
}

impl StreamDecoder {
    /// A decoder for a stream in `kind`'s format.
    pub fn new(kind: ProviderKind) -> Self {
        Self {
            kind,
            sse: SseParser::new(),
            state: StreamState::default(),
            failed: false,
            pending_error: None,
        }
    }

    /// Decodes the events completed by `chunk`.
    ///
    /// An error ends the stream. If events were already decoded in this call
    /// they are returned and the error is kept for [`Self::take_error`];
    /// otherwise the error is returned directly. After an error every call
    /// returns no events.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, TranslateError> {
        let mut out = Vec::new();
        if self.failed {
            return Ok(out);
        }
        for ev in self.sse.feed(chunk) {
            // Keepalive events carry no data and are not provider JSON.
            if ev.data.trim().is_empty() {
                continue;
            }
            // A failed decode must not leave partial output behind.
            let produced = out.len();
            let result = match self.kind {
                ProviderKind::OpenAi => openai::decode(&mut self.state, &ev, &mut out),
                ProviderKind::Anthropic => anthropic::decode(&mut self.state, &ev, &mut out),
                #[cfg(feature = "server")]
                ProviderKind::Azure => openai::decode(&mut self.state, &ev, &mut out),
                #[cfg(feature = "server")]
                ProviderKind::Gemini => gemini::decode(&mut self.state, &ev, &mut out),
                #[cfg(feature = "server")]
                ProviderKind::Responses => responses::decode(&mut self.state, &ev, &mut out),
                #[cfg(not(feature = "server"))]
                ProviderKind::Azure | ProviderKind::Gemini | ProviderKind::Responses => {
                    Err(needs_server(self.kind))
                }
            };
            if let Err(e) = result {
                self.failed = true;
                out.truncate(produced);
                if out.is_empty() {
                    return Err(e);
                }
                self.pending_error = Some(e);
                return Ok(out);
            }
        }
        if self.sse.overflowed() {
            self.failed = true;
            let e = TranslateError::Malformed("stream event exceeds the size limit".into());
            if out.is_empty() {
                return Err(e);
            }
            self.pending_error = Some(e);
        }
        Ok(out)
    }

    /// The events held back until the stream closed; call it once the body has ended without an error.
    ///
    /// Gemini marks no last event: a chunk of usage may follow the one with the finish reason, so its `Done` comes
    /// from here. Every other format gives `Done` in [`Self::feed`], and nothing here. A stream that closed before its
    /// finish reason gives nothing either: it was cut.
    pub fn finish(&mut self) -> Vec<StreamEvent> {
        if self.failed || !std::mem::take(&mut self.state.ended) {
            return Vec::new();
        }
        vec![StreamEvent::Done {
            finish_reason: self.state.finish,
            usage: self.state.usage(),
        }]
    }

    /// The usage reported so far (the input side usually comes first), for a
    /// stream that ends before its last event.
    pub fn usage_so_far(&self) -> Option<Usage> {
        self.state.usage()
    }

    /// Returns the error that ended the stream, once, if `feed` did not
    /// return it directly.
    pub fn take_error(&mut self) -> Option<TranslateError> {
        self.pending_error.take()
    }
}

/// A request to `path` of an API in OpenAI's format, OpenAI's own or Azure's, with an empty body. `None` for a target of
/// another format.
#[cfg(feature = "server")]
pub(crate) fn openai_post(
    target: &Target,
    path: &str,
) -> Option<Result<HttpRequest, TranslateError>> {
    match target.kind {
        ProviderKind::OpenAi => Some(Ok(openai::post(target, path))),
        ProviderKind::Azure => Some(azure::post(target, path)),
        ProviderKind::Anthropic | ProviderKind::Gemini | ProviderKind::Responses => None,
    }
}

/// A request to `method` of a Gemini target's model with an empty body, and the model's name.
#[cfg(feature = "server")]
pub(crate) fn gemini_post<'a>(
    target: &'a Target,
    method: &str,
) -> Result<(HttpRequest, &'a str), TranslateError> {
    Ok((gemini::post(target, method)?, gemini::model_name(target)))
}

/// `value` escaped as one path segment, so that it cannot reach another path. `.` and `..` are refused: URL parsers
/// resolve them even when they are escaped.
#[cfg(feature = "server")]
pub(crate) fn path_segment(what: &str, value: Option<&str>) -> Result<String, TranslateError> {
    match value {
        None | Some("") => Err(TranslateError::InvalidRequest(format!(
            "the target needs a {what}"
        ))),
        Some("." | "..") => Err(TranslateError::InvalidRequest(format!(
            "the {what} must not be `.` or `..`"
        ))),
        Some(value) => Ok(percent_encoded(value)),
    }
}

/// `value` with every byte but RFC 3986's unreserved characters escaped.
#[cfg(feature = "server")]
pub(crate) fn percent_encoded(value: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gateway_base_is_its_root_plus_v1_whatever_the_caller_wrote() {
        for given in [
            "http://gw:3900",
            "http://gw:3900/",
            "http://gw:3900/v1",
            "http://gw:3900/v1/",
        ] {
            assert_eq!(gateway_base(given), "http://gw:3900/v1", "{given}");
        }
        assert_eq!(gateway_base("http://gw/api/v1"), "http://gw/api/v1");
        assert_eq!(gateway_base("http://gw/api"), "http://gw/api/v1");
    }

    #[test]
    fn target_debug_never_prints_the_api_key() {
        let mut t = Target::new(
            ProviderKind::Anthropic,
            "https://api.anthropic.com",
            Some("sk-secret-value".into()),
            "m",
        );
        let s = format!("{t:?}");
        assert!(!s.contains("sk-secret-value"), "{s}");
        assert!(s.contains("Some(\"[redacted]\")"), "{s}");
        assert!(s.contains("https://api.anthropic.com"), "{s}");
        t.api_key = None;
        assert!(format!("{t:?}").contains("api_key: None"));
    }

    #[test]
    fn http_request_debug_never_prints_secrets() {
        let r = HttpRequest {
            method: "POST",
            url: "https://x/v1".into(),
            headers: vec![
                ("content-type".into(), "application/json".into()),
                ("Authorization".into(), "Bearer sk-secret-value".into()),
                ("X-Api-Key".into(), "sk-secret-value".into()),
            ],
            body: b"sk-secret-value in body".to_vec(),
        };
        let s = format!("{r:?}");
        assert!(!s.contains("sk-secret-value"), "{s}");
        assert!(s.contains("[redacted]"), "{s}");
        assert!(s.contains("application/json"), "{s}");
        assert!(s.contains("23"), "{s}");
    }

    #[test]
    fn events_with_empty_data_are_skipped_for_every_provider() {
        for &kind in ALL_KINDS {
            let mut d = StreamDecoder::new(kind);
            let got = d
                .feed(b"event: keepalive\n\ndata:\n\ndata:   \n\nevent: ping\ndata: \n\n")
                .unwrap();
            assert_eq!(got, vec![], "{kind:?}");
        }
    }

    /// Every kind this build can call.
    const ALL_KINDS: &[ProviderKind] = &[
        ProviderKind::OpenAi,
        ProviderKind::Anthropic,
        #[cfg(feature = "server")]
        ProviderKind::Azure,
        #[cfg(feature = "server")]
        ProviderKind::Gemini,
        #[cfg(feature = "server")]
        ProviderKind::Responses,
    ];

    #[test]
    fn kinds_round_trip_through_their_names() {
        for (kind, name) in [
            (ProviderKind::OpenAi, "openai"),
            (ProviderKind::Anthropic, "anthropic"),
            (ProviderKind::Azure, "azure"),
            (ProviderKind::Gemini, "gemini"),
            (ProviderKind::Responses, "responses"),
        ] {
            assert_eq!(kind.as_str(), name);
            assert_eq!(ProviderKind::parse(name), Some(kind));
        }
        assert_eq!(ProviderKind::parse("Anthropic"), None);
        assert_eq!(ProviderKind::parse("Gemini"), None);
        assert_eq!(ProviderKind::parse("palm"), None);
    }

    #[test]
    fn http_request_debug_hides_every_credential_header() {
        let r = HttpRequest {
            method: "POST",
            url: "https://x".into(),
            headers: vec![
                ("api-key".into(), "sk-secret-value".into()),
                ("x-goog-api-key".into(), "sk-secret-value".into()),
            ],
            body: vec![],
        };
        assert!(!format!("{r:?}").contains("sk-secret-value"));
    }

    /// Two deltas, then an error event, then one more delta.
    fn stream_with_error(kind: ProviderKind) -> Vec<u8> {
        match kind {
            ProviderKind::OpenAi | ProviderKind::Azure => concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"a\"},\"finish_reason\":null}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"b\"},\"finish_reason\":null}]}\n\n",
                "data: {\"error\":{\"message\":\"overloaded\"}}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"never\"},\"finish_reason\":null}]}\n\n",
            ),
            ProviderKind::Anthropic => concat!(
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"a\"}}\n\n",
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"b\"}}\n\n",
                "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"overloaded\"}}\n\n",
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"never\"}}\n\n",
            ),
            ProviderKind::Gemini => concat!(
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"a\"}]}}]}\n\n",
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"b\"}]}}]}\n\n",
                "data: {\"error\":{\"code\":503,\"message\":\"overloaded\"}}\n\n",
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"never\"}]}}]}\n\n",
            ),
            ProviderKind::Responses => concat!(
                "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"a\"}\n\n",
                "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"b\"}\n\n",
                "event: error\ndata: {\"type\":\"error\",\"code\":\"server_error\",\"message\":\"overloaded\"}\n\n",
                "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"never\"}\n\n",
            ),
        }
        .as_bytes()
        .to_vec()
    }

    fn valid_delta(kind: ProviderKind) -> &'static [u8] {
        match kind {
            ProviderKind::OpenAi | ProviderKind::Azure => {
                b"data: {\"choices\":[{\"delta\":{\"content\":\"late\"},\"finish_reason\":null}]}\n\n"
            }
            ProviderKind::Anthropic => {
                b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"late\"}}\n\n"
            }
            ProviderKind::Gemini => {
                b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"late\"}]}}]}\n\n"
            }
            ProviderKind::Responses => {
                b"event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"late\"}\n\n"
            }
        }
    }

    #[cfg(not(feature = "server"))]
    #[test]
    fn a_kind_that_needs_the_server_feature_is_refused_by_name() {
        for kind in [
            ProviderKind::Azure,
            ProviderKind::Gemini,
            ProviderKind::Responses,
        ] {
            let refused = |e: TranslateError| {
                let expected = format!("calls to {} need the `server` feature", kind.as_str());
                assert_eq!(e, TranslateError::Unsupported(expected));
            };
            let target = Target::new(kind, "https://r.example", None, "m")
                .with_deployment("d", "2024-10-21");
            refused(build_request(&target, &ChatRequest::new("m", vec![])).unwrap_err());
            refused(parse_response(kind, 200, b"{}").unwrap_err());
            let mut d = StreamDecoder::new(kind);
            refused(d.feed(valid_delta(kind)).unwrap_err());
            assert_eq!(d.feed(valid_delta(kind)).unwrap(), vec![]);
        }
    }

    fn two_deltas() -> Vec<StreamEvent> {
        vec![
            StreamEvent::Delta { text: "a".into() },
            StreamEvent::Delta { text: "b".into() },
        ]
    }

    #[test]
    fn events_before_an_error_in_the_same_chunk_are_kept() {
        for &kind in ALL_KINDS {
            let mut d = StreamDecoder::new(kind);
            let got = d.feed(&stream_with_error(kind)).unwrap();
            assert_eq!(got, two_deltas(), "{kind:?}");
            let e = d.take_error();
            assert!(
                matches!(&e, Some(TranslateError::Provider { message, .. }) if message == "overloaded"),
                "{kind:?}: {e:?}"
            );
            assert!(d.take_error().is_none(), "{kind:?}");
            assert_eq!(d.feed(valid_delta(kind)).unwrap(), vec![], "{kind:?}");
            assert!(d.take_error().is_none(), "{kind:?}");
        }
    }

    #[test]
    fn events_before_an_error_are_kept_at_every_split_point() {
        for &kind in ALL_KINDS {
            let input = stream_with_error(kind);
            for split in 0..=input.len() {
                let mut d = StreamDecoder::new(kind);
                let mut events = Vec::new();
                let mut errors = 0;
                for part in [&input[..split], &input[split..]] {
                    match d.feed(part) {
                        Ok(evs) => events.extend(evs),
                        Err(_) => errors += 1,
                    }
                    if d.take_error().is_some() {
                        errors += 1;
                    }
                }
                assert_eq!(events, two_deltas(), "{kind:?} split {split}");
                assert_eq!(errors, 1, "{kind:?} split {split}");
                assert_eq!(d.feed(valid_delta(kind)).unwrap(), vec![], "{kind:?}");
            }
        }
    }

    fn oversized_event() -> Vec<u8> {
        let mut v = b"data: ".to_vec();
        v.resize(crate::wire::sse::MAX_EVENT_BYTES + 1, b'x');
        v
    }

    fn is_size_limit_error(e: &TranslateError) -> bool {
        *e == TranslateError::Malformed("stream event exceeds the size limit".into())
    }

    #[test]
    fn oversized_event_is_a_malformed_error() {
        for &kind in ALL_KINDS {
            let mut d = StreamDecoder::new(kind);
            let e = d.feed(&oversized_event()).unwrap_err();
            assert!(is_size_limit_error(&e), "{kind:?}: {e:?}");
            assert!(d.take_error().is_none(), "{kind:?}");
            assert_eq!(d.feed(valid_delta(kind)).unwrap(), vec![], "{kind:?}");
            assert!(d.take_error().is_none(), "{kind:?}");
        }
    }

    #[test]
    fn events_before_an_oversized_event_are_kept() {
        for &kind in ALL_KINDS {
            let mut input = valid_delta(kind).to_vec();
            input.extend(oversized_event());
            let mut d = StreamDecoder::new(kind);
            let got = d.feed(&input).unwrap();
            assert_eq!(
                got,
                vec![StreamEvent::Delta {
                    text: "late".into()
                }],
                "{kind:?}"
            );
            let e = d.take_error().expect("the overflow must be reported");
            assert!(is_size_limit_error(&e), "{kind:?}: {e:?}");
            assert!(d.take_error().is_none(), "{kind:?}");
        }
    }
}
