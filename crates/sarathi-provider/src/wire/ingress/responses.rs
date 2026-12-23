// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! OpenAI Responses API wire format (stateless), as received from and
//! returned to callers.
//!
//! Nothing is stored: a request that refers to a stored response,
//! conversation or prompt is refused. Field names follow OpenAI's API reference
//! (checked against the official `openai` Python SDK types, which are
//! generated from OpenAPI): items and content parts, the flat
//! `text.format`, the flat function `tools`, the response object and the
//! streaming events with their `sequence_number`.

use serde_json::{Map, Value, json};

use super::openai::{
    parse_reasoning_effort, parse_response_format, parse_tool_choice, parse_tools,
};
use super::{Reply, invalid, json_error, note_ignored, reject_unknown, shown, unsupported_field};
use crate::wire::error::TranslateError;
use crate::wire::types::{
    ChatRequest, ChatResponse, FinishReason, Message, Part, ResponseFormat, Role, StreamEvent,
    Tool, ToolCall, ToolChoice, Usage, image_source,
};

/// The request settings a response object repeats.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Echo {
    tools: Vec<Value>,
    /// Names of the freeform (`custom`) tools: calls to them are answered as
    /// `custom_tool_call` items.
    custom: Vec<String>,
    tool_choice: Value,
    parallel_tool_calls: bool,
    temperature: Option<f32>,
    top_p: Option<f32>,
    max_output_tokens: Option<u32>,
}

impl Echo {
    /// The settings of this request.
    pub(super) fn of(r: &ChatRequest) -> Echo {
        Echo {
            tools: r
                .tools
                .iter()
                .map(|t| {
                    if t.freeform {
                        json!({"type": "custom", "name": t.name, "description": t.description})
                    } else {
                        json!({
                            "type": "function", "name": t.name, "description": t.description,
                            "parameters": t.parameters, "strict": t.strict,
                        })
                    }
                })
                .collect(),
            custom: r
                .tools
                .iter()
                .filter(|t| t.freeform)
                .map(|t| t.name.clone())
                .collect(),
            tool_choice: match &r.tool_choice {
                None | Some(ToolChoice::Auto) => json!("auto"),
                Some(ToolChoice::None) => json!("none"),
                Some(ToolChoice::Required) => json!("required"),
                Some(ToolChoice::Tool(n)) => {
                    let freeform = r.tools.iter().any(|t| t.freeform && t.name == *n);
                    json!({"type": if freeform { "custom" } else { "function" }, "name": n})
                }
            },
            parallel_tool_calls: r.parallel_tool_calls.unwrap_or(true),
            temperature: r.temperature,
            top_p: r.top_p,
            max_output_tokens: r.max_tokens,
        }
    }
}

fn unsupported(m: impl Into<String>) -> TranslateError {
    TranslateError::Unsupported(m.into())
}

/// The fields of a request this module reads or refuses. Any other is named
/// in `dropped`.
const KNOWN: &[&str] = &[
    "model",
    "input",
    "instructions",
    "tools",
    "tool_choice",
    "parallel_tool_calls",
    "max_output_tokens",
    "temperature",
    "top_p",
    "text",
    "stream",
    "store",
    "reasoning",
    "include",
    "truncation",
];

fn number(v: &Value, field: &str) -> Result<Option<f32>, TranslateError> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_f64().map(|f| f as f32)),
        _ => Err(invalid(&format!("{field} must be a number"))),
    }
}

fn string_field(item: &Value, field: &str, what: &str) -> Result<String, TranslateError> {
    item[field]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| invalid(&format!("{what} '{field}' must be a string")))
}

/// One content part, at `path`, of a message with this role.
fn parse_part(
    part: &Value,
    role: Role,
    path: &str,
    dropped: &mut Vec<String>,
) -> Result<Part, TranslateError> {
    let fields = part
        .as_object()
        .ok_or_else(|| invalid("a content part must be an object"))?;
    let kind = part["type"].as_str().unwrap_or("unknown");
    let allowed = match kind {
        "input_text" => role != Role::Assistant,
        "input_image" => role == Role::User,
        "output_text" => role == Role::Assistant,
        other => {
            return Err(unsupported(format!(
                "content part '{}' is not supported yet",
                shown(other)
            )));
        }
    };
    if !allowed {
        let who = match role {
            Role::System => "system or developer",
            Role::User => "user",
            _ => "assistant",
        };
        return Err(unsupported(format!(
            "content part '{kind}' is not allowed in a {who} message"
        )));
    }
    match kind {
        "input_image" => {
            if !part["file_id"].is_null() {
                return Err(unsupported(
                    "input_image 'file_id' is not supported; use image_url",
                ));
            }
            reject_unknown(fields, &["type", "image_url", "detail"])?;
            note_ignored(fields, &["detail"], &format!("{path}."), dropped);
            let url = part["image_url"]
                .as_str()
                .ok_or_else(|| invalid("input_image 'image_url' must be a string"))?;
            Ok(Part::Image(image_source(url)?))
        }
        "output_text" => {
            reject_unknown(fields, &["type", "text", "annotations", "logprobs"])?;
            // Clients send back the empty lists they were given.
            for field in ["annotations", "logprobs"] {
                if part[field].as_array().is_some_and(|a| !a.is_empty()) {
                    dropped.push(format!("{path}.{field}"));
                }
            }
            Ok(Part::Text(string_field(part, "text", "output_text")?))
        }
        _ => {
            reject_unknown(fields, &["type", "text"])?;
            Ok(Part::Text(string_field(part, "text", "input_text")?))
        }
    }
}

/// A message item. `id` and `status` describe the item, not the message:
/// they are accepted and mean nothing where no response is kept.
fn parse_message(
    item: &Value,
    fields: &Map<String, Value>,
    path: &str,
    dropped: &mut Vec<String>,
) -> Result<Message, TranslateError> {
    reject_unknown(fields, &["type", "role", "content", "status", "id"])?;
    let role = match item["role"].as_str() {
        Some("system" | "developer") => Role::System,
        Some("user") => Role::User,
        Some("assistant") => Role::Assistant,
        Some(other) => {
            return Err(unsupported(format!(
                "message role '{}' is not supported yet",
                shown(other)
            )));
        }
        None => return Err(invalid("a message needs a 'role'")),
    };
    let content = match &item["content"] {
        Value::String(t) => vec![Part::Text(t.clone())],
        Value::Array(parts) => parts
            .iter()
            .enumerate()
            .map(|(i, p)| parse_part(p, role, &format!("{path}.content[{i}]"), dropped))
            .collect::<Result<_, _>>()?,
        _ => return Err(invalid("message content is required")),
    };
    Ok(Message {
        role,
        content,
        name: None,
        tool_calls: Vec::new(),
        tool_call_id: None,
    })
}

/// The text of a tool output: a string, or content parts (`input_text`).
fn output_text(item: &Value, what: &str) -> Result<String, TranslateError> {
    match &item["output"] {
        Value::String(t) => Ok(t.clone()),
        Value::Array(parts) => {
            let mut out = String::new();
            for p in parts {
                match (p["type"].as_str(), p["text"].as_str()) {
                    (Some("input_text" | "output_text" | "text"), Some(t)) => out.push_str(t),
                    _ => {
                        return Err(unsupported(format!(
                            "{what} 'output' holds a part that is not text"
                        )));
                    }
                }
            }
            Ok(out)
        }
        _ => Err(invalid(&format!("{what} 'output' must be a string"))),
    }
}

/// The assistant's items in a row, text or calls, are one assistant turn: a
/// call must not be parted from its result by a message of its own.
fn push_message(out: &mut Vec<Message>, message: Message) {
    match out.last_mut() {
        Some(last) if last.role == Role::Assistant && message.role == Role::Assistant => {
            last.content.extend(message.content);
        }
        _ => out.push(message),
    }
}

/// Joins a call to the assistant's turn as [`push_message`] does its text.
fn push_call(out: &mut Vec<Message>, call: ToolCall) {
    match out.last_mut() {
        Some(m) if m.role == Role::Assistant => m.tool_calls.push(call),
        _ => {
            let mut m = Message::text(Role::Assistant, "");
            m.content.clear();
            m.tool_calls.push(call);
            out.push(m);
        }
    }
}

fn parse_input(items: &[Value], dropped: &mut Vec<String>) -> Result<Vec<Message>, TranslateError> {
    let mut out: Vec<Message> = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let fields = item
            .as_object()
            .ok_or_else(|| invalid("an input item must be an object"))?;
        let kind = match item["type"].as_str() {
            Some(k) => k,
            None if fields.contains_key("role") => "message",
            None => return Err(invalid("an input item needs a 'type'")),
        };
        match kind {
            "message" => push_message(
                &mut out,
                parse_message(item, fields, &format!("input[{at}]"), dropped)?,
            ),
            // What it points to is the provider's: without it the
            // conversation would mean something else.
            "item_reference" => {
                return Err(unsupported(format!(
                    "input[{at}]: 'item_reference' is not supported yet"
                )));
            }
            "function_call" => {
                reject_unknown(
                    fields,
                    &["type", "id", "call_id", "name", "arguments", "status"],
                )?;
                push_call(
                    &mut out,
                    ToolCall {
                        id: string_field(item, "call_id", "function_call")?,
                        name: string_field(item, "name", "function_call")?,
                        arguments: string_field(item, "arguments", "function_call")?,
                    },
                );
            }
            // A freeform tool's call: its input text is the one argument.
            "custom_tool_call" => {
                reject_unknown(
                    fields,
                    &["type", "id", "call_id", "name", "input", "status"],
                )?;
                let input = string_field(item, "input", "custom_tool_call")?;
                push_call(
                    &mut out,
                    ToolCall {
                        id: string_field(item, "call_id", "custom_tool_call")?,
                        name: string_field(item, "name", "custom_tool_call")?,
                        arguments: json!({ "input": input }).to_string(),
                    },
                );
            }
            "function_call_output" | "custom_tool_call_output" => {
                reject_unknown(fields, &["type", "id", "call_id", "output", "status"])?;
                let call_id = string_field(item, "call_id", kind)?;
                let mut m = Message::text(Role::Tool, output_text(item, kind)?);
                m.tool_call_id = Some(call_id);
                out.push(m);
            }
            // Opaque state of the provider's own reasoning (summary, encrypted
            // content): it means nothing once translated, so it is dropped.
            // Refusing it would break clients which send back what they were
            // given. Searches, tool search calls and whatever comes next are
            // not carried either. All are named.
            other => dropped.push(format!("input[{at}]:{}", shown(other))),
        }
    }
    Ok(out)
}

/// Tools the model can call here: `function`, and `custom` (freeform) as a
/// function of one string. Hosted tools (`web_search`, `tool_search`,
/// `namespace`, ...) are dropped and named `tools[N]:<type>`.
fn parse_tools_field(
    tools: &[Value],
    dropped: &mut Vec<String>,
) -> Result<Vec<Tool>, TranslateError> {
    let mut out = Vec::with_capacity(tools.len());
    for (at, t) in tools.iter().enumerate() {
        let fields = t
            .as_object()
            .ok_or_else(|| invalid("a tool must be an object"))?;
        match t["type"].as_str().unwrap_or("unknown") {
            "function" => {
                let mut f = Map::new();
                for (k, v) in fields {
                    match k.as_str() {
                        "type" => {}
                        "name" | "description" | "parameters" | "strict" => {
                            f.insert(k.clone(), v.clone());
                        }
                        _ if v.is_null() => {}
                        other => dropped.push(format!("tools[{at}].{}", shown(other))),
                    }
                }
                let wrapped = json!({"type": "function", "function": Value::Object(f)});
                out.extend(parse_tools(vec![wrapped])?);
            }
            "custom" => {
                let name = string_field(t, "name", "custom tool")?;
                let mut description = match &t["description"] {
                    Value::Null => String::new(),
                    Value::String(d) => d.clone(),
                    _ => return Err(invalid("tool 'description' must be a string")),
                };
                for (k, _) in fields.iter().filter(|(_, v)| !v.is_null()) {
                    if !["type", "name", "description", "format"].contains(&k.as_str()) {
                        dropped.push(format!("tools[{at}].{}", shown(k)));
                    }
                }
                if let Some(grammar) = t["format"]["definition"].as_str() {
                    if !description.is_empty() {
                        description.push_str("\n\n");
                    }
                    // Told to the model, no longer enforced.
                    dropped.push(format!("tools[{at}].format"));
                    description.push_str("Input grammar:\n");
                    description.push_str(grammar);
                }
                out.push(Tool {
                    name,
                    description: (!description.is_empty()).then_some(description),
                    parameters: Tool::freeform_parameters(),
                    strict: None,
                    freeform: true,
                });
            }
            other => dropped.push(format!("tools[{at}]:{}", shown(other))),
        }
    }
    Ok(out)
}

fn parse_choice(v: &Value, dropped: &mut Vec<String>) -> Result<ToolChoice, TranslateError> {
    match v {
        Value::Object(o) => {
            let kind = v["type"].as_str().unwrap_or("unknown");
            if kind == "allowed_tools" {
                return Err(unsupported(
                    "tool_choice 'allowed_tools' is not supported yet",
                ));
            }
            if kind != "function" && kind != "custom" {
                // It names a hosted tool, which is not carried: the model
                // chooses.
                dropped.push(format!("tool_choice:{}", shown(kind)));
                return Ok(ToolChoice::Auto);
            }
            reject_unknown(o, &["type", "name"])?;
            parse_tool_choice(json!({"type": "function", "function": {"name": v["name"]}}))
        }
        other => parse_tool_choice(other.clone()),
    }
}

fn parse_text(
    v: &Value,
    dropped: &mut Vec<String>,
) -> Result<Option<ResponseFormat>, TranslateError> {
    let fields = v
        .as_object()
        .ok_or_else(|| invalid("text must be an object"))?;
    // `verbosity` and whatever else comes: named, not carried.
    for (k, val) in fields {
        if k != "format" && !val.is_null() {
            dropped.push(format!("text.{}", shown(k)));
        }
    }
    let format = match fields.get("format") {
        None | Some(Value::Null) => return Ok(None),
        Some(f) => f,
    };
    let f = format
        .as_object()
        .ok_or_else(|| invalid("text.format must be an object"))?;
    let wrapped = if format["type"] == "json_schema" {
        let mut spec = f.clone();
        spec.remove("type");
        json!({"type": "json_schema", "json_schema": Value::Object(spec)})
    } else {
        format.clone()
    };
    parse_response_format(&wrapped).map(Some)
}

/// `reasoning`: `effort` goes on to the provider (OpenAI and Azure; the
/// others refuse it); `summary` and `generate_summary` are checked and named,
/// since no summaries are produced.
fn parse_reasoning(v: &Value, dropped: &mut Vec<String>) -> Result<Option<String>, TranslateError> {
    let o = v
        .as_object()
        .ok_or_else(|| invalid("reasoning must be an object"))?;
    for (k, val) in o {
        match k.as_str() {
            "effort" => {}
            "summary" | "generate_summary" => match val {
                Value::Null => {}
                Value::String(s) if ["auto", "concise", "detailed"].contains(&s.as_str()) => {
                    dropped.push(format!("reasoning.{k}"));
                }
                _ => {
                    return Err(invalid(&format!(
                        "reasoning {k} must be auto, concise or detailed"
                    )));
                }
            },
            _ if val.is_null() => {}
            other => dropped.push(format!("reasoning.{}", shown(other))),
        }
    }
    parse_reasoning_effort(o.get("effort").unwrap_or(&Value::Null))
}

/// `include`: the encrypted reasoning content is named (none is produced);
/// every other value asks for output that cannot be given, and is refused.
fn check_include(v: Option<&Value>, dropped: &mut Vec<String>) -> Result<(), TranslateError> {
    match v {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Array(items)) => {
            for i in items {
                match i.as_str() {
                    Some("reasoning.encrypted_content") => {
                        dropped.push("include:reasoning.encrypted_content".into());
                    }
                    Some(other) => {
                        return Err(unsupported(format!(
                            "include value '{}' is not supported yet",
                            shown(other)
                        )));
                    }
                    None => return Err(invalid("include must be an array of strings")),
                }
            }
            Ok(())
        }
        Some(_) => Err(invalid("include must be an array of strings")),
    }
}

/// Reads a request. What it sets and `ChatRequest` cannot hold is named in
/// `dropped`, or refused when it changes the meaning or is not well formed.
pub(super) fn parse_request(body: &[u8]) -> Result<ChatRequest, TranslateError> {
    let v: Value = serde_json::from_slice(body).map_err(|e| json_error(&e))?;
    let o = v
        .as_object()
        .ok_or_else(|| invalid("the request body must be a JSON object"))?;
    let flag = |name: &str| -> Result<bool, TranslateError> {
        match o.get(name) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            _ => Err(invalid(&format!("{name} must be a boolean"))),
        }
    };
    if flag("store")? {
        return Err(unsupported("store is not supported: no response is kept"));
    }
    if flag("background")? {
        return Err(unsupported_field("background"));
    }
    for field in ["previous_response_id", "conversation", "prompt"] {
        if !o.get(field).is_none_or(Value::is_null) {
            return Err(unsupported_field(field));
        }
    }
    // What the agents send next (client_metadata, max_tool_calls, ...) is
    // named, not refused, and so is what cannot change the answer (metadata,
    // user, prompt_cache_key, ...).
    let mut dropped = Vec::new();
    for (k, val) in o {
        if !val.is_null() && !KNOWN.contains(&k.as_str()) && k != "background" {
            dropped.push(shown(k));
        }
    }
    let model = match o.get("model") {
        Some(Value::String(m)) if !m.is_empty() => m.clone(),
        _ => return Err(invalid("model is required")),
    };
    let mut messages = Vec::new();
    match o.get("instructions") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => messages.push(Message::text(Role::System, s.as_str())),
        Some(_) => return Err(invalid("instructions must be a string")),
    }
    match o.get("input") {
        None | Some(Value::Null) => return Err(invalid("input is required")),
        Some(Value::String(s)) => messages.push(Message::text(Role::User, s.as_str())),
        Some(Value::Array(items)) => {
            if items.is_empty() {
                return Err(invalid("input must not be empty"));
            }
            let parsed = parse_input(items, &mut dropped)?;
            if parsed.is_empty() {
                return Err(invalid("input has no item that can be carried"));
            }
            messages.extend(parsed);
        }
        Some(_) => return Err(invalid("input must be a string or an array of items")),
    }
    let stream = flag("stream")?;
    let mut parallel_tool_calls = match o.get("parallel_tool_calls") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        _ => return Err(invalid("parallel_tool_calls must be a boolean")),
    };
    let max_tokens = match o.get("max_output_tokens") {
        None | Some(Value::Null) => None,
        Some(n) => Some(
            n.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid("max_output_tokens must be a positive integer"))?,
        ),
    };
    let reasoning_effort = match o.get("reasoning") {
        None | Some(Value::Null) => None,
        Some(r) => parse_reasoning(r, &mut dropped)?,
    };
    check_include(o.get("include"), &mut dropped)?;
    match o.get("truncation") {
        None | Some(Value::Null) => {}
        Some(Value::String(t)) if t == "disabled" => {}
        Some(Value::String(t)) if t == "auto" => {
            return Err(unsupported(
                "truncation 'auto' is not supported: input is never cut (use 'disabled')",
            ));
        }
        Some(_) => return Err(invalid("truncation must be 'auto' or 'disabled'")),
    }
    let tools = match o.get("tools") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(t)) => parse_tools_field(t, &mut dropped)?,
        Some(_) => return Err(invalid("tools must be an array")),
    };
    let mut tool_choice = match o.get("tool_choice") {
        None | Some(Value::Null) => None,
        Some(c) => Some(parse_choice(c, &mut dropped)?),
    };
    let had_tools = o
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|t| !t.is_empty());
    if had_tools && tools.is_empty() && tool_choice.is_some() {
        // No tool is left that can be carried: nothing to choose from.
        tool_choice = None;
        parallel_tool_calls = None;
        dropped.push("tool_choice".into());
    }
    let response_format = match o.get("text") {
        None | Some(Value::Null) => None,
        Some(t) => parse_text(t, &mut dropped)?,
    };
    Ok(ChatRequest {
        model,
        messages,
        max_tokens,
        temperature: number(o.get("temperature").unwrap_or(&Value::Null), "temperature")?,
        top_p: number(o.get("top_p").unwrap_or(&Value::Null), "top_p")?,
        stop: None,
        stream,
        tools,
        tool_choice,
        parallel_tool_calls,
        response_format,
        reasoning_effort,
        dropped,
    })
}

/// A request float as the JSON number the caller wrote (not its f64 widening).
fn float(f: Option<f32>) -> Value {
    f.and_then(|f| f.to_string().parse::<f64>().ok())
        .map_or(Value::Null, |f| json!(f))
}

fn suffix(id: &str) -> &str {
    id.strip_prefix("resp_").unwrap_or(id)
}

fn message_item(id: &str, text: &str, status: &str) -> Value {
    let content = if status == "in_progress" {
        json!([])
    } else {
        json!([{"type": "output_text", "text": text, "annotations": []}])
    };
    json!({
        "id": format!("msg_{}", suffix(id)), "type": "message", "role": "assistant",
        "status": status, "content": content,
    })
}

fn call_item(item_id: &str, call_id: &str, name: &str, arguments: &str, status: &str) -> Value {
    json!({
        "id": item_id, "type": "function_call", "call_id": call_id, "name": name,
        "arguments": arguments, "status": status,
    })
}

/// A call to a freeform tool: `input` is the text the model wrote.
fn custom_item(item_id: &str, call_id: &str, name: &str, input: &str, status: &str) -> Value {
    json!({
        "id": item_id, "type": "custom_tool_call", "call_id": call_id, "name": name,
        "input": input, "status": status,
    })
}

/// The `input` of a freeform call's arguments (`{"input": "..."}`); anything
/// else is passed on as it came.
fn custom_input(arguments: &str) -> String {
    match serde_json::from_str::<Value>(arguments) {
        Ok(v) => v["input"]
            .as_str()
            .map_or_else(|| arguments.to_string(), str::to_string),
        Err(_) => arguments.to_string(),
    }
}

fn call_item_id(id: &str, n: usize) -> String {
    format!("fc_{}{n}", suffix(id))
}

fn finished_arguments(arguments: &str) -> &str {
    if arguments.is_empty() {
        "{}"
    } else {
        arguments
    }
}

/// The counts the provider reported; one it did not report is left out, not
/// written as 0. `input_tokens` includes cached tokens, as OpenAI's does.
fn usage_json(usage: Option<&Usage>) -> Value {
    let Some(u) = usage else {
        return Value::Null;
    };
    let counts = |fields: &[(&str, Option<u64>)]| -> Map<String, Value> {
        fields
            .iter()
            .filter_map(|(k, n)| Some(((*k).to_string(), Value::from((*n)?))))
            .collect()
    };
    let mut v = counts(&[
        ("input_tokens", u.input_volume()),
        ("output_tokens", u.output_tokens.map(u64::from)),
        ("total_tokens", u.total_volume()),
    ]);
    let input = counts(&[
        ("cached_tokens", u.cache_read_input_tokens.map(u64::from)),
        (
            "cache_write_tokens",
            u.cache_write_input_tokens.map(u64::from),
        ),
    ]);
    let output = counts(&[("reasoning_tokens", u.reasoning_tokens.map(u64::from))]);
    for (key, details) in [
        ("input_tokens_details", input),
        ("output_tokens_details", output),
    ] {
        if !details.is_empty() {
            v.insert(key.into(), details.into());
        }
    }
    Value::Object(v)
}

/// `completed`, or `incomplete` with the reason.
fn status_of(finish: Option<FinishReason>) -> (&'static str, Value) {
    match finish {
        Some(FinishReason::Length) => ("incomplete", json!({"reason": "max_output_tokens"})),
        Some(FinishReason::ContentFilter) => ("incomplete", json!({"reason": "content_filter"})),
        _ => ("completed", Value::Null),
    }
}

/// The response object.
fn object(
    reply: &Reply,
    status: &str,
    incomplete: &Value,
    output: &[Value],
    usage: &Value,
) -> Value {
    let echo = &reply.echo;
    json!({
        "id": reply.id, "object": "response", "created_at": reply.created,
        "status": status, "incomplete_details": incomplete, "error": null,
        "model": reply.model, "output": output, "usage": usage,
        "instructions": null, "metadata": {},
        "parallel_tool_calls": echo.parallel_tool_calls,
        "temperature": float(echo.temperature),
        "top_p": float(echo.top_p),
        "max_output_tokens": echo.max_output_tokens,
        "tool_choice": echo.tool_choice, "tools": echo.tools,
    })
}

/// A whole answer.
pub(super) fn render_response(r: &ChatResponse, reply: &Reply) -> Value {
    let (status, incomplete) = status_of(r.finish_reason);
    let mut output = Vec::new();
    if !r.content.is_empty() {
        output.push(message_item(&reply.id, &r.content, "completed"));
    }
    for (n, c) in r.tool_calls.iter().enumerate() {
        let item_id = call_item_id(&reply.id, n);
        output.push(if reply.echo.custom.contains(&c.name) {
            let input = custom_input(&c.arguments);
            custom_item(&item_id, &c.id, &c.name, &input, "completed")
        } else {
            let arguments = finished_arguments(&c.arguments);
            call_item(&item_id, &c.id, &c.name, arguments, "completed")
        });
    }
    let usage = usage_json(r.usage.as_ref());
    object(reply, status, &incomplete, &output, &usage)
}

#[derive(Debug)]
struct CallState {
    call_index: u32,
    output_index: u32,
    item_id: String,
    call_id: String,
    name: String,
    arguments: String,
    /// A freeform tool: its input is sent once the arguments are complete.
    custom: bool,
}

/// Renders the events of one answer as Responses API server-sent events.
///
/// Items are opened when their first piece arrives and stay open until the
/// answer ends, because providers interleave tool-call arguments; then each
/// is closed in the order of its `output_index`. All the text of an answer is
/// one message item, wherever it comes.
#[derive(Debug)]
pub(super) struct StreamRenderer {
    reply: Reply,
    seq: u32,
    started: bool,
    next_output: u32,
    /// The message item: its output index and the text so far.
    text: Option<(u32, String)>,
    calls: Vec<CallState>,
}

impl StreamRenderer {
    /// A stream that has written nothing yet.
    pub(super) fn new(reply: Reply) -> Self {
        Self {
            reply,
            seq: 0,
            started: false,
            next_output: 0,
            text: None,
            calls: Vec::new(),
        }
    }

    fn event(&mut self, name: &str, mut data: Value) -> String {
        let n = self.seq;
        self.seq = n.wrapping_add(1);
        data["type"] = json!(name);
        data["sequence_number"] = json!(n);
        format!("event: {name}\ndata: {data}\n\n")
    }

    fn open(&mut self) -> String {
        if self.started {
            return String::new();
        }
        self.started = true;
        let response = object(&self.reply, "in_progress", &Value::Null, &[], &Value::Null);
        let mut out = self.event("response.created", json!({"response": response}));
        out.push_str(&self.event("response.in_progress", json!({"response": response})));
        out
    }

    fn msg_id(&self) -> String {
        format!("msg_{}", suffix(&self.reply.id))
    }

    /// The bytes for one event. The caller checks the order of the events.
    pub(super) fn render(&mut self, ev: &StreamEvent) -> String {
        let mut out = self.open();
        match ev {
            StreamEvent::Delta { text } => {
                let index = if let Some((index, so_far)) = &mut self.text {
                    so_far.push_str(text);
                    *index
                } else {
                    let index = self.next_output;
                    self.next_output += 1;
                    self.text = Some((index, text.clone()));
                    let item = message_item(&self.reply.id, "", "in_progress");
                    out.push_str(&self.event(
                        "response.output_item.added",
                        json!({"output_index": index, "item": item}),
                    ));
                    out.push_str(&self.event(
                        "response.content_part.added",
                        json!({"output_index": index, "item_id": self.msg_id(),
                            "content_index": 0,
                            "part": {"type": "output_text", "text": "", "annotations": []}}),
                    ));
                    index
                };
                out.push_str(&self.event(
                    "response.output_text.delta",
                    json!({"output_index": index, "item_id": self.msg_id(),
                        "content_index": 0, "delta": text, "logprobs": []}),
                ));
            }
            StreamEvent::ToolCallStart { index, id, name } => {
                if self.calls.iter().any(|c| c.call_index == *index) {
                    return out;
                }
                let output_index = self.next_output;
                self.next_output += 1;
                let item_id = call_item_id(&self.reply.id, self.calls.len());
                let custom = self.reply.echo.custom.contains(name);
                let item = if custom {
                    custom_item(&item_id, id, name, "", "in_progress")
                } else {
                    call_item(&item_id, id, name, "", "in_progress")
                };
                out.push_str(&self.event(
                    "response.output_item.added",
                    json!({"output_index": output_index, "item": item}),
                ));
                self.calls.push(CallState {
                    custom,
                    call_index: *index,
                    output_index,
                    item_id,
                    call_id: id.clone(),
                    name: name.clone(),
                    arguments: String::new(),
                });
            }
            StreamEvent::ToolCallDelta { index, arguments } => {
                let Some(c) = self.calls.iter_mut().find(|c| c.call_index == *index) else {
                    return out;
                };
                c.arguments.push_str(arguments);
                // A freeform call is sent whole, once its JSON is complete.
                if c.custom {
                    return out;
                }
                let (output_index, item_id) = (c.output_index, c.item_id.clone());
                out.push_str(&self.event(
                    "response.function_call_arguments.delta",
                    json!({"output_index": output_index, "item_id": item_id,
                        "delta": arguments}),
                ));
            }
            StreamEvent::Done {
                finish_reason,
                usage,
            } => {
                out.push_str(&self.close(*finish_reason, usage.as_ref()));
            }
        }
        out
    }

    fn close(&mut self, finish: Option<FinishReason>, usage: Option<&Usage>) -> String {
        enum Open {
            Text(String),
            Call(CallState),
        }
        let mut order: Vec<(u32, Open)> = Vec::new();
        if let Some((index, text)) = self.text.take() {
            order.push((index, Open::Text(text)));
        }
        for c in std::mem::take(&mut self.calls) {
            order.push((c.output_index, Open::Call(c)));
        }
        order.sort_by_key(|(index, _)| *index);
        let mut out = String::new();
        let mut output = Vec::new();
        for (index, open) in order {
            match open {
                Open::Text(text) => {
                    let part = json!({"type": "output_text", "text": text, "annotations": []});
                    out.push_str(&self.event(
                        "response.output_text.done",
                        json!({"output_index": index, "item_id": self.msg_id(),
                            "content_index": 0, "text": text, "logprobs": []}),
                    ));
                    out.push_str(&self.event(
                        "response.content_part.done",
                        json!({"output_index": index, "item_id": self.msg_id(),
                            "content_index": 0, "part": part}),
                    ));
                    let item = message_item(&self.reply.id, &text, "completed");
                    out.push_str(&self.event(
                        "response.output_item.done",
                        json!({"output_index": index, "item": item}),
                    ));
                    output.push(item);
                }
                Open::Call(CallState {
                    item_id,
                    call_id,
                    name,
                    mut arguments,
                    custom,
                    ..
                }) => {
                    if custom {
                        let input = custom_input(&arguments);
                        out.push_str(&self.event(
                            "response.custom_tool_call_input.delta",
                            json!({"output_index": index, "item_id": item_id, "delta": input}),
                        ));
                        out.push_str(&self.event(
                            "response.custom_tool_call_input.done",
                            json!({"output_index": index, "item_id": item_id, "input": input}),
                        ));
                        let item = custom_item(&item_id, &call_id, &name, &input, "completed");
                        out.push_str(&self.event(
                            "response.output_item.done",
                            json!({"output_index": index, "item": item}),
                        ));
                        output.push(item);
                        continue;
                    }
                    if arguments.is_empty() {
                        // A call with no arguments is an empty object, and
                        // the deltas must add up to what `done` says.
                        arguments = finished_arguments(&arguments).to_string();
                        out.push_str(&self.event(
                            "response.function_call_arguments.delta",
                            json!({"output_index": index, "item_id": item_id,
                                "delta": arguments}),
                        ));
                    }
                    out.push_str(&self.event(
                        "response.function_call_arguments.done",
                        json!({"output_index": index, "item_id": item_id,
                            "arguments": arguments}),
                    ));
                    let item = call_item(&item_id, &call_id, &name, &arguments, "completed");
                    out.push_str(&self.event(
                        "response.output_item.done",
                        json!({"output_index": index, "item": item}),
                    ));
                    output.push(item);
                }
            }
        }
        let (status, incomplete) = status_of(finish);
        let response = object(
            &self.reply,
            status,
            &incomplete,
            &output,
            &usage_json(usage),
        );
        let name = if status == "completed" {
            "response.completed"
        } else {
            "response.incomplete"
        };
        out.push_str(&self.event(name, json!({"response": response})));
        out
    }

    /// An error ends the stream; it takes the next sequence number.
    pub(super) fn error(&mut self, message: &str) -> String {
        self.event(
            "error",
            json!({"code": null, "message": message, "param": null}),
        )
    }
}

#[cfg(test)]
mod tests;
