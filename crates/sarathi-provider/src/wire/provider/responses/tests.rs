// SPDX-License-Identifier: Apache-2.0
//! The Responses provider: what is sent, what is refused by name, and what is read back.

use serde_json::{Value, json};

use super::*;
use crate::wire::ingress::{ClientFormat, parse_request};
use crate::wire::provider::{ProviderKind, StreamDecoder, build_request, parse_response};
use crate::wire::types::ImageSource;

const KEY: &str = "marker-secret-key";
const STREAM: &[u8] = include_bytes!("../../../../tests/fixtures/responses/stream_tool_calls.txt");

fn target() -> Target {
    Target::new(
        ProviderKind::Responses,
        "https://api.example/v1/",
        Some(KEY.into()),
        "real",
    )
}

fn sent(req: &ChatRequest) -> Value {
    serde_json::from_slice(&build_request(&target(), req).unwrap().body).unwrap()
}

fn request(messages: Vec<Message>) -> ChatRequest {
    ChatRequest::new("alias", messages)
}

fn call(id: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: "look".into(),
        arguments: r#"{"city":"Paris"}"#.into(),
    }
}

fn tool(strict: Option<bool>) -> Tool {
    Tool {
        name: "look".into(),
        description: Some("looks".into()),
        parameters: json!({"type": "object"}),
        strict,
        freeform: false,
    }
}

fn image() -> Part {
    Part::Image(ImageSource::Url("https://img.example/a.png".into()))
}

fn full_request() -> ChatRequest {
    let mut user = Message::text(Role::User, "where?");
    user.content.push(image());
    let mut calls = Message::text(Role::Assistant, "let me look");
    calls.tool_calls = vec![call("c1"), call("c2")];
    let mut result = Message::text(Role::Tool, "tower");
    result.tool_call_id = Some("c1".into());
    let mut second = Message::text(Role::Tool, "arena");
    second.tool_call_id = Some("c2".into());
    let mut req = request(vec![
        Message::text(Role::System, "be brief"),
        user,
        calls,
        result,
        second,
    ]);
    req.max_tokens = Some(64);
    req.temperature = Some(0.5);
    req.top_p = Some(0.25);
    req.stream = true;
    req.tools = vec![tool(Some(true))];
    req.tool_choice = Some(ToolChoice::Tool("look".into()));
    req.parallel_tool_calls = Some(false);
    req.reasoning_effort = Some("low".into());
    req
}

#[test]
fn a_call_goes_to_the_responses_path_and_stores_nothing() {
    let http = build_request(&target(), &full_request()).unwrap();
    assert_eq!(http.method, "POST");
    assert_eq!(http.url, "https://api.example/v1/responses");
    assert!(
        http.headers
            .contains(&("authorization".into(), format!("Bearer {KEY}")))
    );
    assert!(!String::from_utf8(http.body.clone()).unwrap().contains(KEY));
    let body: Value = serde_json::from_slice(&http.body).unwrap();
    assert_eq!(
        body,
        json!({
            "model": "real", "store": false, "stream": true,
            "max_output_tokens": 64, "temperature": 0.5, "top_p": 0.25,
            "reasoning": {"effort": "low"},
            "parallel_tool_calls": false,
            "tool_choice": {"type": "function", "name": "look"},
            "tools": [{"type": "function", "name": "look", "description": "looks",
                "parameters": {"type": "object"}, "strict": true}],
            "input": [
                {"type": "message", "role": "system", "content": [{"type": "input_text", "text": "be brief"}]},
                {"type": "message", "role": "user", "content": [
                    {"type": "input_text", "text": "where?"},
                    {"type": "input_image", "image_url": "https://img.example/a.png"}]},
                {"type": "message", "role": "assistant", "content": [
                    {"type": "output_text", "text": "let me look"}]},
                {"type": "function_call", "call_id": "c1", "name": "look", "arguments": "{\"city\":\"Paris\"}"},
                {"type": "function_call", "call_id": "c2", "name": "look", "arguments": "{\"city\":\"Paris\"}"},
                {"type": "function_call_output", "call_id": "c1", "output": "tower"},
                {"type": "function_call_output", "call_id": "c2", "output": "arena"}]
        })
    );
}

#[test]
fn what_is_sent_reads_back_as_the_same_request() {
    let req = full_request();
    let body = sent(&req).to_string();
    let back = parse_request(ClientFormat::Responses, body.as_bytes()).unwrap();
    assert_eq!(back.messages, req.messages);
    assert_eq!(back.tools, req.tools);
    assert_eq!(back.tool_choice, req.tool_choice);
    assert_eq!(back.max_tokens, req.max_tokens);
    assert_eq!(back.reasoning_effort, req.reasoning_effort);
    assert_eq!(back.parallel_tool_calls, req.parallel_tool_calls);
}

#[test]
fn a_tool_that_does_not_say_strict_is_sent_as_not_strict() {
    let mut req = request(vec![Message::text(Role::User, "hi")]);
    req.tools = vec![tool(None)];
    assert_eq!(sent(&req)["tools"][0]["strict"], false);
    assert_eq!(sent(&req).get("tool_choice"), None);
}

#[test]
fn an_empty_text_beside_calls_is_not_sent() {
    let mut calls = Message::text(Role::Assistant, "");
    calls.tool_calls = vec![call("c1")];
    let body = sent(&request(vec![Message::text(Role::User, "hi"), calls]));
    assert_eq!(body["input"].as_array().unwrap().len(), 2, "{body}");
    assert_eq!(body["input"][1]["type"], "function_call");
}

#[test]
fn an_answer_format_goes_under_text() {
    let mut req = request(vec![Message::text(Role::User, "hi")]);
    req.response_format = Some(ResponseFormat::JsonObject);
    assert_eq!(
        sent(&req)["text"],
        json!({"format": {"type": "json_object"}})
    );
    req.response_format = Some(ResponseFormat::JsonSchema {
        name: "n".into(),
        schema: json!({"type": "object"}),
        strict: Some(true),
        description: None,
    });
    assert_eq!(
        sent(&req)["text"],
        json!({"format": {"type": "json_schema", "name": "n", "schema": {"type": "object"}, "strict": true}})
    );
}

#[test]
fn what_the_api_cannot_express_is_refused_by_name() {
    let refused = |req: &ChatRequest, word: &str| match build_request(&target(), req) {
        Err(TranslateError::Unsupported(m)) => assert!(m.contains(word), "{m}"),
        other => panic!("{word}: {other:?}"),
    };
    let mut stop = request(vec![Message::text(Role::User, "hi")]);
    stop.stop = Some(vec!["END".into()]);
    refused(&stop, "stop sequences");
    stop.stop = Some(vec![]);
    assert!(build_request(&target(), &stop).is_ok());

    let mut named = Message::text(Role::User, "hi");
    named.name = Some("ann".into());
    refused(&request(vec![named]), "'name'");

    let mut said = Message::text(Role::Assistant, "see");
    said.content.push(image());
    refused(&request(vec![said]), "images in assistant messages");

    let mut result = Message::text(Role::Tool, "see");
    result.tool_call_id = Some("c1".into());
    result.content.push(image());
    refused(&request(vec![result]), "images in tool results");

    let orphan = request(vec![Message::text(Role::Tool, "x")]);
    assert!(matches!(
        build_request(&target(), &orphan),
        Err(TranslateError::InvalidRequest(_))
    ));
}

fn read(body: &Value) -> Result<ChatResponse, TranslateError> {
    parse_response(ProviderKind::Responses, 200, body.to_string().as_bytes())
}

#[test]
fn a_whole_answer_is_read_and_reasoning_is_left_out() {
    let answer = read(&json!({
        "id": "r", "model": "m", "status": "completed", "error": null,
        "output": [
            {"type": "reasoning", "summary": [{"type": "summary_text", "text": "secret thought"}]},
            {"type": "message", "content": [
                {"type": "output_text", "text": "a"}, {"type": "output_text", "text": "b"}]},
            {"type": "function_call", "call_id": "c1", "name": "f", "arguments": "{\"x\":1}"}],
        "usage": {"input_tokens": 20, "input_tokens_details": {"cached_tokens": 5},
            "output_tokens": 30, "output_tokens_details": {"reasoning_tokens": 7}}
    }))
    .unwrap();
    assert_eq!((answer.id.as_str(), answer.model.as_str()), ("r", "m"));
    assert_eq!(answer.content, "ab");
    assert_eq!(answer.finish_reason, Some(FinishReason::ToolCalls));
    assert_eq!(answer.tool_calls[0].arguments, r#"{"x":1}"#);
    let usage = answer.usage.unwrap();
    assert_eq!(usage.input_tokens, Some(15));
    assert_eq!(usage.cache_read_input_tokens, Some(5));
    assert_eq!(usage.cache_write_input_tokens, None);
    assert_eq!(usage.output_tokens, Some(30));
    assert_eq!(usage.reasoning_tokens, Some(7));
}

#[test]
fn an_answer_says_why_it_ended() {
    let ended = |status: &str, reason: Value, part: Value| {
        read(&json!({"id": "r", "model": "m", "status": status,
            "incomplete_details": reason,
            "output": [{"type": "message", "content": [part]}]}))
        .unwrap()
    };
    let text = || json!({"type": "output_text", "text": "t"});
    for (status, reason, expected) in [
        ("completed", Value::Null, Some(FinishReason::Stop)),
        (
            "incomplete",
            json!({"reason": "max_output_tokens"}),
            Some(FinishReason::Length),
        ),
        (
            "incomplete",
            json!({"reason": "content_filter"}),
            Some(FinishReason::ContentFilter),
        ),
        ("incomplete", json!({"reason": "new"}), None),
        ("new", Value::Null, None),
    ] {
        let answer = ended(status, reason, text());
        assert_eq!(answer.finish_reason, expected, "{status}");
        assert_eq!(answer.usage, None, "counts that were not reported");
    }
    let refusal = json!({"type": "refusal", "refusal": "no"});
    let answer = ended("completed", Value::Null, refusal);
    assert_eq!(answer.content, "no");
    assert_eq!(answer.finish_reason, Some(FinishReason::ContentFilter));
}

#[test]
fn a_failed_or_unreadable_answer_is_an_error() {
    let failed = |code: &str| {
        read(
            &json!({"id": "r", "model": "m", "status": "failed", "output": [],
            "error": {"code": code, "message": "went wrong"}}),
        )
        .unwrap_err()
    };
    for (code, status) in [("server_error", 502), ("invalid_api_key", 401)] {
        assert_eq!(
            failed(code),
            TranslateError::Provider {
                status,
                retryable: false,
                message: "went wrong".into()
            }
        );
    }
    for body in [
        json!({}),
        json!({"id": "r", "model": "m"}),
        json!({"id": "r", "model": "m", "output": [{"type": "function_call", "name": "f"}]}),
        json!({"id": "r", "model": "m", "output": [{"type": "function_call", "name": "f", "call_id": ""}]}),
    ] {
        assert!(
            matches!(read(&body), Err(TranslateError::Malformed(_))),
            "{body}"
        );
    }
    assert!(matches!(
        parse_response(ProviderKind::Responses, 200, b"{"),
        Err(TranslateError::Malformed(_))
    ));
}

/// The events of a stream of `data` lines without event names, and the error that ended it.
fn stream(events: &[Value]) -> (Vec<StreamEvent>, Option<TranslateError>) {
    let text: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    let mut decoder = StreamDecoder::new(ProviderKind::Responses);
    match decoder.feed(text.as_bytes()) {
        Ok(events) => (events, decoder.take_error()),
        Err(e) => (vec![], Some(e)),
    }
}

fn added(at: u32, id: &str) -> Value {
    json!({"type": "response.output_item.added", "output_index": at,
        "item": {"type": "function_call", "call_id": id, "name": "f", "arguments": ""}})
}

fn completed() -> Value {
    json!({"type": "response.completed", "response": {"status": "completed"}})
}

fn start(index: u32, id: &str) -> StreamEvent {
    StreamEvent::ToolCallStart {
        index,
        id: id.into(),
        name: "f".into(),
    }
}

fn piece(index: u32, arguments: &str) -> StreamEvent {
    StreamEvent::ToolCallDelta {
        index,
        arguments: arguments.into(),
    }
}

fn done(finish_reason: Option<FinishReason>) -> StreamEvent {
    StreamEvent::Done {
        finish_reason,
        usage: None,
    }
}

#[test]
fn a_stream_is_read_the_same_when_cut_at_every_byte() {
    let whole = StreamDecoder::new(ProviderKind::Responses)
        .feed(STREAM)
        .unwrap();
    let text: String = whole
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Delta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Let me check é.");
    let Some(StreamEvent::Done {
        finish_reason,
        usage: Some(usage),
    }) = whole.last()
    else {
        panic!("{whole:?}");
    };
    assert_eq!(*finish_reason, Some(FinishReason::ToolCalls));
    assert_eq!(usage.input_tokens, Some(16));
    assert_eq!(usage.cache_read_input_tokens, Some(4));
    for at in 0..=STREAM.len() {
        let mut decoder = StreamDecoder::new(ProviderKind::Responses);
        let mut events = decoder.feed(&STREAM[..at]).unwrap();
        events.extend(decoder.feed(&STREAM[at..]).unwrap());
        assert_eq!(events, whole, "cut at {at}");
    }
}

#[test]
fn calls_whose_pieces_are_mixed_stay_apart() {
    let delta = |at: u32, text: &str| json!({"type": "response.function_call_arguments.delta", "output_index": at, "delta": text});
    let (events, error) = stream(&[
        added(1, "a"),
        added(3, "b"),
        delta(3, "{\"y\""),
        delta(1, "{}"),
        delta(3, ":2}"),
        completed(),
    ]);
    assert_eq!(error, None);
    assert_eq!(
        events,
        [
            start(0, "a"),
            start(1, "b"),
            piece(1, "{\"y\""),
            piece(0, "{}"),
            piece(1, ":2}"),
            done(Some(FinishReason::ToolCalls)),
        ]
    );
}

#[test]
fn arguments_that_come_only_whole_are_sent_once() {
    let whole = json!({"type": "response.function_call_arguments.done", "output_index": 0, "arguments": "{\"x\":1}"});
    let item = json!({"type": "response.output_item.done", "output_index": 0,
        "item": {"type": "function_call", "call_id": "a", "name": "f", "arguments": "{\"x\":1}"}});
    for given in [
        vec![added(0, "a"), whole.clone(), completed()],
        vec![added(0, "a"), item.clone(), completed()],
        vec![added(0, "a"), whole, item, completed()],
    ] {
        let (events, error) = stream(&given);
        assert_eq!(error, None);
        assert_eq!(
            events,
            [
                start(0, "a"),
                piece(0, "{\"x\":1}"),
                done(Some(FinishReason::ToolCalls))
            ]
        );
    }
}

#[test]
fn a_streamed_refusal_or_limit_is_the_reason() {
    let (events, _) = stream(&[
        json!({"type": "response.refusal.delta", "output_index": 0, "delta": "no"}),
        completed(),
    ]);
    assert_eq!(
        events,
        [
            StreamEvent::Delta { text: "no".into() },
            done(Some(FinishReason::ContentFilter))
        ]
    );
    let (events, _) = stream(&[json!({"type": "response.incomplete", "response": {
        "status": "incomplete", "incomplete_details": {"reason": "max_output_tokens"}}})]);
    assert_eq!(events, [done(Some(FinishReason::Length))]);
}

#[test]
fn a_stream_error_has_the_providers_message_in_every_shape() {
    let flat = json!({"type": "error", "code": "server_error", "message": "went wrong"});
    let nested =
        json!({"type": "error", "error": {"code": "server_error", "message": "went wrong"}});
    let failed = json!({"type": "response.failed", "response": {"status": "failed",
        "error": {"code": "server_error", "message": "went wrong"}}});
    let key = json!({"type": "error", "code": "invalid_api_key", "message": "went wrong"});
    for (event, status) in [(flat, 502), (nested, 502), (failed, 502), (key, 401)] {
        let (events, error) = stream(std::slice::from_ref(&event));
        assert_eq!(events, vec![], "{event}");
        assert_eq!(
            error,
            Some(TranslateError::Provider {
                status,
                retryable: false,
                message: "went wrong".into()
            }),
            "{event}"
        );
    }
}

#[test]
fn a_stream_with_calls_out_of_order_is_malformed() {
    let orphan =
        json!({"type": "response.function_call_arguments.delta", "output_index": 7, "delta": "{}"});
    let no_index = json!({"type": "response.function_call_arguments.delta", "delta": "{}"});
    let huge = json!({"type": "response.output_item.added", "output_index": 4_294_967_296_u64,
        "item": {"type": "function_call", "call_id": "a", "name": "f"}});
    for given in [
        vec![orphan],
        vec![no_index],
        vec![huge],
        vec![added(0, "a"), added(0, "b")],
        vec![added(0, "")],
    ] {
        let (_, error) = stream(&given);
        assert!(
            matches!(error, Some(TranslateError::Malformed(_))),
            "{given:?}: {error:?}"
        );
    }
}
