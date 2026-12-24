// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::wire::error::TranslateError;
use crate::wire::types::*;

fn reply(id: &str, model: &str, created: u64) -> Reply {
    let request = ChatRequest {
        model: model.into(),
        ..ChatRequest::default()
    };
    Reply::new(&request, id, created)
}

fn render_response(r: &ChatResponse, created: u64) -> Value {
    super::render_response(r, &reply("id1", "m", created))
}

fn render_stream_event(ev: &StreamEvent, id: &str, model: &str, created: u64) -> String {
    render_event(ev, &reply(id, model, created), false)
}

#[test]
fn reasoning_effort_is_parsed_and_checked() {
    let body = |v: &str| {
        format!(
            r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],"reasoning_effort":{v}}}"#
        )
    };
    for e in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
        let r = parse_request(body(&format!("\"{e}\"")).as_bytes()).unwrap();
        assert_eq!(r.reasoning_effort.as_deref(), Some(e));
    }
    assert_eq!(
        parse_request(body("null").as_bytes())
            .unwrap()
            .reasoning_effort,
        None
    );
    for bad in ["\"loud\"", "3", "true"] {
        assert!(
            matches!(parse_request(body(bad).as_bytes()), Err(TranslateError::InvalidRequest(m)) if m.contains("reasoning_effort")),
            "{bad}"
        );
    }
}

#[test]
fn parses_minimal_request() {
    let body = br#"{"model":"openai/gpt-4o","messages":[{"role":"user","content":"hi"}]}"#;
    let req = parse_request(body).unwrap();
    assert_eq!(req.model, "openai/gpt-4o");
    assert_eq!(req.messages.len(), 1);
    assert_eq!(req.messages[0].role, Role::User);
    assert_eq!(req.messages[0].joined_text(), "hi");
    assert!(!req.stream);
}

#[test]
fn parses_text_parts_and_single_stop() {
    let body = br#"{"model":"m","stream":true,"stop":"END","max_completion_tokens":9,
        "messages":[{"role":"developer","content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}]}"#;
    let req = parse_request(body).unwrap();
    assert_eq!(req.messages[0].role, Role::System);
    assert_eq!(
        req.messages[0].content,
        vec![Part::Text("a".into()), Part::Text("b".into())]
    );
    assert_eq!(req.stop, Some(vec!["END".to_string()]));
    assert_eq!(req.max_tokens, Some(9));
    assert!(req.stream);
}

fn req_with_tools(extra: &str) -> String {
    format!(r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],{extra}}}"#)
}

#[test]
fn strict_must_be_a_boolean() {
    let body =
        req_with_tools(r#""tools":[{"type":"function","function":{"name":"a","strict":"yes"}}]"#);
    assert_eq!(
        parse_request(body.as_bytes()).unwrap_err(),
        TranslateError::InvalidRequest("tool function 'strict' must be a boolean".into())
    );
}

#[test]
fn parses_tools_and_tool_choice() {
    let body = req_with_tools(
        r#""tools":[
          {"type":"function","function":{"name":"a","description":"does a","parameters":{"type":"object","properties":{"x":{"type":"string"}}},"strict":true}},
          {"type":"function","function":{"name":"b"}}],
          "tool_choice":"required","parallel_tool_calls":false"#,
    );
    let req = parse_request(body.as_bytes()).unwrap();
    assert_eq!(req.tools.len(), 2);
    assert_eq!(req.tools[0].name, "a");
    assert_eq!(req.tools[0].description.as_deref(), Some("does a"));
    assert_eq!(req.tools[0].parameters["properties"]["x"]["type"], "string");
    assert_eq!(req.tools[0].strict, Some(true));
    assert_eq!(req.tools[1].strict, None);
    assert_eq!(req.tools[1].name, "b");
    assert_eq!(req.tools[1].description, None);
    assert_eq!(req.tools[1].parameters, json!({"type":"object"}));
    assert_eq!(req.tool_choice, Some(ToolChoice::Required));
    assert_eq!(req.parallel_tool_calls, Some(false));

    for (wire, want) in [
        (r#""auto""#, ToolChoice::Auto),
        (r#""none""#, ToolChoice::None),
        (r#""required""#, ToolChoice::Required),
        (
            r#"{"type":"function","function":{"name":"b"}}"#,
            ToolChoice::Tool("b".into()),
        ),
    ] {
        let req =
            parse_request(req_with_tools(&format!(r#""tool_choice":{wire}"#)).as_bytes()).unwrap();
        assert_eq!(req.tool_choice, Some(want), "{wire}");
    }
    let plain = parse_request(req_with_tools(r#""tool_choice":null"#).as_bytes()).unwrap();
    assert!(plain.tools.is_empty());
    assert_eq!(plain.tool_choice, None);
    assert_eq!(plain.parallel_tool_calls, None);
}

#[test]
fn parses_a_tool_conversation() {
    let args1 = "{\\\"a\\\": 1,  \\\"b\\\":[ ]}";
    let body = format!(
        r#"{{"model":"m","messages":[
        {{"role":"user","content":"go"}},
        {{"role":"assistant","content":null,"tool_calls":[
          {{"id":"c1","type":"function","function":{{"name":"f","arguments":"{args1}"}}}},
          {{"id":"c2","type":"function","function":{{"name":"g","arguments":"{{}}"}}}}]}},
        {{"role":"tool","tool_call_id":"c1","content":"r1"}},
        {{"role":"tool","tool_call_id":"c2","content":[{{"type":"text","text":"r"}},{{"type":"text","text":"2"}}]}},
        {{"role":"user","content":"thanks"}}]}}"#
    );
    let req = parse_request(body.as_bytes()).unwrap();
    assert_eq!(req.messages.len(), 5);
    let a = &req.messages[1];
    assert_eq!(a.role, Role::Assistant);
    assert!(a.content.is_empty());
    assert_eq!(a.tool_calls.len(), 2);
    assert_eq!(a.tool_calls[0].id, "c1");
    assert_eq!(a.tool_calls[0].name, "f");
    assert_eq!(a.tool_calls[0].arguments, "{\"a\": 1,  \"b\":[ ]}");
    assert_eq!(a.tool_calls[1].id, "c2");
    assert_eq!(a.tool_calls[1].arguments, "{}");
    assert_eq!(req.messages[2].role, Role::Tool);
    assert_eq!(req.messages[2].tool_call_id.as_deref(), Some("c1"));
    assert_eq!(req.messages[2].joined_text(), "r1");
    assert_eq!(req.messages[3].tool_call_id.as_deref(), Some("c2"));
    assert_eq!(req.messages[3].joined_text(), "r2");
    assert_eq!(req.messages[4].joined_text(), "thanks");

    for content in [r#""content":"","#, ""] {
        let body = format!(
            r#"{{"model":"m","messages":[{{"role":"assistant",{content}"tool_calls":[{{"id":"c","type":"function","function":{{"name":"f","arguments":"{{}}"}}}}]}}]}}"#
        );
        let req = parse_request(body.as_bytes()).unwrap();
        assert_eq!(req.messages[0].tool_calls.len(), 1, "{content}");
        assert_eq!(req.messages[0].joined_text(), "");
    }
}

#[test]
fn tool_message_without_tool_call_id_is_invalid() {
    let body = br#"{"model":"m","messages":[{"role":"tool","content":"x"}]}"#;
    assert!(matches!(
        parse_request(body),
        Err(TranslateError::InvalidRequest(_))
    ));
}

#[test]
fn tool_call_id_on_a_non_tool_message_is_invalid() {
    let body = br#"{"model":"m","messages":[{"role":"user","content":"x","tool_call_id":"c"}]}"#;
    match parse_request(body) {
        Err(TranslateError::InvalidRequest(m)) => {
            assert_eq!(m, "tool_call_id is only allowed in tool messages")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn tool_parameters_and_description_must_have_their_types() {
    for (f, want) in [
        (
            r#"{"name":"f","parameters":"x"}"#,
            "tool function 'parameters' must be an object",
        ),
        (
            r#"{"name":"f","parameters":[1]}"#,
            "tool function 'parameters' must be an object",
        ),
        (
            r#"{"name":"f","description":3}"#,
            "tool function 'description' must be a string",
        ),
    ] {
        let body = format!(
            r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],"tools":[{{"type":"function","function":{f}}}]}}"#
        );
        match parse_request(body.as_bytes()) {
            Err(TranslateError::InvalidRequest(m)) => assert_eq!(m, want),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn image_in_assistant_message_is_invalid() {
    let body = br#"{"model":"m","messages":[{"role":"assistant","content":[{"type":"image_url","image_url":{"url":"https://x/a.png"}}]}]}"#;
    match parse_request(body) {
        Err(TranslateError::InvalidRequest(m)) => {
            assert_eq!(m, "images are only allowed in user messages")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn non_function_tool_is_unsupported() {
    let body = req_with_tools(r#""tools":[{"type":"code_interpreter"}]"#);
    assert!(matches!(
        parse_request(body.as_bytes()),
        Err(TranslateError::Unsupported(_))
    ));
}

#[test]
fn legacy_function_call_is_unsupported() {
    let body = br#"{"model":"m","messages":[{"role":"assistant","content":"x","function_call":{"name":"f","arguments":"{}"}}]}"#;
    assert!(matches!(
        parse_request(body),
        Err(TranslateError::Unsupported(_))
    ));
}

#[test]
fn parses_image_parts_in_order() {
    let body = with_part(
        r#"{"type":"text","text":"a"},
        {"type":"image_url","image_url":{"url":"https://x.test/p.png","detail":"high"}},
        {"type":"image_url","image_url":{"url":"data:image/png;base64,QUJD"}},
        {"type":"text","text":"b"}"#,
    );
    let req = parse_request(body.as_bytes()).unwrap();
    assert_eq!(
        req.messages[0].content,
        vec![
            Part::Text("a".into()),
            Part::Image(ImageSource::Url("https://x.test/p.png".into())),
            Part::Image(ImageSource::Base64 {
                media_type: "image/png".into(),
                data: "QUJD".into()
            }),
            Part::Text("b".into()),
        ]
    );
}

#[test]
fn rejects_bad_data_urls() {
    for url in [
        "data:text/plain;base64,QQ==",
        "data:image/png,raw",
        "data:image/png;base64,***",
    ] {
        let body = with_part(&format!(
            r#"{{"type":"image_url","image_url":{{"url":"{url}"}}}}"#
        ));
        assert!(
            matches!(
                parse_request(body.as_bytes()),
                Err(TranslateError::InvalidRequest(_))
            ),
            "{url}"
        );
    }
}

#[test]
fn renders_tool_calls_in_response() {
    let r = ChatResponse {
        id: "id1".into(),
        model: "m-2026".into(),
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "c1".into(),
            name: "f".into(),
            arguments: "{\"a\": 1}".into(),
        }],
        finish_reason: Some(FinishReason::ToolCalls),
        usage: None,
    };
    let v = render_response(&r, 1);
    // The model the client asked for, not the provider's name for it.
    assert_eq!(v["model"], "m");
    let m = &v["choices"][0]["message"];
    assert!(m["content"].is_null());
    assert_eq!(m["tool_calls"][0]["id"], "c1");
    assert_eq!(m["tool_calls"][0]["type"], "function");
    assert_eq!(m["tool_calls"][0]["function"]["name"], "f");
    assert_eq!(m["tool_calls"][0]["function"]["arguments"], "{\"a\": 1}");
    assert_eq!(v["choices"][0]["finish_reason"], "tool_calls");

    let with_text = ChatResponse {
        content: "hi".into(),
        ..r
    };
    let v = render_response(&with_text, 1);
    assert_eq!(v["choices"][0]["message"]["content"], "hi");
    assert!(v["choices"][0]["message"]["tool_calls"].is_array());
}

#[test]
fn renders_tool_call_stream_events() {
    let chunk = |ev: &StreamEvent| -> serde_json::Value {
        let s = render_stream_event(ev, "id1", "m", 1);
        serde_json::from_str(s["data: ".len()..].trim()).unwrap()
    };
    let start = chunk(&StreamEvent::ToolCallStart {
        index: 0,
        id: "c1".into(),
        name: "f".into(),
    });
    let t = &start["choices"][0]["delta"]["tool_calls"][0];
    assert_eq!(t["index"], 0);
    assert_eq!(t["id"], "c1");
    assert_eq!(t["type"], "function");
    assert_eq!(t["function"]["name"], "f");
    assert_eq!(t["function"]["arguments"], "");

    for (part, want) in [("{\"a\"", "{\"a\""), (":1}", ":1}")] {
        let d = chunk(&StreamEvent::ToolCallDelta {
            index: 0,
            arguments: part.into(),
        });
        let t = &d["choices"][0]["delta"]["tool_calls"][0];
        assert_eq!(t["index"], 0);
        assert_eq!(t["function"]["arguments"], want);
        assert!(t.get("id").is_none());
        assert!(t.get("type").is_none());
        assert!(t["function"].get("name").is_none());
    }
}

#[test]
fn rejects_bad_json_and_empty_messages() {
    assert!(matches!(
        parse_request(b"{"),
        Err(TranslateError::InvalidRequest(_))
    ));
    let empty = br#"{"model":"m","messages":[]}"#;
    assert!(matches!(
        parse_request(empty),
        Err(TranslateError::InvalidRequest(_))
    ));
}

#[test]
fn prompt_tokens_include_cached_tokens() {
    let v = usage_json(&Usage {
        input_tokens: Some(20),
        output_tokens: Some(5),
        cache_read_input_tokens: Some(100),
        cache_write_input_tokens: Some(10),
        reasoning_tokens: None,
    })
    .unwrap();
    assert_eq!(v["prompt_tokens"], 130);
    assert_eq!(v["prompt_tokens_details"]["cached_tokens"], 100);
    assert_eq!(v["completion_tokens"], 5);
    assert_eq!(v["total_tokens"], 135);
}

#[test]
fn renders_response() {
    let r = ChatResponse {
        id: "id1".into(),
        model: "gpt-4o".into(),
        content: "hello".into(),
        tool_calls: Vec::new(),
        finish_reason: Some(FinishReason::Stop),
        usage: Some(Usage {
            input_tokens: Some(3),
            output_tokens: Some(2),
            ..Default::default()
        }),
    };
    let v = render_response(&r, 100);
    assert_eq!(v["object"], "chat.completion");
    assert_eq!(v["created"], 100);
    assert_eq!(v["choices"][0]["message"]["content"], "hello");
    assert_eq!(v["choices"][0]["finish_reason"], "stop");
    assert_eq!(v["usage"]["prompt_tokens"], 3);
    // A cached count nobody reported is left out, not written as 0.
    assert!(v["usage"].get("prompt_tokens_details").is_none());
    assert_eq!(v["usage"]["completion_tokens"], 2);
    assert_eq!(v["usage"]["total_tokens"], 5);
}

#[test]
fn renders_stream_events() {
    let d = render_stream_event(
        &StreamEvent::Delta {
            text: "a\"b".into(),
        },
        "id1",
        "m",
        1,
    );
    assert!(d.starts_with("data: "));
    assert!(d.ends_with("\n\n"));
    let v: serde_json::Value = serde_json::from_str(d["data: ".len()..].trim()).unwrap();
    assert_eq!(v["object"], "chat.completion.chunk");
    assert_eq!(v["choices"][0]["delta"]["content"], "a\"b");

    let done = render_stream_event(
        &StreamEvent::Done {
            finish_reason: Some(FinishReason::Length),
            usage: None,
        },
        "id1",
        "m",
        1,
    );
    assert!(done.contains("\"finish_reason\":\"length\""));
    assert!(done.ends_with("data: [DONE]\n\n"));
}

#[test]
fn error_text_is_escaped() {
    let v = render_error(400, "bad \"quote\"");
    assert_eq!(v["error"]["message"], "bad \"quote\"");
    assert_eq!(v["error"]["type"], "invalid_request_error");
    let s = render_stream_error("x\ny");
    let v: serde_json::Value = serde_json::from_str(s["data: ".len()..].trim()).unwrap();
    assert_eq!(v["error"]["message"], "x\ny");
}

fn unsupported_message(body: &str) -> String {
    match parse_request(body.as_bytes()) {
        Err(TranslateError::Unsupported(m)) => m,
        other => panic!("expected Unsupported for {body}, got {other:?}"),
    }
}

#[test]
fn rejects_every_unsupported_top_level_field() {
    let cases = [
        ("functions", r#"[{"name":"f"}]"#),
        ("function_call", r#""auto""#),
        ("logit_bias", r#"{"50256":-100}"#),
        ("logprobs", "true"),
        ("top_logprobs", "2"),
        ("audio", r#"{"voice":"alloy","format":"wav"}"#),
        ("modalities", r#"["text","audio"]"#),
        ("prediction", r#"{"type":"content","content":"x"}"#),
    ];
    for (field, value) in cases {
        let body = format!(
            r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],"{field}":{value}}}"#
        );
        let msg = unsupported_message(&body);
        assert!(msg.contains(&format!("'{field}'")), "{field}: {msg}");

        let null_body = format!(
            r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],"{field}":null}}"#
        );
        assert_eq!(
            parse_request(null_body.as_bytes()).unwrap(),
            plain_request("user"),
            "{field} null"
        );
    }
}

#[test]
fn sampling_fields_are_dropped_and_named() {
    let req = parse_request(
        br#"{"model":"m","messages":[{"role":"user","content":"x"}],
            "presence_penalty":0.5,"frequency_penalty":0,"seed":7}"#,
    )
    .unwrap();
    let mut expected = plain_request("user");
    expected.dropped = ["seed", "frequency_penalty", "presence_penalty"]
        .map(String::from)
        .to_vec();
    assert_eq!(req, expected);
}

#[test]
fn rejects_n_other_than_one() {
    let body = |n: &str| {
        format!(r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],"n":{n}}}"#)
    };
    for n in ["1", "null"] {
        let req = parse_request(body(n).as_bytes()).unwrap();
        assert_eq!(req, plain_request("user"), "{n}");
    }
    for n in ["2", "0", "\"1\"", "1.5"] {
        let msg = unsupported_message(&body(n));
        assert!(msg.contains("'n'"), "{n}: {msg}");
    }
}

#[test]
fn rejects_unsupported_message_fields() {
    let cases = [
        ("function_call", r#"{"name":"f","arguments":"{}"}"#),
        ("audio", r#"{"id":"a1"}"#),
    ];
    for (field, value) in cases {
        let body = format!(
            r#"{{"model":"m","messages":[{{"role":"assistant","content":"x","{field}":{value}}}]}}"#
        );
        let msg = unsupported_message(&body);
        assert!(msg.contains(&format!("'{field}'")), "{field}: {msg}");

        let null_body = format!(
            r#"{{"model":"m","messages":[{{"role":"assistant","content":"x","{field}":null}}]}}"#
        );
        assert_eq!(
            parse_request(null_body.as_bytes()).unwrap(),
            plain_request("assistant"),
            "{field} null"
        );
    }
}

#[test]
fn rejects_missing_or_null_content() {
    for body in [
        r#"{"model":"m","messages":[{"role":"assistant"}]}"#,
        r#"{"model":"m","messages":[{"role":"assistant","content":null}]}"#,
        r#"{"model":"m","messages":[{"role":"user","content":null}]}"#,
    ] {
        match parse_request(body.as_bytes()) {
            Err(TranslateError::InvalidRequest(m)) => {
                assert_eq!(m, "message content is required")
            }
            other => panic!("expected InvalidRequest for {body}, got {other:?}"),
        }
    }
}

#[test]
fn accepts_and_ignores_fields_that_do_not_change_output() {
    let body = br#"{"model":"m","messages":[{"role":"user","content":"x"}],
        "user":"u1","metadata":{"k":"v"},"store":true,"stream_options":{"include_usage":true},
        "service_tier":"auto"}"#;
    let req = parse_request(body).unwrap();
    assert_eq!(req.messages[0].joined_text(), "x");
}

#[test]
fn saturated_token_counts_do_not_overflow_the_total() {
    let usage = Some(Usage {
        input_tokens: Some(u32::MAX),
        output_tokens: Some(u32::MAX),
        ..Default::default()
    });
    let r = ChatResponse {
        id: "id1".into(),
        model: "m".into(),
        content: "x".into(),
        tool_calls: Vec::new(),
        finish_reason: Some(FinishReason::Stop),
        usage,
    };
    let v = render_response(&r, 1);
    assert_eq!(v["usage"]["prompt_tokens"], u32::MAX);
    assert_eq!(v["usage"]["completion_tokens"], u32::MAX);
    assert_eq!(v["usage"]["total_tokens"], 8589934590u64);

    let done = render_stream_event(
        &StreamEvent::Done {
            finish_reason: Some(FinishReason::Stop),
            usage,
        },
        "id1",
        "m",
        1,
    );
    let first = done.lines().next().unwrap();
    let v: serde_json::Value = serde_json::from_str(&first["data: ".len()..]).unwrap();
    assert_eq!(v["usage"]["total_tokens"], 8589934590u64);
}

/// The request of the tests below without the field they add.
fn plain_request(role: &str) -> ChatRequest {
    let body = format!(r#"{{"model":"m","messages":[{{"role":"{role}","content":"x"}}]}}"#);
    parse_request(body.as_bytes()).unwrap()
}

fn with_top_level(field: &str, value: &str) -> String {
    format!(r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],"{field}":{value}}}"#)
}

#[test]
fn rejects_top_level_fields_that_are_not_on_the_allowlist() {
    let cases = [
        ("web_search_options", r#"{"search_context_size":"low"}"#),
        ("top_k", "40"),
        ("some_future_field", "123"),
    ];
    for (field, value) in cases {
        let msg = unsupported_message(&with_top_level(field, value));
        assert_eq!(msg, format!("field '{field}' is not supported yet"));
        assert_eq!(
            parse_request(with_top_level(field, "null").as_bytes()).unwrap(),
            plain_request("user"),
            "{field} null"
        );
    }
}

#[test]
fn accepts_each_ignored_field_on_its_own() {
    let cases = [
        ("user", r#""u1""#),
        ("metadata", r#"{"k":"v"}"#),
        ("store", "true"),
        ("stream_options", r#"{"include_usage":true}"#),
        ("service_tier", r#""auto""#),
    ];
    for (field, value) in cases {
        for v in [value, "null"] {
            let req = parse_request(with_top_level(field, v).as_bytes())
                .unwrap_or_else(|e| panic!("{field}={v}: {e:?}"));
            // Such a field may be named as dropped; nothing else changes.
            let expected = ChatRequest {
                dropped: req.dropped.clone(),
                ..plain_request("user")
            };
            assert_eq!(req, expected, "{field}={v}");
        }
    }
}

#[test]
fn carried_fields_are_still_carried() {
    let body = br#"{"model":"m","messages":[{"role":"user","content":"x","name":"bob"}],
        "max_tokens":5,"temperature":0.5,"top_p":0.25,"stop":["a","b"],"stream":true,"n":1}"#;
    let req = parse_request(body).unwrap();
    assert_eq!(req.max_tokens, Some(5));
    assert_eq!(req.temperature, Some(0.5));
    assert_eq!(req.top_p, Some(0.25));
    assert_eq!(req.stop, Some(vec!["a".to_string(), "b".to_string()]));
    assert!(req.stream);
    assert_eq!(req.messages[0].name.as_deref(), Some("bob"));
}

#[test]
fn rejects_message_fields_that_are_not_on_the_allowlist() {
    for (field, value) in [("refusal", r#""no""#), ("some_future_field", "1")] {
        let body = format!(
            r#"{{"model":"m","messages":[{{"role":"assistant","content":"x","{field}":{value}}}]}}"#
        );
        assert_eq!(
            unsupported_message(&body),
            format!("field '{field}' is not supported yet")
        );
        let null_body = format!(
            r#"{{"model":"m","messages":[{{"role":"assistant","content":"x","{field}":null}}]}}"#
        );
        assert_eq!(
            parse_request(null_body.as_bytes()).unwrap(),
            plain_request("assistant"),
            "{field} null"
        );
    }
}

fn with_part(part: &str) -> String {
    format!(r#"{{"model":"m","messages":[{{"role":"user","content":[{part}]}}]}}"#)
}

#[test]
fn text_part_without_a_string_text_is_invalid() {
    for part in [
        r#"{"type":"text"}"#,
        r#"{"type":"text","text":null}"#,
        r#"{"type":"text","text":5}"#,
    ] {
        let got = parse_request(with_part(part).as_bytes());
        assert!(
            matches!(got, Err(TranslateError::InvalidRequest(_))),
            "{part}: {got:?}"
        );
    }
}

#[test]
fn rejects_content_part_fields_that_are_not_on_the_allowlist() {
    let part = r#"{"type":"text","text":"x","cache_control":{"type":"ephemeral"}}"#;
    assert_eq!(
        unsupported_message(&with_part(part)),
        "field 'cache_control' is not supported yet"
    );
    let part = r#"{"type":"text","text":"x","cache_control":null}"#;
    let req = parse_request(with_part(part).as_bytes()).unwrap();
    assert_eq!(req.messages[0].joined_text(), "x");
}
fn format_of(rf: &str) -> Result<Option<ResponseFormat>, TranslateError> {
    let body = format!(
        r#"{{"model":"m","messages":[{{"role":"user","content":"x"}}],"response_format":{rf}}}"#
    );
    parse_request(body.as_bytes()).map(|r| r.response_format)
}

#[test]
fn parses_response_format() {
    assert_eq!(format_of("null").unwrap(), None);
    assert_eq!(
        format_of(r#"{"type":"text"}"#).unwrap(),
        Some(ResponseFormat::Text)
    );
    assert_eq!(
        format_of(r#"{"type":"json_object"}"#).unwrap(),
        Some(ResponseFormat::JsonObject)
    );
    assert_eq!(
        format_of(
            r#"{"type":"json_schema","json_schema":{"name":"n","schema":{"type":"object"},"strict":true,"description":"d"}}"#
        )
        .unwrap(),
        Some(ResponseFormat::JsonSchema {
            name: "n".into(),
            schema: json!({"type":"object"}),
            strict: Some(true),
            description: Some("d".into()),
        })
    );
    assert_eq!(
        format_of(r#"{"type":"json_schema","json_schema":{"name":"n","schema":{}}}"#).unwrap(),
        Some(ResponseFormat::JsonSchema {
            name: "n".into(),
            schema: json!({}),
            strict: None,
            description: None,
        })
    );
}

#[test]
fn refuses_bad_response_format() {
    for rf in [
        r#""json""#,
        r#"{}"#,
        r#"{"type":"xml"}"#,
        r#"{"type":"json_schema"}"#,
        r#"{"type":"json_schema","json_schema":{"schema":{}}}"#,
        r#"{"type":"json_schema","json_schema":{"name":"","schema":{}}}"#,
        r#"{"type":"json_schema","json_schema":{"name":"n"}}"#,
        r#"{"type":"json_schema","json_schema":{"name":"n","schema":[]}}"#,
        r#"{"type":"json_schema","json_schema":{"name":"n","schema":{},"strict":"yes"}}"#,
        r#"{"type":"json_schema","json_schema":{"name":"n","schema":{},"x":1}}"#,
        r#"{"type":"json_object","json_schema":{"name":"n","schema":{}}}"#,
    ] {
        assert!(
            matches!(format_of(rf), Err(TranslateError::InvalidRequest(_))),
            "{rf}"
        );
    }
}

#[test]
fn a_tool_choice_with_an_unknown_function_field_is_refused() {
    let choice = r#""tool_choice":{"type":"function","function":{"name":"b","strict":true}}"#;
    let msg = unsupported_message(&req_with_tools(choice));
    assert_eq!(msg, "field 'strict' is not supported yet");
    let choice = r#""tool_choice":{"type":"function","function":{"name":"b","strict":null}}"#;
    let req = parse_request(req_with_tools(choice).as_bytes()).unwrap();
    assert_eq!(req.tool_choice, Some(ToolChoice::Tool("b".into())));
}
