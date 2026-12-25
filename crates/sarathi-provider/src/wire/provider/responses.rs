// SPDX-License-Identifier: Apache-2.0
//! OpenAI's Responses API as a provider, without stored state: every request says `store: false` and carries the
//! whole conversation, and nothing refers to an earlier response.

use serde_json::{Value, json};

use super::openai::{arguments_text, image_url, uncached};
use super::{HttpRequest, StreamState, Target, saturate, with_calls};
use crate::wire::error::TranslateError;
use crate::wire::sse::SseEvent;
use crate::wire::types::{
    ChatRequest, ChatResponse, FinishReason, Message, Part, ResponseFormat, Role, StreamEvent,
    Tool, ToolCall, ToolChoice, Usage,
};

/// The parts of a system, user or assistant message. The assistant's own text has its own part type.
fn content_parts(m: &Message) -> Result<Vec<Value>, TranslateError> {
    let text_type = if m.role == Role::Assistant {
        "output_text"
    } else {
        "input_text"
    };
    m.content
        .iter()
        // Beside calls an empty text says nothing.
        .filter(|p| m.tool_calls.is_empty() || !matches!(p, Part::Text(t) if t.is_empty()))
        .map(|p| match p {
            Part::Text(t) => Ok(json!({ "type": text_type, "text": t })),
            Part::Image(_) if m.role == Role::Assistant => Err(TranslateError::Unsupported(
                "images in assistant messages are not supported by this provider".into(),
            )),
            Part::Image(i) => Ok(json!({ "type": "input_image", "image_url": image_url(i) })),
        })
        .collect()
}

/// Appends the input items of one message: its text, then its calls, each an item of its own.
fn push_items(m: &Message, items: &mut Vec<Value>) -> Result<(), TranslateError> {
    if m.role == Role::Tool {
        if m.has_images() {
            return Err(TranslateError::Unsupported(
                "images in tool results are not supported by this provider".into(),
            ));
        }
        let Some(id) = &m.tool_call_id else {
            return Err(TranslateError::InvalidRequest(
                "tool message has no tool_call_id".into(),
            ));
        };
        items.push(
            json!({ "type": "function_call_output", "call_id": id, "output": m.joined_text() }),
        );
        return Ok(());
    }
    // The older form of a tool message has a name, which its id makes redundant; elsewhere it carries meaning.
    if m.name.is_some() {
        return Err(TranslateError::Unsupported(
            "message field 'name' is not supported by this provider".into(),
        ));
    }
    let content = content_parts(m)?;
    if !content.is_empty() {
        let role = match m.role {
            Role::System => "system",
            Role::Assistant => "assistant",
            Role::User | Role::Tool => "user",
        };
        items.push(json!({ "type": "message", "role": role, "content": content }));
    }
    items.extend(m.tool_calls.iter().map(|c| {
        json!({
            "type": "function_call", "call_id": c.id, "name": c.name, "arguments": c.arguments,
        })
    }));
    Ok(())
}

/// `strict` is always sent: this API turns it on when it is missing, the chat API does not.
fn tool_value(t: &Tool) -> Value {
    let mut f = json!({
        "type": "function",
        "name": t.name,
        "parameters": t.wire_parameters(),
        "strict": t.strict.unwrap_or(false),
    });
    if let Some(d) = &t.description {
        f["description"] = json!(d);
    }
    f
}

fn tool_choice_value(c: &ToolChoice) -> Value {
    match c {
        ToolChoice::Auto => json!("auto"),
        ToolChoice::None => json!("none"),
        ToolChoice::Required => json!("required"),
        ToolChoice::Tool(name) => json!({ "type": "function", "name": name }),
    }
}

fn format_value(f: &ResponseFormat) -> Value {
    match f {
        ResponseFormat::Text => json!({ "type": "text" }),
        ResponseFormat::JsonObject => json!({ "type": "json_object" }),
        ResponseFormat::JsonSchema {
            name,
            schema,
            strict,
            description,
        } => {
            let mut o = json!({ "type": "json_schema", "name": name, "schema": schema });
            if let Some(s) = strict {
                o["strict"] = json!(s);
            }
            if let Some(d) = description {
                o["description"] = json!(d);
            }
            o
        }
    }
}

pub(crate) fn build(target: &Target, req: &ChatRequest) -> Result<HttpRequest, TranslateError> {
    super::check_tool_choice(req)?;
    if req.stop.as_ref().is_some_and(|s| !s.is_empty()) {
        return Err(TranslateError::Unsupported(
            "stop sequences are not supported by this provider".into(),
        ));
    }
    let mut input = Vec::new();
    for m in &req.messages {
        push_items(m, &mut input)?;
    }
    let mut body = json!({ "model": target.model, "input": input, "store": false });
    if let Some(v) = req.max_tokens {
        body["max_output_tokens"] = json!(v);
    }
    if let Some(v) = req.temperature {
        body["temperature"] = json!(v);
    }
    if let Some(v) = req.top_p {
        body["top_p"] = json!(v);
    }
    if !req.tools.is_empty() {
        body["tools"] = req.tools.iter().map(tool_value).collect();
        if let Some(c) = &req.tool_choice {
            body["tool_choice"] = tool_choice_value(c);
        }
        if let Some(p) = req.parallel_tool_calls {
            body["parallel_tool_calls"] = json!(p);
        }
    }
    if let Some(f) = &req.response_format {
        body["text"] = json!({ "format": format_value(f) });
    }
    if let Some(e) = &req.reasoning_effort {
        body["reasoning"] = json!({ "effort": e });
    }
    if req.stream {
        body["stream"] = json!(true);
    }
    let mut out = super::openai::endpoint(target);
    out.url = format!("{}/responses", target.base_url.trim_end_matches('/'));
    out.body =
        serde_json::to_vec(&body).map_err(|e| TranslateError::InvalidRequest(e.to_string()))?;
    Ok(out)
}

fn usage_of(u: &Value) -> Option<Usage> {
    let cached = u["input_tokens_details"]["cached_tokens"].as_u64();
    Usage {
        input_tokens: uncached(u["input_tokens"].as_u64(), cached),
        output_tokens: u["output_tokens"].as_u64().map(saturate),
        cache_read_input_tokens: cached.map(saturate),
        cache_write_input_tokens: None,
        reasoning_tokens: u["output_tokens_details"]["reasoning_tokens"]
            .as_u64()
            .map(saturate),
    }
    .reported()
}

/// The error in `e`, an object with `code` and `message`. A rejected key is a 401, so it is handled like one.
fn failure(e: &Value) -> TranslateError {
    TranslateError::Provider {
        status: if e["code"] == "invalid_api_key" {
            401
        } else {
            502
        },
        retryable: false,
        message: e["message"]
            .as_str()
            .unwrap_or("the provider reported a failed response")
            .to_string(),
    }
}

/// Why a response ended, before its refusals and calls are looked at.
fn finish(response: &Value) -> Option<FinishReason> {
    match response["status"].as_str() {
        Some("completed") => Some(FinishReason::Stop),
        Some("incomplete") => match response["incomplete_details"]["reason"].as_str() {
            Some("max_output_tokens") => Some(FinishReason::Length),
            Some("content_filter") => Some(FinishReason::ContentFilter),
            _ => None,
        },
        _ => None,
    }
}

/// The id and name of a call item.
fn call_head(item: &Value) -> Result<(&str, &str), TranslateError> {
    match (item["call_id"].as_str(), item["name"].as_str()) {
        (Some(id), Some(name)) if !id.is_empty() => Ok((id, name)),
        _ => Err(TranslateError::Malformed(
            "function call has no call_id or name".into(),
        )),
    }
}

pub(crate) fn parse(body: &[u8]) -> Result<ChatResponse, TranslateError> {
    let v: Value =
        serde_json::from_slice(body).map_err(|e| TranslateError::Malformed(e.to_string()))?;
    // A failed response arrives with HTTP status 200.
    if v["status"] == "failed" || v["error"].is_object() {
        return Err(failure(&v["error"]));
    }
    let (Some(id), Some(model), Some(output)) = (
        v["id"].as_str(),
        v["model"].as_str(),
        v["output"].as_array(),
    ) else {
        return Err(TranslateError::Malformed(
            "response has no id, model or output".into(),
        ));
    };
    let mut content = String::new();
    let mut tool_calls = Vec::new();
    let mut refused = false;
    for item in output {
        match item["type"].as_str() {
            Some("message") => {
                for part in item["content"].as_array().into_iter().flatten() {
                    if let Some(t) = part["text"].as_str() {
                        content.push_str(t);
                    } else if let Some(t) = part["refusal"].as_str() {
                        content.push_str(t);
                        refused = true;
                    }
                }
            }
            Some("function_call") => {
                let (id, name) = call_head(item)?;
                tool_calls.push(ToolCall {
                    id: id.to_string(),
                    name: name.to_string(),
                    arguments: arguments_text(&item["arguments"])
                        .unwrap_or_else(|| "{}".to_string()),
                });
            }
            // The model's reasoning, and hosted tools, which are never asked for.
            _ => {}
        }
    }
    let reason = if refused {
        Some(FinishReason::ContentFilter)
    } else {
        finish(&v)
    };
    Ok(ChatResponse {
        id: id.to_string(),
        model: model.to_string(),
        content,
        finish_reason: with_calls(reason, !tool_calls.is_empty()),
        tool_calls,
        usage: usage_of(&v["usage"]),
    })
}

/// The provider's place of an event's item in the answer.
fn output_index(v: &Value) -> Result<u32, TranslateError> {
    v["output_index"]
        .as_u64()
        .and_then(|i| u32::try_from(i).ok())
        .ok_or_else(|| TranslateError::Malformed("event has no usable output_index".into()))
}

/// Sends the arguments of the call at `slot`, and notes that some were sent.
fn push_arguments(state: &mut StreamState, slot: u32, arguments: &str, out: &mut Vec<StreamEvent>) {
    if arguments.is_empty() {
        return;
    }
    if !state.tool_args_seen.contains(&slot) {
        state.tool_args_seen.push(slot);
    }
    out.push(StreamEvent::ToolCallDelta {
        index: slot,
        arguments: arguments.to_string(),
    });
}

fn started_call(state: &StreamState, v: &Value) -> Result<u32, TranslateError> {
    state
        .tool_call_slots
        .get(&output_index(v)?)
        .copied()
        .ok_or_else(|| TranslateError::Malformed("tool call delta before its start".into()))
}

/// The complete arguments of a call, for a provider that sent no pieces of them.
fn whole_arguments(
    state: &mut StreamState,
    slot: u32,
    arguments: &Value,
    out: &mut Vec<StreamEvent>,
) {
    if !state.tool_args_seen.contains(&slot)
        && let Some(text) = arguments_text(arguments)
    {
        push_arguments(state, slot, &text, out);
    }
}

pub(crate) fn decode(
    state: &mut StreamState,
    ev: &SseEvent,
    out: &mut Vec<StreamEvent>,
) -> Result<(), TranslateError> {
    if ev.data == "[DONE]" {
        // Some compatible servers end with it; the terminal event has already ended the answer.
        return Ok(());
    }
    let v: Value =
        serde_json::from_str(&ev.data).map_err(|e| TranslateError::Malformed(e.to_string()))?;
    match v["type"].as_str().or(ev.event.as_deref()) {
        Some("response.output_text.delta") => {
            if let Some(t) = v["delta"].as_str().filter(|t| !t.is_empty()) {
                out.push(StreamEvent::Delta { text: t.into() });
            }
        }
        Some("response.refusal.delta") => {
            state.finish = Some(FinishReason::ContentFilter);
            if let Some(t) = v["delta"].as_str().filter(|t| !t.is_empty()) {
                out.push(StreamEvent::Delta { text: t.into() });
            }
        }
        Some("response.output_item.added") if v["item"]["type"] == "function_call" => {
            let at = output_index(&v)?;
            let (id, name) = call_head(&v["item"])?;
            let slot = u32::try_from(state.tool_call_ids.len())
                .map_err(|_| TranslateError::Malformed("too many tool calls".into()))?;
            if state.tool_call_slots.insert(at, slot).is_some() {
                return Err(TranslateError::Malformed(
                    "two tool calls with one output_index".into(),
                ));
            }
            state.tool_call_ids.push(id.to_string());
            out.push(StreamEvent::ToolCallStart {
                index: slot,
                id: id.to_string(),
                name: name.to_string(),
            });
            let arguments = arguments_text(&v["item"]["arguments"]).unwrap_or_default();
            push_arguments(state, slot, &arguments, out);
        }
        Some("response.function_call_arguments.delta") => {
            let slot = started_call(state, &v)?;
            push_arguments(state, slot, v["delta"].as_str().unwrap_or_default(), out);
        }
        Some("response.function_call_arguments.done") => {
            let slot = started_call(state, &v)?;
            whole_arguments(state, slot, &v["arguments"], out);
        }
        Some("response.output_item.done") if v["item"]["type"] == "function_call" => {
            let slot = started_call(state, &v)?;
            whole_arguments(state, slot, &v["item"]["arguments"], out);
        }
        Some("response.completed" | "response.incomplete") => {
            let response = &v["response"];
            let usage = usage_of(&response["usage"]);
            // A refusal already decided why the answer ended.
            let reason = state.finish.or_else(|| finish(response));
            out.push(StreamEvent::Done {
                finish_reason: with_calls(reason, !state.tool_call_ids.is_empty()),
                usage,
            });
        }
        Some("response.failed") => return Err(failure(&v["response"]["error"])),
        // The error is the event itself, or, from some servers, an object in it.
        Some("error") => {
            return Err(failure(if v["error"].is_object() {
                &v["error"]
            } else {
                &v
            }));
        }
        // Progress, reasoning and the repeated whole texts.
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests;
