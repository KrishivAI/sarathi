// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! OpenAI Chat Completions wire format, as received from and returned to callers.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Reply, invalid, json_error, note_ignored, reject_unknown, shown, unsupported_field};
use crate::wire::error::TranslateError;
use crate::wire::types::{
    ChatRequest, ChatResponse, Message, Part, ResponseFormat, Role, StreamEvent, Tool, ToolCall,
    ToolChoice, Usage, image_source,
};

#[derive(Deserialize)]
struct WireRequest {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    messages: Option<Vec<WireMessage>>,
    #[serde(default)]
    max_tokens: Option<u32>,
    #[serde(default)]
    max_completion_tokens: Option<u32>,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    top_p: Option<f32>,
    #[serde(default)]
    stop: Option<StopField>,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    tools: Option<Vec<Value>>,
    #[serde(default)]
    tool_choice: Option<Value>,
    #[serde(default)]
    parallel_tool_calls: Option<bool>,
    #[serde(default)]
    response_format: Option<Value>,
    #[serde(default)]
    reasoning_effort: Option<Value>,
    /// Every field that is not named above.
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Request fields that are accepted and not sent on. The ones a request sets
/// are named in `dropped`. `seed` and the penalties only tune how words are
/// picked, and many clients always send them. `logit_bias` is refused: it can
/// force or forbid an answer.
const IGNORED_REQUEST_FIELDS: &[&str] = &[
    "user",
    "metadata",
    "store",
    "service_tier",
    "seed",
    "frequency_penalty",
    "presence_penalty",
];

#[derive(Deserialize)]
#[serde(untagged)]
enum StopField {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct WireMessage {
    role: String,
    #[serde(default)]
    content: Option<WireContent>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    tool_call_id: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<Value>>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireContent {
    Text(String),
    Parts(Vec<Value>),
}

/// One content part. Images are only allowed where `allow_images` is set.
/// `path` names the part in `dropped`.
fn parse_part(
    part: &Value,
    allow_images: bool,
    path: &str,
    dropped: &mut Vec<String>,
) -> Result<Part, TranslateError> {
    let kind = part["type"].as_str();
    match kind {
        Some("text") => {
            if let Some(fields) = part.as_object() {
                reject_unknown(fields, &["type", "text"])?;
            }
            part["text"]
                .as_str()
                .map(|t| Part::Text(t.to_string()))
                .ok_or_else(|| {
                    TranslateError::InvalidRequest("content part 'text' must be a string".into())
                })
        }
        Some("image_url") => {
            if !allow_images {
                return Err(TranslateError::InvalidRequest(
                    "images are only allowed in user messages".into(),
                ));
            }
            if let Some(fields) = part.as_object() {
                reject_unknown(fields, &["type", "image_url"])?;
            }
            let image = &part["image_url"];
            if let Some(fields) = image.as_object() {
                reject_unknown(fields, &["url", "detail"])?;
                note_ignored(fields, &["detail"], &format!("{path}.image_url."), dropped);
            }
            let url = image["url"].as_str().ok_or_else(|| {
                TranslateError::InvalidRequest("image_url 'url' must be a string".into())
            })?;
            Ok(Part::Image(image_source(url)?))
        }
        other => Err(TranslateError::Unsupported(format!(
            "content part '{}' is not supported yet",
            shown(other.unwrap_or("unknown"))
        ))),
    }
}

/// OpenAI-shaped `tools` entries (`{type:"function", function:{...}}`).
pub(super) fn parse_tools(tools: Vec<Value>) -> Result<Vec<Tool>, TranslateError> {
    let mut out = Vec::with_capacity(tools.len());
    for t in &tools {
        let kind = t["type"].as_str().unwrap_or("unknown");
        if kind != "function" {
            return Err(TranslateError::Unsupported(format!(
                "tool type '{}' is not supported yet",
                shown(kind)
            )));
        }
        if let Some(fields) = t.as_object() {
            reject_unknown(fields, &["type", "function"])?;
        }
        let f = &t["function"];
        if let Some(fields) = f.as_object() {
            reject_unknown(fields, &["name", "description", "parameters", "strict"])?;
        }
        let name = f["name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .ok_or_else(|| {
                TranslateError::InvalidRequest("tool function 'name' must be a string".into())
            })?;
        let parameters = match &f["parameters"] {
            Value::Null => json!({"type": "object"}),
            v @ Value::Object(_) => v.clone(),
            _ => {
                return Err(TranslateError::InvalidRequest(
                    "tool function 'parameters' must be an object".into(),
                ));
            }
        };
        let description = match &f["description"] {
            Value::Null => None,
            Value::String(d) => Some(d.clone()),
            _ => {
                return Err(TranslateError::InvalidRequest(
                    "tool function 'description' must be a string".into(),
                ));
            }
        };
        let strict = match &f["strict"] {
            Value::Null => None,
            Value::Bool(b) => Some(*b),
            _ => {
                return Err(TranslateError::InvalidRequest(
                    "tool function 'strict' must be a boolean".into(),
                ));
            }
        };
        out.push(Tool {
            name: name.to_string(),
            description,
            parameters,
            strict,
            freeform: false,
        });
    }
    Ok(out)
}

/// An OpenAI-shaped `tool_choice`: "auto", "none", "required" or `{type:"function", function:{name}}`.
pub(super) fn parse_tool_choice(v: Value) -> Result<ToolChoice, TranslateError> {
    match &v {
        Value::String(s) => match s.as_str() {
            "auto" => Ok(ToolChoice::Auto),
            "none" => Ok(ToolChoice::None),
            "required" => Ok(ToolChoice::Required),
            other => Err(TranslateError::InvalidRequest(format!(
                "tool_choice '{}' is not valid",
                shown(other)
            ))),
        },
        Value::Object(o) => {
            reject_unknown(o, &["type", "function"])?;
            if v["type"].as_str() != Some("function") {
                return Err(TranslateError::Unsupported(
                    "tool_choice type is not supported yet".into(),
                ));
            }
            if let Some(f) = v["function"].as_object() {
                reject_unknown(f, &["name"])?;
            }
            v["function"]["name"]
                .as_str()
                .map(|n| ToolChoice::Tool(n.to_string()))
                .ok_or_else(|| {
                    TranslateError::InvalidRequest("tool_choice function 'name' is required".into())
                })
        }
        _ => Err(TranslateError::InvalidRequest(
            "tool_choice must be a string or an object".into(),
        )),
    }
}

fn parse_tool_calls(calls: Vec<Value>) -> Result<Vec<ToolCall>, TranslateError> {
    let mut out = Vec::with_capacity(calls.len());
    for c in &calls {
        if let Some(fields) = c.as_object() {
            reject_unknown(fields, &["id", "type", "function"])?;
        }
        if c["type"].as_str().is_some_and(|t| t != "function") {
            return Err(TranslateError::Unsupported(
                "tool call type is not supported yet".into(),
            ));
        }
        if let Some(fields) = c["function"].as_object() {
            reject_unknown(fields, &["name", "arguments"])?;
        }
        let field = |v: &Value, what: &str| -> Result<String, TranslateError> {
            v.as_str().map(str::to_string).ok_or_else(|| {
                TranslateError::InvalidRequest(format!("tool call '{what}' must be a string"))
            })
        };
        out.push(ToolCall {
            id: field(&c["id"], "id")?,
            name: field(&c["function"]["name"], "name")?,
            arguments: field(&c["function"]["arguments"], "arguments")?,
        });
    }
    Ok(out)
}

fn convert_messages(
    wire: Vec<WireMessage>,
    dropped: &mut Vec<String>,
) -> Result<Vec<Message>, TranslateError> {
    if wire.is_empty() {
        return Err(TranslateError::InvalidRequest(
            "messages must not be empty".into(),
        ));
    }
    let mut messages = Vec::with_capacity(wire.len());
    for (i, m) in wire.into_iter().enumerate() {
        let role = match m.role.as_str() {
            "system" | "developer" => Role::System,
            "user" => Role::User,
            "assistant" => Role::Assistant,
            "tool" => Role::Tool,
            other => {
                return Err(TranslateError::Unsupported(format!(
                    "message role '{}' is not supported yet",
                    shown(other)
                )));
            }
        };
        reject_unknown(&m.extra, &[])?;
        let tool_calls = parse_tool_calls(m.tool_calls.unwrap_or_default())?;
        if !tool_calls.is_empty() && role != Role::Assistant {
            return Err(TranslateError::InvalidRequest(
                "tool_calls are only allowed in assistant messages".into(),
            ));
        }
        if role != Role::Tool && m.tool_call_id.is_some() {
            return Err(TranslateError::InvalidRequest(
                "tool_call_id is only allowed in tool messages".into(),
            ));
        }
        if role == Role::Tool && m.tool_call_id.is_none() {
            return Err(TranslateError::InvalidRequest(
                "tool messages need a tool_call_id".into(),
            ));
        }
        let content = match m.content {
            None if !tool_calls.is_empty() => Vec::new(),
            None => {
                return Err(TranslateError::InvalidRequest(
                    "message content is required".into(),
                ));
            }
            Some(WireContent::Text(t)) if t.is_empty() && !tool_calls.is_empty() => Vec::new(),
            Some(WireContent::Text(t)) => vec![Part::Text(t)],
            Some(WireContent::Parts(parts)) => {
                let mut out = Vec::with_capacity(parts.len());
                for (j, p) in parts.iter().enumerate() {
                    let path = format!("messages[{i}].content[{j}]");
                    out.push(parse_part(p, role == Role::User, &path, dropped)?);
                }
                out
            }
        };
        messages.push(Message {
            role,
            content,
            name: m.name,
            tool_calls,
            // Only a tool message has one, see above.
            tool_call_id: m.tool_call_id,
        });
    }
    Ok(messages)
}

/// The values OpenAI's `reasoning_effort` takes.
pub(super) const REASONING_EFFORTS: &[&str] =
    &["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// A `reasoning_effort` (chat) or `reasoning.effort` (Responses) value.
pub(super) fn parse_reasoning_effort(v: &Value) -> Result<Option<String>, TranslateError> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) if REASONING_EFFORTS.contains(&s.as_str()) => Ok(Some(s.clone())),
        _ => Err(TranslateError::InvalidRequest(format!(
            "reasoning_effort must be one of {}",
            REASONING_EFFORTS.join(", ")
        ))),
    }
}

/// An OpenAI-shaped `response_format`: `{type:"text"}`, `{type:"json_object"}`
/// or `{type:"json_schema", json_schema:{name, schema, strict?, description?}}`.
pub(super) fn parse_response_format(v: &Value) -> Result<ResponseFormat, TranslateError> {
    let fields = v
        .as_object()
        .ok_or_else(|| invalid("response_format must be an object"))?;
    match v["type"].as_str() {
        Some(kind @ ("text" | "json_object")) => {
            if fields.keys().any(|k| k != "type") {
                return Err(invalid(&format!(
                    "response_format of type '{kind}' takes no other field"
                )));
            }
            Ok(if kind == "text" {
                ResponseFormat::Text
            } else {
                ResponseFormat::JsonObject
            })
        }
        Some("json_schema") => {
            if fields.keys().any(|k| k != "type" && k != "json_schema") {
                return Err(invalid("response_format has an unknown field"));
            }
            let spec = v["json_schema"]
                .as_object()
                .ok_or_else(|| invalid("response_format 'json_schema' must be an object"))?;
            if spec
                .keys()
                .any(|k| !["name", "schema", "strict", "description"].contains(&k.as_str()))
            {
                return Err(invalid(
                    "response_format 'json_schema' has an unknown field",
                ));
            }
            let name = spec
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .ok_or_else(|| invalid("response_format json_schema 'name' must be a string"))?;
            let schema = match spec.get("schema") {
                Some(s @ Value::Object(_)) => s.clone(),
                _ => {
                    return Err(invalid(
                        "response_format json_schema 'schema' must be an object",
                    ));
                }
            };
            let strict = match spec.get("strict") {
                None | Some(Value::Null) => None,
                Some(Value::Bool(b)) => Some(*b),
                _ => {
                    return Err(invalid(
                        "response_format json_schema 'strict' must be a boolean",
                    ));
                }
            };
            let description = match spec.get("description") {
                None | Some(Value::Null) => None,
                Some(Value::String(d)) => Some(d.clone()),
                _ => {
                    return Err(invalid(
                        "response_format json_schema 'description' must be a string",
                    ));
                }
            };
            Ok(ResponseFormat::JsonSchema {
                name: name.to_string(),
                schema,
                strict,
                description,
            })
        }
        _ => Err(invalid(
            "response_format 'type' must be text, json_object or json_schema",
        )),
    }
}

/// Reads a request. What it sets and `ChatRequest` cannot hold is named in
/// `dropped`, or refused when leaving it out would change the answer.
pub(super) fn parse_request(body: &[u8]) -> Result<ChatRequest, TranslateError> {
    let mut wire: WireRequest = serde_json::from_slice(body).map_err(|e| json_error(&e))?;
    let mut dropped = Vec::new();
    // `n` is only accepted as the integer 1, which is also the default.
    if let Some(n) = wire.extra.remove("n")
        && !n.is_null()
        && n.as_u64() != Some(1)
    {
        return Err(unsupported_field("n"));
    }
    // Usage is always written at the end of a stream, so `include_usage`
    // needs no action.
    match wire.extra.remove("stream_options") {
        None | Some(Value::Null) => {}
        Some(Value::Object(options)) => {
            reject_unknown(&options, &["include_usage", "include_obfuscation"])?;
            note_ignored(
                &options,
                &["include_obfuscation"],
                "stream_options.",
                &mut dropped,
            );
        }
        Some(_) => return Err(invalid("stream_options must be an object")),
    }
    reject_unknown(&wire.extra, IGNORED_REQUEST_FIELDS)?;
    note_ignored(&wire.extra, IGNORED_REQUEST_FIELDS, "", &mut dropped);
    let model = wire.model.ok_or_else(|| invalid("model is required"))?;
    let messages = convert_messages(wire.messages.unwrap_or_default(), &mut dropped)?;
    Ok(ChatRequest {
        model,
        messages,
        max_tokens: wire.max_completion_tokens.or(wire.max_tokens),
        temperature: wire.temperature,
        top_p: wire.top_p,
        stop: wire.stop.map(|s| match s {
            StopField::One(s) => vec![s],
            StopField::Many(v) => v,
        }),
        stream: wire.stream,
        tools: parse_tools(wire.tools.unwrap_or_default())?,
        tool_choice: match wire.tool_choice {
            None | Some(Value::Null) => None,
            Some(v) => Some(parse_tool_choice(v)?),
        },
        parallel_tool_calls: wire.parallel_tool_calls,
        response_format: match wire.response_format {
            None | Some(Value::Null) => None,
            Some(v) => Some(parse_response_format(&v)?),
        },
        reasoning_effort: match &wire.reasoning_effort {
            None => None,
            Some(v) => parse_reasoning_effort(v)?,
        },
        dropped,
    })
}

/// The counts the provider reported; one it did not report is left out, not
/// written as 0. `None` when there is none. `prompt_tokens` includes the
/// tokens read from or written to a prompt cache (OpenAI's meaning).
fn usage_json(u: &Usage) -> Option<Value> {
    let mut v = Map::new();
    let mut put = |key: &str, count: Option<u64>| {
        if let Some(n) = count {
            v.insert(key.into(), n.into());
        }
    };
    put("prompt_tokens", u.input_volume());
    put("completion_tokens", u.output_tokens.map(u64::from));
    put("total_tokens", u.total_volume());
    if let Some(n) = u.cache_read_input_tokens {
        v.insert(
            "prompt_tokens_details".into(),
            json!({ "cached_tokens": n }),
        );
    }
    if let Some(n) = u.reasoning_tokens {
        v.insert(
            "completion_tokens_details".into(),
            json!({ "reasoning_tokens": n }),
        );
    }
    (!v.is_empty()).then_some(Value::Object(v))
}

fn call_json(c: &ToolCall) -> Value {
    json!({
        "id": c.id,
        "type": "function",
        "function": { "name": c.name, "arguments": c.arguments },
    })
}

/// A whole answer (`chat.completion`).
pub(super) fn render_response(r: &ChatResponse, reply: &Reply) -> Value {
    let content = if r.content.is_empty() && !r.tool_calls.is_empty() {
        Value::Null
    } else {
        Value::String(r.content.clone())
    };
    let mut message = json!({ "role": "assistant", "content": content });
    if !r.tool_calls.is_empty() {
        message["tool_calls"] = r.tool_calls.iter().map(call_json).collect();
    }
    let mut v = json!({
        "id": reply.id,
        "object": "chat.completion",
        "created": reply.created,
        "model": reply.model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": r.finish_reason.map(|f| f.as_openai()),
        }],
    });
    if let Some(usage) = r.usage.as_ref().and_then(usage_json) {
        v["usage"] = usage;
    }
    v
}

/// One event as a `chat.completion.chunk`. The first of a stream also names
/// the role; the last carries the usage and is followed by `[DONE]`.
pub(super) fn render_event(ev: &StreamEvent, reply: &Reply, first: bool) -> String {
    let mut finish = Value::Null;
    let mut usage = None;
    let mut delta = match ev {
        StreamEvent::Delta { text } => json!({ "content": text }),
        StreamEvent::ToolCallStart { index, id, name } => json!({ "tool_calls": [{
            "index": index, "id": id, "type": "function",
            "function": { "name": name, "arguments": "" },
        }] }),
        StreamEvent::ToolCallDelta { index, arguments } => json!({ "tool_calls": [{
            "index": index, "function": { "arguments": arguments },
        }] }),
        StreamEvent::Done {
            finish_reason,
            usage: counts,
        } => {
            finish = json!(finish_reason.map(|f| f.as_openai()));
            usage = counts.as_ref().and_then(usage_json);
            json!({})
        }
    };
    if first {
        delta["role"] = "assistant".into();
    }
    let mut v = json!({
        "id": reply.id,
        "object": "chat.completion.chunk",
        "created": reply.created,
        "model": reply.model,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
    });
    if let Some(usage) = usage {
        v["usage"] = usage;
    }
    if matches!(ev, StreamEvent::Done { .. }) {
        format!("data: {v}\n\ndata: [DONE]\n\n")
    } else {
        format!("data: {v}\n\n")
    }
}

/// The `type` OpenAI gives an error of this HTTP status.
fn error_type(status: u16) -> &'static str {
    match status {
        401 => "authentication_error",
        403 => "permission_error",
        429 => "rate_limit_error",
        400..=499 => "invalid_request_error",
        _ => "server_error",
    }
}

/// An error body.
pub(super) fn render_error(status: u16, message: &str) -> Value {
    json!({ "error": {
        "message": message, "type": error_type(status), "param": null, "code": null,
    } })
}

/// An error in the middle of a stream.
pub(super) fn render_stream_error(message: &str) -> String {
    format!("data: {}\n\n", render_error(500, message))
}

#[cfg(test)]
mod tests;
