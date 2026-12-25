// SPDX-License-Identifier: Apache-2.0
//! Every client format against every provider format: requests, whole answers, streams and broken streams.
//!
//! The provider answers are the crate's existing fixtures. What is written for each format is read
//! back with this crate's own provider side, so each side checks the other; Responses is also checked field by field.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, clippy::panic, reason = "test code")]

use sarathi_provider::wire::estimate::{request_tokens, text_tokens};
use sarathi_provider::wire::ingress::{
    ClientFormat, Reply, ResponseStream, parse_request, write_error, write_response,
};
use sarathi_provider::wire::provider::{
    ProviderKind, StreamDecoder, Target, build_request, parse_response,
};
use sarathi_provider::wire::sse::{SseEvent, SseParser};
use sarathi_provider::wire::types::{ChatRequest, FinishReason, StreamEvent};
use serde_json::{Value, json};

const FORMATS: [ClientFormat; 3] = [
    ClientFormat::OpenAiChat,
    ClientFormat::Anthropic,
    ClientFormat::Responses,
];
const PROVIDERS: [ProviderKind; 5] = [
    ProviderKind::OpenAi,
    ProviderKind::Anthropic,
    ProviderKind::Azure,
    ProviderKind::Responses,
    ProviderKind::Gemini,
];

const IMAGE: &str = "data:image/png;base64,iVBORw0KGgo=";

fn stream_fixture(kind: ProviderKind) -> &'static [u8] {
    match kind {
        ProviderKind::OpenAi | ProviderKind::Azure => {
            include_bytes!("fixtures/openai/stream_tool_calls.txt")
        }
        ProviderKind::Anthropic => include_bytes!("fixtures/anthropic/stream_tool_use.txt"),
        ProviderKind::Responses => include_bytes!("fixtures/responses/stream_tool_calls.txt"),
        ProviderKind::Gemini => include_bytes!("fixtures/gemini/stream_function_call.txt"),
        other => panic!("no fixture for {other:?}"),
    }
}

/// The same conversation in each client format: a text and an image, two parallel calls, their results.
fn conversation(format: ClientFormat) -> Value {
    let schema = json!({"type": "object", "properties": {"city": {"type": "string"}}});
    match format {
        ClientFormat::OpenAiChat => json!({
            "model": "alias", "max_tokens": 64, "stream": true,
            "messages": [
                {"role": "system", "content": "be brief"},
                {"role": "user", "content": [
                    {"type": "text", "text": "where is this?"},
                    {"type": "image_url", "image_url": {"url": IMAGE}}]},
                {"role": "assistant", "content": null, "tool_calls": [
                    {"id": "c1", "type": "function", "function": {"name": "look", "arguments": "{\"city\":\"Paris\"}"}},
                    {"id": "c2", "type": "function", "function": {"name": "look", "arguments": "{\"city\":\"Rome\"}"}}]},
                {"role": "tool", "tool_call_id": "c1", "content": "tower"},
                {"role": "tool", "tool_call_id": "c2", "content": "arena"}],
            "tools": [{"type": "function", "function": {
                "name": "look", "description": "looks", "parameters": schema}}]
        }),
        ClientFormat::Anthropic => json!({
            "model": "alias", "max_tokens": 64, "stream": true, "system": "be brief",
            "messages": [
                {"role": "user", "content": [
                    {"type": "text", "text": "where is this?"},
                    {"type": "image", "source": {
                        "type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}}]},
                {"role": "assistant", "content": [
                    {"type": "tool_use", "id": "c1", "name": "look", "input": {"city": "Paris"}},
                    {"type": "tool_use", "id": "c2", "name": "look", "input": {"city": "Rome"}}]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "c1", "content": "tower"},
                    {"type": "tool_result", "tool_use_id": "c2", "content": "arena"}]}],
            "tools": [{"name": "look", "description": "looks", "input_schema": schema}]
        }),
        ClientFormat::Responses => json!({
            "model": "alias", "max_output_tokens": 64, "stream": true, "instructions": "be brief",
            "input": [
                {"type": "message", "role": "user", "content": [
                    {"type": "input_text", "text": "where is this?"},
                    {"type": "input_image", "image_url": IMAGE}]},
                {"type": "function_call", "call_id": "c1", "name": "look", "arguments": "{\"city\":\"Paris\"}"},
                {"type": "function_call", "call_id": "c2", "name": "look", "arguments": "{\"city\":\"Rome\"}"},
                {"type": "function_call_output", "call_id": "c1", "output": "tower"},
                {"type": "function_call_output", "call_id": "c2", "output": "arena"}],
            "tools": [{"type": "function", "name": "look", "description": "looks", "parameters": schema}]
        }),
        other => panic!("no conversation for {other:?}"),
    }
}

fn request(format: ClientFormat) -> ChatRequest {
    parse_request(format, conversation(format).to_string().as_bytes()).unwrap()
}

fn reply(format: ClientFormat) -> Reply {
    Reply::new(&request(format), "id-1", 1_700_000_000)
}

/// The events of a provider's stream, read in one piece and closed.
fn events(kind: ProviderKind, bytes: &[u8]) -> Vec<StreamEvent> {
    let mut decoder = StreamDecoder::new(kind);
    let mut events = decoder.feed(bytes).unwrap();
    events.extend(decoder.finish());
    events
}

/// What a gateway does: decode, write, end.
fn relay<'a>(
    format: ClientFormat,
    kind: ProviderKind,
    chunks: impl IntoIterator<Item = &'a [u8]>,
) -> Vec<u8> {
    let mut decoder = StreamDecoder::new(kind);
    let mut stream = ResponseStream::new(format, reply(format));
    let mut out = Vec::new();
    for chunk in chunks {
        match decoder.feed(chunk) {
            Ok(events) => {
                for event in &events {
                    out.extend(stream.push(event));
                }
                if let Some(e) = decoder.take_error() {
                    out.extend(stream.fail(&e.to_string()));
                }
            }
            Err(e) => out.extend(stream.fail(&e.to_string())),
        }
    }
    for event in decoder.finish() {
        out.extend(stream.push(&event));
    }
    out.extend(stream.finish());
    out
}

/// The written events; panics when one is not complete or not JSON (but for `[DONE]`).
fn written(out: &[u8]) -> Vec<(SseEvent, Value)> {
    assert!(out.is_empty() || out.ends_with(b"\n\n"), "an open event");
    SseParser::new()
        .feed(out)
        .into_iter()
        .map(|e| {
            let data = if e.data == "[DONE]" {
                json!("[DONE]")
            } else {
                serde_json::from_str(&e.data).unwrap()
            };
            (e, data)
        })
        .collect()
}

/// The error a stream ended with: exactly one, and it is the last event.
fn last_error(format: ClientFormat, out: &[u8]) -> String {
    let events = written(out);
    let message = |v: &Value| match format {
        ClientFormat::Responses => (v["type"] == "error").then(|| v["message"].clone()),
        _ => v.get("error").map(|e| e["message"].clone()),
    };
    let errors: Vec<Value> = events.iter().filter_map(|(_, v)| message(v)).collect();
    assert_eq!(errors.len(), 1, "{format:?}: {events:?}");
    let (last, value) = events.last().unwrap();
    if format != ClientFormat::OpenAiChat {
        assert_eq!(last.event.as_deref(), Some("error"), "{format:?}");
    }
    message(value).unwrap().as_str().unwrap().to_string()
}

fn text_of(events: &[StreamEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Delta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// `(id, name, arguments)` of each call, in the order of their indexes.
fn calls_of(events: &[StreamEvent]) -> Vec<(String, String, Value)> {
    let mut calls: Vec<(u32, String, String, String)> = Vec::new();
    for event in events {
        match event {
            StreamEvent::ToolCallStart { index, id, name } => {
                calls.push((*index, id.clone(), name.clone(), String::new()));
            }
            StreamEvent::ToolCallDelta { index, arguments } => {
                let call = calls.iter_mut().find(|c| c.0 == *index).unwrap();
                call.3.push_str(arguments);
            }
            _ => {}
        }
    }
    calls.sort_by_key(|c| c.0);
    calls
        .into_iter()
        .map(|(_, id, name, args)| (id, name, serde_json::from_str(&args).unwrap()))
        .collect()
}

fn calls_in_responses(output: &Value) -> Vec<(String, String, Value)> {
    let text = |v: &Value| v.as_str().unwrap().to_string();
    let items = output.as_array().unwrap().iter();
    items
        .filter(|i| i["type"] == "function_call")
        .map(|i| {
            let args = serde_json::from_str(i["arguments"].as_str().unwrap()).unwrap();
            (text(&i["call_id"]), text(&i["name"]), args)
        })
        .collect()
}

#[test]
fn a_conversation_reaches_every_provider_from_every_format() {
    for format in FORMATS {
        let request = request(format);
        assert_eq!(request.dropped, Vec::<String>::new(), "{format:?}");
        for kind in PROVIDERS {
            let mut target = Target::new(kind, "https://provider.test", Some("k".into()), "real");
            if kind == ProviderKind::Azure {
                target = target.with_deployment("real", "2024-12-01-preview");
            }
            let sent = build_request(&target, &request).unwrap();
            let mut body: Value = serde_json::from_slice(&sent.body).unwrap();
            if kind == ProviderKind::Azure {
                assert!(sent.url.contains("/deployments/real/"), "{}", sent.url);
                assert_eq!(body.get("model"), None, "{body}");
                body["model"] = json!("real");
            }
            let at = format!("{format:?} to {kind:?}: {body}");
            if kind == ProviderKind::Gemini {
                // No client speaks this format, so the parts are checked one by one.
                assert_eq!(
                    sent.url,
                    "https://provider.test/v1beta/models/real:streamGenerateContent?alt=sse"
                );
                assert_eq!(body["systemInstruction"]["parts"][0]["text"], "be brief");
                let contents = &body["contents"];
                assert_eq!(contents[0]["parts"][0]["text"], "where is this?", "{at}");
                let image = &contents[0]["parts"][1]["inlineData"];
                assert_eq!(image["mimeType"], "image/png", "{at}");
                assert_eq!(image["data"], "iVBORw0KGgo=", "{at}");
                let call = &contents[1]["parts"][1]["functionCall"];
                assert_eq!(call["args"], json!({"city": "Rome"}), "{at}");
                let result = &contents[2]["parts"][1]["functionResponse"];
                assert_eq!(result["name"], "look", "{at}");
                assert!(result.to_string().contains("arena"), "{at}");
                assert_eq!(body["generationConfig"]["maxOutputTokens"], 64, "{at}");
                let tool = &body["tools"][0]["functionDeclarations"][0];
                assert_eq!(tool["name"], "look", "{at}");
                continue;
            }
            assert_eq!(body["model"], "real", "{at}");
            assert_eq!(body["stream"], true, "{at}");
            // Sent in the provider's own format, the conversation reads back as the same request.
            let own = match kind {
                ProviderKind::OpenAi | ProviderKind::Azure => {
                    assert_eq!(body["messages"][2]["tool_calls"][1]["id"], "c2", "{at}");
                    assert_eq!(body["messages"][1]["content"][1]["image_url"]["url"], IMAGE);
                    assert_eq!(body["messages"][4]["content"], "arena", "{at}");
                    ClientFormat::OpenAiChat
                }
                ProviderKind::Responses => {
                    assert_eq!(body["store"], false, "{at}");
                    let image = &body["input"][1]["content"][1];
                    assert_eq!(image["image_url"], IMAGE, "{at}");
                    assert_eq!(body["input"][3]["call_id"], "c2", "{at}");
                    assert_eq!(body["input"][5]["output"], "arena", "{at}");
                    ClientFormat::Responses
                }
                _ => {
                    assert_eq!(body["messages"][1]["content"][1]["id"], "c2", "{at}");
                    let image = &body["messages"][0]["content"][1]["source"];
                    assert_eq!(image["data"], "iVBORw0KGgo=", "{at}");
                    assert_eq!(
                        body["messages"][2]["content"][1]["tool_use_id"], "c2",
                        "{at}"
                    );
                    ClientFormat::Anthropic
                }
            };
            let back = parse_request(own, body.to_string().as_bytes()).unwrap();
            assert_eq!(back.messages, request.messages, "{at}");
            assert_eq!(back.max_tokens, Some(64), "{at}");
            assert_eq!(back.tools.len(), 1, "{at}");
            assert_eq!(back.tools[0].parameters, request.tools[0].parameters);
        }
    }
}

#[test]
fn a_whole_answer_keeps_its_text_calls_reason_and_counts() {
    let openai = json!({"id": "c", "model": "real", "choices": [{"finish_reason": "tool_calls", "message": {
        "role": "assistant", "content": "Let me check.", "tool_calls": [
            {"id": "a", "type": "function", "function": {"name": "f", "arguments": "{\"x\":1}"}},
            {"id": "b", "type": "function", "function": {"name": "g", "arguments": "{}"}}]}}],
        "usage": {"prompt_tokens": 20, "completion_tokens": 30}});
    let anthropic = json!({"id": "m", "model": "real", "stop_reason": "tool_use", "content": [
        {"type": "text", "text": "Let me check."},
        {"type": "tool_use", "id": "a", "name": "f", "input": {"x": 1}},
        {"type": "tool_use", "id": "b", "name": "g", "input": {}}],
        "usage": {"input_tokens": 20, "output_tokens": 30}});
    let responses = json!({"id": "r", "model": "real", "status": "completed", "output": [
        {"type": "message", "role": "assistant", "content": [
            {"type": "output_text", "text": "Let me check."}]},
        {"type": "function_call", "call_id": "a", "name": "f", "arguments": "{\"x\":1}"},
        {"type": "function_call", "call_id": "b", "name": "g", "arguments": "{}"}],
        "usage": {"input_tokens": 20, "output_tokens": 30}});
    let gemini = json!({"responseId": "g", "modelVersion": "real", "candidates": [{"finishReason": "STOP",
        "content": {"role": "model", "parts": [
            {"text": "Let me check."},
            {"functionCall": {"name": "f", "args": {"x": 1}}},
            {"functionCall": {"name": "g", "args": {}}}]}}],
        "usageMetadata": {"promptTokenCount": 20, "candidatesTokenCount": 30}});
    for (kind, body) in [
        (ProviderKind::OpenAi, openai),
        (ProviderKind::Anthropic, anthropic),
        (ProviderKind::Responses, responses),
        (ProviderKind::Gemini, gemini),
    ] {
        let answer = parse_response(kind, 200, body.to_string().as_bytes()).unwrap();
        for format in FORMATS {
            let out = write_response(format, &answer, &reply(format)).unwrap();
            let v: Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(v["id"], "id-1", "{format:?}: {v}");
            let own = match format {
                ClientFormat::OpenAiChat => ProviderKind::OpenAi,
                ClientFormat::Anthropic => ProviderKind::Anthropic,
                _ => {
                    assert_eq!(v["status"], "completed", "{v}");
                    assert_eq!(v["output"][0]["content"][0]["text"], "Let me check.");
                    assert_eq!(calls_in_responses(&v["output"]).len(), 2, "{v}");
                    assert_eq!(v["usage"]["input_tokens"], 20, "{v}");
                    assert_eq!(v["usage"]["output_tokens"], 30, "{v}");
                    ProviderKind::Responses
                }
            };
            let back = parse_response(own, 200, &out).unwrap();
            assert_eq!(back.content, answer.content, "{format:?}");
            assert_eq!(
                back.finish_reason,
                Some(FinishReason::ToolCalls),
                "{format:?}"
            );
            assert_eq!(back.usage, answer.usage, "{format:?}");
            let args = |calls: &[sarathi_provider::wire::types::ToolCall]| -> Vec<(String, String, Value)> {
                calls
                    .iter()
                    .map(|c| (c.id.clone(), c.name.clone(), serde_json::from_str(&c.arguments).unwrap()))
                    .collect()
            };
            assert_eq!(
                args(&back.tool_calls),
                args(&answer.tool_calls),
                "{format:?}"
            );
        }
    }
}

#[test]
fn a_stream_keeps_its_text_and_parallel_calls() {
    for kind in PROVIDERS {
        let given = events(kind, stream_fixture(kind));
        assert_eq!(calls_of(&given).len(), 2);
        for format in FORMATS {
            let out = relay(format, kind, [stream_fixture(kind)]);
            let own = match format {
                ClientFormat::OpenAiChat => ProviderKind::OpenAi,
                ClientFormat::Anthropic => ProviderKind::Anthropic,
                _ => {
                    let events = written(&out);
                    let (_, done) = events.last().unwrap();
                    assert_eq!(done["type"], "response.completed", "{done}");
                    let output = &done["response"]["output"];
                    assert_eq!(calls_in_responses(output), calls_of(&given));
                    for (i, (e, v)) in events.iter().enumerate() {
                        assert_eq!(v["sequence_number"], i, "{v}");
                        assert_eq!(e.event.as_deref(), v["type"].as_str());
                    }
                    ProviderKind::Responses
                }
            };
            let back = events(own, &out);
            assert_eq!(text_of(&back), text_of(&given), "{format:?} {kind:?}");
            assert_eq!(calls_of(&back), calls_of(&given), "{format:?} {kind:?}");
            let done = back.last().unwrap();
            assert!(
                matches!(
                    done,
                    StreamEvent::Done {
                        finish_reason: Some(FinishReason::ToolCalls),
                        ..
                    }
                ),
                "{format:?} {kind:?}: {done:?}"
            );
        }
    }
}

#[test]
fn a_stream_may_be_cut_at_every_byte() {
    for kind in PROVIDERS {
        let bytes = stream_fixture(kind);
        for format in FORMATS {
            let whole = relay(format, kind, [bytes]);
            for at in 0..=bytes.len() {
                let (a, b) = bytes.split_at(at);
                assert!(
                    relay(format, kind, [a, b]) == whole,
                    "{format:?} {kind:?} at {at}"
                );
            }
            assert!(relay(format, kind, bytes.chunks(1)) == whole);
        }
    }
}

#[test]
fn a_stream_that_stops_early_ends_with_an_error() {
    for kind in PROVIDERS {
        let bytes = stream_fixture(kind);
        let whole: Vec<usize> = (0..bytes.len())
            .filter(|&at| {
                let read = events(kind, &bytes[..at]);
                !read.iter().any(|e| matches!(e, StreamEvent::Done { .. }))
            })
            .collect();
        assert!(whole.len() > 100);
        for format in FORMATS {
            for &at in &whole {
                let out = relay(format, kind, [&bytes[..at]]);
                let message = last_error(format, &out);
                assert_eq!(message, "the provider's answer stopped before its end");
            }
        }
    }
}

#[test]
fn a_provider_error_in_the_middle_ends_the_stream_with_that_error() {
    let openai = "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"},\"finish_reason\":null}]}\n\n\
        data: {\"error\":{\"message\":\"over \\\"capacity\\\"\",\"type\":\"server_error\"}}\n\n\
        data: {\"choices\":[{\"delta\":{\"content\":\"late\"},\"finish_reason\":null}]}\n\n";
    let anthropic = "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n\
        event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"over \\\"capacity\\\"\"}}\n\n\
        data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"late\"}}\n\n";
    let responses = "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"Hi\"}\n\n\
        event: error\ndata: {\"type\":\"error\",\"code\":\"server_error\",\"message\":\"over \\\"capacity\\\"\"}\n\n\
        data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"late\"}\n\n";
    let gemini = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hi\"}]}}]}\n\n\
        data: {\"error\":{\"code\":503,\"message\":\"over \\\"capacity\\\"\",\"status\":\"UNAVAILABLE\"}}\n\n\
        data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"late\"}]},\"finishReason\":\"STOP\"}]}\n\n";
    for (kind, bytes) in [
        (ProviderKind::OpenAi, openai),
        (ProviderKind::Anthropic, anthropic),
        (ProviderKind::Responses, responses),
        (ProviderKind::Gemini, gemini),
    ] {
        for format in FORMATS {
            for chunks in [vec![bytes.as_bytes()], bytes.as_bytes().chunks(1).collect()] {
                let out = relay(format, kind, chunks);
                let message = last_error(format, &out);
                assert!(
                    message.contains("over \"capacity\""),
                    "{format:?}: {message}"
                );
                let text = String::from_utf8(out).unwrap();
                assert!(text.contains("Hi"), "{format:?}: {text}");
                assert!(!text.contains("late"), "{format:?}: {text}");
            }
        }
    }
}

#[test]
fn events_in_an_impossible_order_end_the_stream_with_an_error() {
    let start = || StreamEvent::ToolCallStart {
        index: 0,
        id: "a".into(),
        name: "f".into(),
    };
    let part = |index| StreamEvent::ToolCallDelta {
        index,
        arguments: "{}".into(),
    };
    for format in FORMATS {
        for order in [
            vec![part(0)],
            vec![start(), start()],
            vec![start(), part(1)],
        ] {
            let mut stream = ResponseStream::new(format, reply(format));
            let mut out: Vec<u8> = order.iter().flat_map(|e| stream.push(e)).collect();
            assert!(last_error(format, &out).contains("wrong order"));
            let length = out.len();
            out.extend(stream.push(&StreamEvent::Delta { text: "x".into() }));
            out.extend(stream.fail("again"));
            out.extend(stream.finish());
            assert_eq!(out.len(), length, "{format:?}: written after the end");
        }
    }
}

#[test]
fn an_error_has_the_shape_of_the_format() {
    for format in FORMATS {
        for status in [400, 401, 403, 404, 429, 500, 502, 503] {
            let out = write_error(format, status, "no \"luck\"\n");
            let v: Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(v["error"]["message"], "no \"luck\"\n", "{format:?}");
            assert!(v["error"]["type"].is_string(), "{format:?}");
        }
    }
}

#[test]
fn counts_that_were_not_reported_are_not_written_as_zero() {
    let none = br#"{"id":"c","model":"m","choices":[{"message":{"content":"hi"},"finish_reason":"stop"}]}"#;
    let answer = parse_response(ProviderKind::OpenAi, 200, none).unwrap();
    for format in FORMATS {
        let out = write_response(format, &answer, &reply(format)).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        for name in [
            "input_tokens",
            "output_tokens",
            "prompt_tokens",
            "completion_tokens",
        ] {
            assert!(v["usage"][name].is_null(), "{format:?}: {v}");
        }
    }
}

#[test]
fn a_broken_or_hostile_body_is_an_error_without_its_text() {
    let deep = format!("{{\"model\":\"m\",\"messages\":{}", "[".repeat(100_000));
    for format in FORMATS {
        for body in [
            "",
            "[]",
            "{\"private-words\"",
            "{\"model\":private-words}",
            &deep,
        ] {
            let e = parse_request(format, body.as_bytes()).unwrap_err();
            assert!(!format!("{e} {e:?}").contains("private"), "{e:?}");
        }
    }
}

#[test]
fn estimates_count_text_items_and_images() {
    assert_eq!(text_tokens(""), 0);
    assert_eq!(text_tokens("abcd"), 1);
    assert_eq!(text_tokens("abcde"), 2);
    assert_eq!(text_tokens("日本語"), 3);
    // The same conversation costs the same, whichever format it came in.
    let counts: Vec<u64> = FORMATS.map(|f| request_tokens(&request(f))).to_vec();
    assert!(counts.iter().all(|c| *c == counts[0]), "{counts:?}");
    // system 6, question and image 4 + 4 + 1600, two calls 4 + 9 + 9, two results 6 + 6, tool 4 + 1 + 2 + 15
    assert_eq!(counts[0], 1_670);
    let of = |body: Value| {
        let body = body.to_string();
        request_tokens(&parse_request(ClientFormat::OpenAiChat, body.as_bytes()).unwrap())
    };
    let message = |m: Value| of(json!({"model": "m", "messages": [m]}));
    assert_eq!(message(json!({"role": "user", "content": "abcde"})), 4 + 2);
    assert_eq!(
        message(json!({"role": "user", "content": "abcde", "name": "bob"})),
        4 + 2 + 1
    );
    assert_eq!(
        message(json!({"role": "user", "content": [
            {"type": "image_url", "image_url": {"url": IMAGE}}]})),
        4 + 1_600
    );
    assert_eq!(
        message(json!({"role": "assistant", "content": null, "tool_calls": [
            {"id": "c1", "type": "function", "function": {"name": "abcde", "arguments": "{}"}}]})),
        4 + (4 + 2 + 1)
    );
    let tool = json!({"type": "function", "function": {
        "name": "abcde", "description": "abcd", "parameters": {"type": "object"}}});
    assert_eq!(
        of(
            json!({"model": "m", "messages": [{"role": "user", "content": "abcd"}], "tools": [tool]})
        ),
        (4 + 1) + (4 + 2 + 1 + 5)
    );
    let empty = ChatRequest::new("m", Vec::new());
    assert_eq!(request_tokens(&empty), 0);
}

#[test]
fn an_answer_that_is_too_large_ends_with_an_error() {
    let text = |bytes: usize| StreamEvent::Delta {
        text: "x".repeat(bytes),
    };
    let start = |index: u32| StreamEvent::ToolCallStart {
        index,
        id: "a".into(),
        name: "f".into(),
    };
    for format in FORMATS {
        // 32 MiB pass, in text and arguments together; one byte more does not.
        let mut stream = ResponseStream::new(format, reply(format));
        let _ = stream.push(&text((32 << 20) - 1024));
        let _ = stream.push(&start(0));
        let _ = stream.push(&StreamEvent::ToolCallDelta {
            index: 0,
            arguments: "1".repeat(1022),
        });
        let out = stream.push(&text(1));
        assert!(last_error(format, &out).contains("too large"), "{format:?}");
        assert!(stream.push(&text(1)).is_empty());
        assert!(stream.finish().is_empty());

        let mut stream = ResponseStream::new(format, reply(format));
        for index in 0..1024 {
            let out = String::from_utf8(stream.push(&start(index))).unwrap();
            assert!(!out.contains("too large"), "{format:?}: {index}");
        }
        let out = stream.push(&start(1024));
        assert!(last_error(format, &out).contains("too large"), "{format:?}");
    }
}
