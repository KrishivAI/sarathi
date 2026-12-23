// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Anthropic Messages wire format, as received from and returned to callers.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::openai::REASONING_EFFORTS;
use super::{Reply, invalid, json_error, shown};
use crate::wire::error::TranslateError;
use crate::wire::types::{
    ChatRequest, ChatResponse, FinishReason, ImageSource, Message, Part, ResponseFormat, Role,
    StreamEvent, Tool, ToolCall, ToolChoice, Usage, base64_source, image_source,
};

#[derive(Deserialize)]
struct WireRequest {
    model: String,
    max_tokens: u32,
    messages: Vec<WireMessage>,
    #[serde(default)]
    system: Option<WireContent>,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    top_p: Option<f32>,
    #[serde(default)]
    stop_sequences: Option<Vec<String>>,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    tools: Option<Vec<Value>>,
    #[serde(default)]
    tool_choice: Option<Value>,
    #[serde(default)]
    output_config: Option<Value>,
    #[serde(default)]
    thinking: Option<Value>,
    /// Every field that is not named above: dropped, and named.
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
struct WireMessage {
    role: String,
    content: WireContent,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireContent {
    Text(String),
    Blocks(Vec<Value>),
}

/// What translation leaves out, in the order it is met. `cache_control` and
/// `defer_loading` are named once however often they occur.
#[derive(Default)]
struct Dropped(Vec<String>);

impl Dropped {
    fn once(&mut self, name: &str) {
        if !self.0.iter().any(|d| d == name) {
            self.0.push(name.to_string());
        }
    }

    fn add(&mut self, name: String) {
        self.0.push(name);
    }

    /// `cache_control` on a block or a tool changes nothing in the text.
    fn cache_control(&mut self, block: &Value) {
        if block.get("cache_control").is_some_and(|c| !c.is_null()) {
            self.once("cache_control");
        }
    }

    /// Names the fields of `object` that are set and not in `known`, each as
    /// `{at}.{field}`. `cache_control` is named once, without a place.
    fn others(&mut self, object: &Value, known: &[&str], at: &str) {
        self.cache_control(object);
        for (field, _) in object.as_object().into_iter().flatten().filter(|(k, v)| {
            !v.is_null() && k.as_str() != "cache_control" && !known.contains(&k.as_str())
        }) {
            self.add(format!("{at}.{}", shown(field)));
        }
    }
}

/// The text blocks of `blocks` joined by newlines (separate texts must not
/// run together); any other block is dropped and named `{at}[i]:{type}`.
fn blocks_text(
    blocks: &[Value],
    at: &str,
    dropped: &mut Dropped,
) -> Result<String, TranslateError> {
    let mut out = String::new();
    for (i, b) in blocks.iter().enumerate() {
        let here = format!("{at}[{i}]");
        if b["type"] != "text" {
            dropped.cache_control(b);
            dropped.add(format!("{here}:{}", kind_of(b)));
            continue;
        }
        let t = text_block(b, &here, dropped)?;
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&t);
    }
    Ok(out)
}

fn text_of(
    content: WireContent,
    at: &str,
    dropped: &mut Dropped,
) -> Result<String, TranslateError> {
    match content {
        WireContent::Text(t) => Ok(t),
        WireContent::Blocks(blocks) => blocks_text(&blocks, at, dropped),
    }
}

/// The `type` of a block, tool or choice, for `dropped`.
fn kind_of(v: &Value) -> String {
    shown(v["type"].as_str().unwrap_or("?"))
}

fn parse_tools(tools: Vec<Value>, dropped: &mut Dropped) -> Result<Vec<Tool>, TranslateError> {
    let mut out = Vec::with_capacity(tools.len());
    for (i, t) in tools.into_iter().enumerate() {
        // Server tools (web_search_*, bash_*, tool_search_*, ...) run at
        // Anthropic, not here. "custom" is the explicit form of a normal
        // client tool.
        if !t["type"].is_null() && t["type"] != "custom" {
            dropped.add(format!("tools[{i}]:{}", kind_of(&t)));
            continue;
        }
        let name = t["name"]
            .as_str()
            .ok_or_else(|| invalid("tool 'name' must be a string"))?;
        if t["defer_loading"] == true {
            dropped.once("defer_loading");
        }
        let description = match &t["description"] {
            Value::Null => None,
            Value::String(d) => Some(d.clone()),
            _ => return Err(invalid("tool 'description' must be a string")),
        };
        let strict = match &t["strict"] {
            Value::Null => None,
            Value::Bool(b) => Some(*b),
            _ => return Err(invalid("tool 'strict' must be a boolean")),
        };
        let known = [
            "type",
            "name",
            "description",
            "input_schema",
            "strict",
            "defer_loading",
        ];
        dropped.others(&t, &known, &format!("tools[{i}]"));
        out.push(Tool {
            name: name.to_string(),
            description,
            parameters: match &t["input_schema"] {
                Value::Null => json!({ "type": "object" }),
                v @ Value::Object(_) => v.clone(),
                _ => return Err(invalid("tool 'input_schema' must be an object")),
            },
            strict,
            freeform: false,
        });
    }
    Ok(out)
}

fn parse_tool_choice(v: &Value) -> Result<(ToolChoice, Option<bool>), TranslateError> {
    let choice = match v["type"].as_str() {
        Some("auto") => ToolChoice::Auto,
        Some("any") => ToolChoice::Required,
        Some("none") => ToolChoice::None,
        Some("tool") => ToolChoice::Tool(
            v["name"]
                .as_str()
                .ok_or_else(|| invalid("tool_choice 'name' must be a string"))?
                .to_string(),
        ),
        _ => {
            return Err(invalid(
                "tool_choice 'type' must be auto, any, tool or none",
            ));
        }
    };
    let parallel = (v["disable_parallel_tool_use"] == true).then_some(false);
    Ok((choice, parallel))
}

fn image_block(b: &Value) -> Result<Part, TranslateError> {
    let s = &b["source"];
    let str_of = |k: &str| {
        s[k].as_str()
            .ok_or_else(|| invalid(&format!("image source '{k}' must be a string")))
    };
    let source = match s["type"].as_str() {
        Some("base64") => base64_source(str_of("media_type")?, str_of("data")?)?,
        Some("url") => match image_source(str_of("url")?)? {
            u @ ImageSource::Url(_) => u,
            // A data URL in a url source is not what the format says.
            ImageSource::Base64 { .. } => return Err(invalid("image url must be an http(s) URL")),
        },
        _ => return Err(invalid("image source 'type' must be 'base64' or 'url'")),
    };
    Ok(Part::Image(source))
}

/// The text of a text block. Its other fields (`citations`) are named.
fn text_block(b: &Value, at: &str, dropped: &mut Dropped) -> Result<String, TranslateError> {
    dropped.others(b, &["type", "text"], at);
    b["text"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| invalid("content block 'text' must be a string"))
}

/// The text of a `tool_result` body, its blocks joined by newlines as in
/// `blocks_text`, and the images in it (which the target
/// receives as a user message after the result). Other blocks
/// (`tool_reference`, documents) are dropped and named.
fn tool_result(
    content: &Value,
    at: &str,
    dropped: &mut Dropped,
) -> Result<(String, Vec<Part>), TranslateError> {
    match content {
        Value::Null => Ok((String::new(), Vec::new())),
        Value::String(t) => Ok((t.clone(), Vec::new())),
        Value::Array(blocks) => {
            let mut text = String::new();
            let mut images = Vec::new();
            for (i, b) in blocks.iter().enumerate() {
                let here = format!("{at}.content[{i}]");
                match b["type"].as_str() {
                    Some("text") => {
                        let t = text_block(b, &here, dropped)?;
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(&t);
                    }
                    Some("image") => {
                        dropped.others(b, &["type", "source"], &here);
                        images.push(image_block(b)?);
                    }
                    _ => {
                        dropped.cache_control(b);
                        dropped.add(format!("{here}:{}", kind_of(b)));
                    }
                }
            }
            Ok((text, images))
        }
        _ => Err(invalid("tool_result 'content' must be a string or blocks")),
    }
}

fn parse_message(
    role: Role,
    content: WireContent,
    at: usize,
    out: &mut Vec<Message>,
    dropped: &mut Dropped,
) -> Result<(), TranslateError> {
    let blocks = match content {
        WireContent::Text(t) => {
            out.push(Message::text(role, t));
            return Ok(());
        }
        WireContent::Blocks(b) => b,
    };
    if role == Role::System {
        let at = format!("messages[{at}].content");
        let text = blocks_text(&blocks, &at, dropped)?;
        if !text.is_empty() {
            out.push(Message::text(role, text));
        }
        return Ok(());
    }
    let mut parts = Vec::new();
    let mut result_images = Vec::new();
    let mut calls = Vec::new();
    let mut results = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let here = format!("messages[{at}].content[{i}]");
        match (b["type"].as_str(), role) {
            (Some("text"), _) => parts.push(Part::Text(text_block(b, &here, dropped)?)),
            (Some("image"), Role::User) => {
                dropped.others(b, &["type", "source"], &here);
                parts.push(image_block(b)?);
            }
            (Some("tool_use"), Role::Assistant) => {
                dropped.others(b, &["type", "id", "name", "input"], &here);
                let field = |k: &str| {
                    b[k].as_str()
                        .ok_or_else(|| invalid(&format!("tool_use '{k}' must be a string")))
                };
                if !b["input"].is_object() {
                    return Err(invalid("tool_use 'input' must be an object"));
                }
                calls.push(ToolCall {
                    id: field("id")?.to_string(),
                    name: field("name")?.to_string(),
                    arguments: b["input"].to_string(),
                });
            }
            (Some("tool_result"), Role::User) => {
                // Other formats have no error flag. `false` is the default.
                let mut known = vec!["type", "tool_use_id", "content"];
                if b["is_error"] == false {
                    known.push("is_error");
                }
                dropped.others(b, &known, &here);
                let id = b["tool_use_id"]
                    .as_str()
                    .ok_or_else(|| invalid("tool_result 'tool_use_id' must be a string"))?;
                let (text, images) = tool_result(&b["content"], &here, dropped)?;
                let mut m = Message::text(Role::Tool, text);
                m.tool_call_id = Some(id.to_string());
                results.push(m);
                result_images.extend(images);
            }
            // Known blocks in the wrong place are malformed.
            (Some(kind @ ("image" | "tool_use" | "tool_result")), _) => {
                let role = match role {
                    Role::Assistant => "an assistant",
                    _ => "a user",
                };
                return Err(invalid(&format!(
                    "content block '{kind}' is not supported in {role} message"
                )));
            }
            // Thinking, documents, server tool blocks and whatever comes
            // next: not carried, and named.
            _ => {
                dropped.cache_control(b);
                dropped.add(format!("{here}:{}", kind_of(b)));
            }
        }
    }
    // Tool results come first: they answer the assistant message before this one.
    out.extend(results);
    if !result_images.is_empty() {
        result_images.append(&mut parts);
        parts = result_images;
    }
    if !parts.is_empty() || !calls.is_empty() {
        let mut m = Message::text(role, "");
        m.content = parts;
        m.tool_calls = calls;
        out.push(m);
    }
    Ok(())
}

/// Anthropic's `output_config`: `format` (`{type:"json_schema", schema}`) is a
/// response format, `effort` the reasoning effort. Other settings are
/// dropped and named.
fn parse_output_config(
    oc: Option<&Value>,
    dropped: &mut Dropped,
) -> Result<(Option<ResponseFormat>, Option<String>), TranslateError> {
    let Some(oc) = oc.filter(|v| !v.is_null()) else {
        return Ok((None, None));
    };
    let fields = oc
        .as_object()
        .ok_or_else(|| invalid("output_config must be an object"))?;
    let mut effort = None;
    for (k, v) in fields {
        match k.as_str() {
            "format" => {}
            "effort" => match v.as_str() {
                Some(e) if REASONING_EFFORTS.contains(&e) => effort = Some(e.to_string()),
                _ => dropped.add("output_config.effort".into()),
            },
            other => dropped.add(format!("output_config.{}", shown(other))),
        }
    }
    let Some(format) = fields.get("format").filter(|v| !v.is_null()) else {
        return Ok((None, effort));
    };
    if format["type"] != "json_schema" {
        return Err(invalid("output_config format 'type' must be json_schema"));
    }
    match &format["schema"] {
        s @ Value::Object(_) => Ok((
            Some(ResponseFormat::JsonSchema {
                name: "response".into(),
                schema: s.clone(),
                // Anthropic always enforces the schema; OpenAI and Azure treat a
                // schema without `strict` as best effort, so a caller of this
                // format keeps its enforcement on any provider.
                strict: Some(true),
                description: None,
            }),
            effort,
        )),
        _ => Err(invalid("output_config format 'schema' must be an object")),
    }
}

/// Reads a request. What it sets and `ChatRequest` cannot hold is named in
/// `dropped`, or refused when it is not well formed.
pub(super) fn parse_request(body: &[u8]) -> Result<ChatRequest, TranslateError> {
    let wire: WireRequest = serde_json::from_slice(body).map_err(|e| json_error(&e))?;
    if wire.messages.is_empty() {
        return Err(TranslateError::InvalidRequest(
            "messages must not be empty".into(),
        ));
    }
    let mut dropped = Dropped::default();
    // Unknown top-level fields (context_management, top_k, ...): named.
    for (field, _) in wire.extra.iter().filter(|(_, v)| !v.is_null()) {
        dropped.add(shown(field));
    }
    // `thinking` has no setting of its own here: the effort comes from
    // `output_config.effort`. It must still be well formed.
    match &wire.thinking {
        None | Some(Value::Null) => {}
        Some(t) if t["type"] == "disabled" => {}
        Some(Value::Object(_)) => dropped.add("thinking".into()),
        Some(_) => return Err(invalid("thinking must be an object")),
    }
    let tools = parse_tools(wire.tools.unwrap_or_default(), &mut dropped)?;
    let (mut tool_choice, mut parallel_tool_calls) =
        match wire.tool_choice.as_ref().filter(|v| !v.is_null()) {
            Some(v) => {
                let (c, p) = parse_tool_choice(v)?;
                (Some(c), p)
            }
            None => (None, None),
        };
    if tools.is_empty() && tool_choice.is_some() {
        // No tool is left that can be carried: nothing to choose from.
        tool_choice = None;
        parallel_tool_calls = None;
        dropped.once("tool_choice");
    }
    let mut messages = Vec::with_capacity(wire.messages.len() + 1);
    if let Some(system) = wire.system {
        let text = text_of(system, "system", &mut dropped)?;
        messages.push(Message::text(Role::System, text));
    }
    for (at, m) in wire.messages.into_iter().enumerate() {
        for (field, _) in m.extra.iter().filter(|(_, v)| !v.is_null()) {
            dropped.add(format!("messages[{at}].{}", shown(field)));
        }
        let role = match m.role.as_str() {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            // Claude Code puts system messages among the others.
            "system" => Role::System,
            other => {
                return Err(TranslateError::InvalidRequest(format!(
                    "message role '{}' is not supported",
                    shown(other)
                )));
            }
        };
        parse_message(role, m.content, at, &mut messages, &mut dropped)?;
    }
    let (response_format, reasoning_effort) =
        parse_output_config(wire.output_config.as_ref(), &mut dropped)?;
    Ok(ChatRequest {
        model: wire.model,
        messages,
        max_tokens: Some(wire.max_tokens),
        temperature: wire.temperature,
        top_p: wire.top_p,
        stop: wire.stop_sequences,
        stream: wire.stream,
        tools,
        tool_choice,
        parallel_tool_calls,
        response_format,
        reasoning_effort,
        dropped: dropped.0,
    })
}

/// `end_turn` for every ordinary stop: the provider formats do not say which stop
/// sequence ended an answer.
fn stop_reason(f: Option<FinishReason>) -> Value {
    match f {
        None => Value::Null,
        Some(FinishReason::Stop) => json!("end_turn"),
        Some(FinishReason::Length) => json!("max_tokens"),
        Some(FinishReason::ToolCalls) => json!("tool_use"),
        Some(FinishReason::ContentFilter) => json!("refusal"),
    }
}

/// The counts the provider reported; one it did not report is left out, not
/// written as 0. Anthropic counts reasoning in `output_tokens`.
fn usage_json(u: Option<&Usage>) -> Value {
    let mut v = Map::new();
    if let Some(u) = u {
        for (key, count) in [
            ("input_tokens", u.input_tokens),
            ("output_tokens", u.output_tokens),
            ("cache_read_input_tokens", u.cache_read_input_tokens),
            ("cache_creation_input_tokens", u.cache_write_input_tokens),
        ] {
            if let Some(n) = count {
                v.insert(key.into(), n.into());
            }
        }
    }
    Value::Object(v)
}

/// A whole answer (`message`). Fails when the arguments of a tool call are
/// not a JSON object, which this format cannot express.
pub(super) fn render_response(r: &ChatResponse, reply: &Reply) -> Result<Value, TranslateError> {
    let mut content = Vec::new();
    if !r.content.is_empty() || r.tool_calls.is_empty() {
        content.push(json!({ "type": "text", "text": r.content }));
    }
    for c in &r.tool_calls {
        let input = match c.arguments.trim() {
            // Providers send this for a tool without parameters.
            "" => json!({}),
            arguments => match serde_json::from_str::<Value>(arguments) {
                Ok(v @ Value::Object(_)) => v,
                _ => {
                    return Err(TranslateError::Malformed(
                        "the arguments of a tool call are not a JSON object".into(),
                    ));
                }
            },
        };
        content.push(json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": input }));
    }
    Ok(json!({
        "id": reply.id,
        "type": "message",
        "role": "assistant",
        "model": reply.model,
        "content": content,
        "stop_reason": stop_reason(r.finish_reason),
        "stop_sequence": null,
        "usage": usage_json(r.usage.as_ref()),
    }))
}

/// The type Anthropic gives an error of this HTTP status.
fn error_type(status: u16) -> &'static str {
    match status {
        400 => "invalid_request_error",
        401 => "authentication_error",
        403 => "permission_error",
        404 => "not_found_error",
        413 => "request_too_large",
        429 => "rate_limit_error",
        504 => "timeout_error",
        503 | 529 => "overloaded_error",
        _ => "api_error",
    }
}

/// An error body.
pub(super) fn render_error(status: u16, message: &str) -> Value {
    json!({ "type": "error", "error": { "type": error_type(status), "message": message } })
}

fn event(name: &str, data: Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// An error in the middle of a stream.
pub(super) fn render_stream_error(message: &str) -> String {
    event("error", render_error(500, message))
}

/// Renders a stream as Anthropic events. The message opens with the first
/// event, because the usage is only known at the end it reports 0 input
/// tokens there and gives both counts in the closing `message_delta`.
///
/// Blocks are never interleaved: only one block is open at a time and every
/// delta lands on it. Text streams live until the first tool call; that call
/// then streams live. Whatever comes later (more tool calls, text after a
/// call) is held back and written out whole at `Done`: the held tool calls in
/// the order of their call index, each as one start, one `input_json_delta`
/// with all its arguments (`{}` when it had none) and one stop, then the held
/// text as one text block.
#[derive(Debug)]
pub(super) struct StreamRenderer {
    id: String,
    model: String,
    started: bool,
    /// The index the next block gets.
    next_block: u32,
    /// The open block, and whether it is text.
    open_block: Option<(u32, bool)>,
    /// The call index and block of the tool call that streams live.
    live_tool: Option<(u32, u32)>,
    /// Later tool calls, by the call's own index: id, name, arguments so far.
    held_tools: BTreeMap<u32, (String, String, String)>,
    /// Text that came after the first tool call.
    held_text: String,
}

impl StreamRenderer {
    /// A stream that has written nothing yet.
    pub(super) fn new(reply: &Reply) -> Self {
        Self {
            id: reply.id.clone(),
            model: reply.model.clone(),
            started: false,
            next_block: 0,
            open_block: None,
            live_tool: None,
            held_tools: BTreeMap::new(),
            held_text: String::new(),
        }
    }

    fn open(&mut self) -> String {
        if self.started {
            return String::new();
        }
        self.started = true;
        event(
            "message_start",
            json!({ "type": "message_start", "message": {
                "id": self.id, "type": "message", "role": "assistant", "model": self.model,
                "content": [], "stop_reason": null, "stop_sequence": null,
                "usage": { "input_tokens": 0, "output_tokens": 0 },
            }}),
        )
    }

    fn close_block(&mut self) -> String {
        match self.open_block.take() {
            Some((index, _)) => event(
                "content_block_stop",
                json!({ "type": "content_block_stop", "index": index }),
            ),
            None => String::new(),
        }
    }

    fn start_block(&mut self, block: Value, is_text: bool) -> (u32, String) {
        let mut out = self.close_block();
        let index = self.next_block;
        self.next_block += 1;
        self.open_block = Some((index, is_text));
        out.push_str(&event(
            "content_block_start",
            json!({ "type": "content_block_start", "index": index, "content_block": block }),
        ));
        (index, out)
    }

    fn delta(index: u32, delta: Value) -> String {
        event(
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": index, "delta": delta }),
        )
    }

    /// The bytes for one event. The caller checks the order of the events.
    pub(super) fn render(&mut self, ev: &StreamEvent) -> String {
        let mut out = self.open();
        match ev {
            StreamEvent::Delta { text } => {
                if self.live_tool.is_some() {
                    self.held_text.push_str(text);
                    return out;
                }
                let index = match self.open_block {
                    Some((i, true)) => i,
                    _ => {
                        let (i, start) =
                            self.start_block(json!({ "type": "text", "text": "" }), true);
                        out.push_str(&start);
                        i
                    }
                };
                out.push_str(&Self::delta(
                    index,
                    json!({ "type": "text_delta", "text": text }),
                ));
            }
            StreamEvent::ToolCallStart { index, id, name } => {
                if self.live_tool.is_some() {
                    self.held_tools
                        .insert(*index, (id.clone(), name.clone(), String::new()));
                    return out;
                }
                let (block, start) = self.start_block(
                    json!({ "type": "tool_use", "id": id, "name": name, "input": {} }),
                    false,
                );
                self.live_tool = Some((*index, block));
                out.push_str(&start);
            }
            StreamEvent::ToolCallDelta { index, arguments } => {
                // The raw partial JSON is passed on; it can only be checked at the end.
                match self.live_tool {
                    Some((t, block)) if t == *index => {
                        out.push_str(&Self::delta(
                            block,
                            json!({ "type": "input_json_delta", "partial_json": arguments }),
                        ));
                    }
                    _ => {
                        if let Some((_, _, held)) = self.held_tools.get_mut(index) {
                            held.push_str(arguments);
                        }
                    }
                }
            }
            StreamEvent::Done {
                finish_reason,
                usage,
            } => {
                if self.next_block == 0 {
                    // An answer with no content is still one empty text block.
                    let (_, start) = self.start_block(json!({ "type": "text", "text": "" }), true);
                    out.push_str(&start);
                }
                out.push_str(&self.close_block());
                for (_, (id, name, arguments)) in std::mem::take(&mut self.held_tools) {
                    let arguments = if arguments.is_empty() {
                        "{}".to_string()
                    } else {
                        arguments
                    };
                    let (block, start) = self.start_block(
                        json!({ "type": "tool_use", "id": id, "name": name, "input": {} }),
                        false,
                    );
                    out.push_str(&start);
                    out.push_str(&Self::delta(
                        block,
                        json!({ "type": "input_json_delta", "partial_json": arguments }),
                    ));
                    out.push_str(&self.close_block());
                }
                if !self.held_text.is_empty() {
                    let (block, start) =
                        self.start_block(json!({ "type": "text", "text": "" }), true);
                    out.push_str(&start);
                    out.push_str(&Self::delta(
                        block,
                        json!({ "type": "text_delta", "text": std::mem::take(&mut self.held_text) }),
                    ));
                    out.push_str(&self.close_block());
                }
                out.push_str(&event(
                    "message_delta",
                    json!({ "type": "message_delta",
                            "delta": { "stop_reason": stop_reason(*finish_reason), "stop_sequence": null },
                            "usage": usage_json(usage.as_ref()) }),
                ));
                out.push_str(&event("message_stop", json!({ "type": "message_stop" })));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
