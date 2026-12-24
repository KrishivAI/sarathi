// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::wire::types::{ImageSource, Part, ToolCall, ToolChoice};

fn reply(id: &str, model: &str, created: u64) -> Reply {
    let request = ChatRequest {
        model: model.into(),
        ..ChatRequest::default()
    };
    Reply::new(&request, id, created)
}

fn render_response(r: &ChatResponse) -> Value {
    super::render_response(r, &reply(&r.id, &r.model, 0)).unwrap()
}

fn renderer(id: &str, model: &str) -> StreamRenderer {
    StreamRenderer::new(&reply(id, model, 0))
}

fn invalid(body: &[u8]) -> String {
    match parse_request(body) {
        Err(TranslateError::InvalidRequest(m)) => m,
        other => panic!("{other:?}"),
    }
}

#[test]
fn parses_a_request_with_system_blocks() {
    let body = br#"{"model":"p/m","max_tokens":9,"system":[{"type":"text","text":"a"},{"type":"text","text":"b"}],
        "messages":[{"role":"user","content":"hi"},{"role":"assistant","content":[{"type":"text","text":"yo"}]}],
        "temperature":0.5,"top_p":0.9,"stop_sequences":["x"],"stream":true,"metadata":{"user_id":"u"}}"#;
    let r = parse_request(body).unwrap();
    assert_eq!(r.max_tokens, Some(9));
    assert_eq!(r.messages.len(), 3);
    assert_eq!(r.messages[0].role, Role::System);
    assert_eq!(r.messages[0].joined_text(), "a\nb");
    assert_eq!(r.messages[2].role, Role::Assistant);
    assert_eq!(r.messages[2].joined_text(), "yo");
    assert_eq!(r.stop, Some(vec!["x".into()]));
    assert!(r.stream);
    let r = parse_request(
        br#"{"model":"m","max_tokens":1,"system":"s","messages":[{"role":"user","content":"x"}]}"#,
    )
    .unwrap();
    assert_eq!(r.messages[0].joined_text(), "s");
}

#[test]
fn max_tokens_is_required() {
    assert!(matches!(
        parse_request(br#"{"model":"m","messages":[{"role":"user","content":"x"}]}"#),
        Err(TranslateError::InvalidRequest(_))
    ));
    invalid(br#"{"model":"m","max_tokens":1,"messages":[]}"#);
    invalid(br#"{"model":"m","max_tokens":1,"messages":[{"role":"tool","content":"x"}]}"#);
}

#[test]
fn unknown_top_level_fields_are_dropped_not_refused() {
    let r = parse_request(
        br#"{"model":"m","max_tokens":1,"top_k":1,"service_tier":null,"container":"c","messages":[{"role":"user","content":"x"}]}"#,
    )
    .unwrap();
    assert_eq!(
        r.dropped,
        vec!["container".to_string(), "top_k".to_string()]
    );
    // A known field that is malformed is still refused.
    invalid(br#"{"model":"m","max_tokens":1,"thinking":"yes","messages":[{"role":"user","content":"x"}]}"#);
}

#[test]
fn unknown_blocks_are_dropped_and_named() {
    let r = parse_request(
        br#"{"model":"m","max_tokens":1,"system":[{"type":"text","text":"s"},{"type":"tool_use"}],
            "messages":[{"role":"user","content":[{"type":"thinking","thinking":"t"},{"type":"document","source":{}},{"type":"text","text":"x"}]}]}"#,
    )
    .unwrap();
    assert_eq!(r.messages.len(), 2);
    assert_eq!(r.messages[0].joined_text(), "s");
    assert_eq!(r.messages[1].joined_text(), "x");
    assert_eq!(
        r.dropped,
        vec![
            "system[1]:tool_use".to_string(),
            "messages[0].content[0]:thinking".to_string(),
            "messages[0].content[1]:document".to_string(),
        ]
    );
}

#[test]
fn refusal_names_the_block_type_and_role() {
    let m = invalid(
        br#"{"model":"m","max_tokens":1,"messages":[{"role":"user","content":[{"type":"tool_use","id":"a","name":"n","input":{}}]}]}"#,
    );
    assert_eq!(
        m,
        "content block 'tool_use' is not supported in a user message"
    );
    let m = invalid(
        br#"{"model":"m","max_tokens":1,"messages":[{"role":"assistant","content":[{"type":"image","source":{}}]}]}"#,
    );
    assert_eq!(
        m,
        "content block 'image' is not supported in an assistant message"
    );
}

const FIXTURE: &str = include_str!("../../../../tests/fixtures/agents/claude-code-2.1.305.json");

#[test]
fn claude_code_request_parses() {
    let r = parse_request(FIXTURE.as_bytes()).unwrap();
    assert!(r.dropped.contains(&"context_management".to_string()));
    assert!(r.dropped.contains(&"cache_control".to_string()));
    assert!(r.dropped.contains(&"defer_loading".to_string()));
    // `metadata` is not carried to the provider, so it is named too.
    assert!(r.dropped.contains(&"metadata".to_string()));
    assert_eq!(r.reasoning_effort.as_deref(), Some("medium"));
    assert!(r.stream);
    assert!(r.tools.len() >= 10);
    // the system message of the first request stays at its position
    assert!(r.messages.iter().any(|m| m.role == Role::System));
}

#[test]
fn system_role_messages_stay_in_place() {
    let r = req(
        r#"[{"role":"user","content":"a"},{"role":"system","content":"b"},{"role":"user","content":[{"type":"text","text":"c"}]}]"#,
        "",
    )
    .unwrap();
    let roles: Vec<_> = r
        .messages
        .iter()
        .map(|m| (m.role, m.joined_text()))
        .collect();
    assert_eq!(
        roles,
        vec![
            (Role::User, "a".to_string()),
            (Role::System, "b".to_string()),
            (Role::User, "c".to_string())
        ]
    );
}

#[test]
fn thinking_blocks_in_history_are_dropped() {
    let r = req(
        r#"[{"role":"user","content":"a"},
            {"role":"assistant","content":[{"type":"thinking","thinking":"t","signature":"s"},{"type":"redacted_thinking","data":"d"},{"type":"text","text":"b"}]}]"#,
        "",
    )
    .unwrap();
    assert_eq!(r.messages.len(), 2);
    assert_eq!(r.messages[1].joined_text(), "b");
    assert_eq!(
        r.dropped,
        vec![
            "messages[1].content[0]:thinking".to_string(),
            "messages[1].content[1]:redacted_thinking".to_string()
        ]
    );
}

#[test]
fn server_tools_are_dropped() {
    let r = req(
        r#"[{"role":"user","content":"x"}]"#,
        r#""tools":[{"name":"f","input_schema":{"type":"object"}},{"type":"web_search_20250305","name":"web_search"}],"tool_choice":{"type":"auto"},"#,
    )
    .unwrap();
    assert_eq!(r.tools.len(), 1);
    assert_eq!(r.tools[0].name, "f");
    assert_eq!(r.dropped, vec!["tools[1]:web_search_20250305".to_string()]);
    // Nothing left to choose from.
    let r = req(
        r#"[{"role":"user","content":"x"}]"#,
        r#""tools":[{"type":"web_search_20250305","name":"web_search"}],"tool_choice":{"type":"any"},"#,
    )
    .unwrap();
    assert!(r.tools.is_empty());
    assert_eq!(r.tool_choice, None);
}

#[test]
fn effort_comes_from_output_config() {
    let eff = |oc: &str, thinking: &str| {
        req(
            r#"[{"role":"user","content":"x"}]"#,
            &format!(r#""output_config":{oc},"thinking":{thinking},"#),
        )
        .unwrap()
    };
    assert_eq!(
        eff(r#"{"effort":"high"}"#, r#"{"type":"adaptive"}"#)
            .reasoning_effort
            .as_deref(),
        Some("high")
    );
    // adaptive thinking without an effort leaves the provider default; the
    // field itself is not carried and is named
    let r = eff("{}", r#"{"type":"adaptive"}"#);
    assert_eq!(r.reasoning_effort, None);
    assert_eq!(r.dropped, vec!["thinking".to_string()]);
    // enabled thinking with a budget and no effort: no effort
    assert_eq!(
        eff("null", r#"{"type":"enabled","budget_tokens":2000}"#).reasoning_effort,
        None
    );
    // an effort the gateway does not know is dropped and named
    let r = eff(r#"{"effort":"turbo"}"#, "null");
    assert_eq!(r.reasoning_effort, None);
    assert_eq!(r.dropped, vec!["output_config.effort".to_string()]);
    // format keeps its meaning next to effort; other fields are named
    let r = eff(
        r#"{"effort":"low","format":{"type":"json_schema","schema":{"type":"object"}},"zzz":1}"#,
        "null",
    );
    assert!(r.response_format.is_some());
    assert_eq!(r.dropped, vec!["output_config.zzz".to_string()]);
}

#[test]
fn an_unknown_tool_choice_is_refused() {
    let m = invalid(
        br#"{"model":"m","max_tokens":1,"messages":[{"role":"user","content":"x"}],
        "tools":[{"name":"f","input_schema":{"type":"object"}}],"tool_choice":{"type":"x"}}"#,
    );
    assert!(m.contains("tool_choice"), "{m}");
}

#[test]
fn claude_code_history_blocks_translate() {
    let r = req(
        r#"[{"role":"user","content":"go"},
          {"role":"assistant","content":[{"type":"text","text":"a"},{"type":"tool_use","id":"t1","name":"w","input":{}},
             {"type":"server_tool_use","id":"s1","name":"web_search","input":{}},
             {"type":"web_search_tool_result","tool_use_id":"s1","content":[]}]},
          {"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":[
              {"type":"text","text":"r"},
              {"type":"image","source":{"type":"base64","media_type":"image/png","data":"QUJD"}},
              {"type":"tool_reference","tool_name":"x"}]},
             {"type":"text","text":"next","cache_control":{"type":"ephemeral"}}]}]"#,
        "",
    )
    .unwrap();
    // user, assistant (text + call), tool result, user (image + text)
    assert_eq!(r.messages.len(), 4);
    assert_eq!(r.messages[2].role, Role::Tool);
    assert_eq!(r.messages[2].joined_text(), "r");
    assert_eq!(r.messages[3].role, Role::User);
    assert!(r.messages[3].has_images());
    assert_eq!(r.messages[3].joined_text(), "next");
    assert_eq!(
        r.dropped,
        vec![
            "messages[1].content[2]:server_tool_use".to_string(),
            "messages[1].content[3]:web_search_tool_result".to_string(),
            "messages[2].content[0].content[2]:tool_reference".to_string(),
            "cache_control".to_string(),
        ]
    );
}

#[test]
fn renders_a_message() {
    let r = ChatResponse {
        id: "msg_1".into(),
        model: "m".into(),
        content: "hello".into(),
        tool_calls: Vec::new(),
        finish_reason: Some(FinishReason::Length),
        usage: Some(Usage {
            input_tokens: Some(3),
            output_tokens: Some(2),
            ..Default::default()
        }),
    };
    let named = super::render_response(&r, &reply("msg_1", "asked-for", 0)).unwrap();
    assert_eq!(named["model"], "asked-for");
    let v = render_response(&r);
    assert_eq!(v["type"], "message");
    assert_eq!(v["role"], "assistant");
    assert_eq!(v["content"][0], json!({"type":"text","text":"hello"}));
    assert_eq!(v["stop_reason"], "max_tokens");
    // Cache counts nobody reported are left out, not written as 0.
    assert_eq!(v["usage"], json!({"input_tokens":3,"output_tokens":2}));
    let mut r = r;
    r.finish_reason = Some(FinishReason::Stop);
    assert_eq!(render_response(&r)["stop_reason"], "end_turn");
}

#[test]
fn usage_renders_cache_reads_and_writes() {
    let u = Usage {
        input_tokens: Some(7),
        output_tokens: Some(3),
        cache_read_input_tokens: Some(100),
        cache_write_input_tokens: Some(20),
        reasoning_tokens: None,
    };
    assert_eq!(
        usage_json(Some(&u)),
        json!({"input_tokens":7,"output_tokens":3,"cache_read_input_tokens":100,"cache_creation_input_tokens":20})
    );
}

#[test]
fn every_finish_reason_has_its_stop_reason() {
    for (reason, want) in [
        (Some(FinishReason::Stop), json!("end_turn")),
        (Some(FinishReason::Length), json!("max_tokens")),
        (Some(FinishReason::ContentFilter), json!("refusal")),
        (Some(FinishReason::ToolCalls), json!("tool_use")),
        (None, Value::Null),
    ] {
        let r = ChatResponse {
            id: "i".into(),
            model: "m".into(),
            content: String::new(),
            tool_calls: Vec::new(),
            finish_reason: reason,
            usage: None,
        };
        assert_eq!(render_response(&r)["stop_reason"], want, "{reason:?}");
        let mut s = renderer("i", "m");
        let done = s.render(&StreamEvent::Done {
            finish_reason: reason,
            usage: None,
        });
        assert!(
            done.contains(&format!(r#""stop_reason":{want}"#)),
            "{reason:?}: {done}"
        );
    }
}

#[test]
fn error_types_follow_the_status() {
    for (status, kind) in [
        (400, "invalid_request_error"),
        (401, "authentication_error"),
        (403, "permission_error"),
        (404, "not_found_error"),
        (429, "rate_limit_error"),
        (500, "api_error"),
        (502, "api_error"),
        (503, "overloaded_error"),
    ] {
        let v = render_error(status, "m");
        assert_eq!(v["type"], "error");
        assert_eq!(v["error"]["type"], kind, "{status}");
        assert_eq!(v["error"]["message"], "m");
    }
    assert!(render_stream_error("x").starts_with("event: error\ndata: {"));
}

#[test]
fn renders_the_event_sequence() {
    let mut r = renderer("msg_1", "m");
    let a = r.render(&StreamEvent::Delta { text: "a".into() });
    let b = r.render(&StreamEvent::Delta { text: "b".into() });
    let c = r.render(&StreamEvent::Done {
        finish_reason: Some(FinishReason::Stop),
        usage: Some(Usage {
            input_tokens: Some(4),
            output_tokens: Some(2),
            ..Default::default()
        }),
    });
    let all = format!("{a}{b}{c}");
    let names: Vec<&str> = all
        .lines()
        .filter_map(|l| l.strip_prefix("event: "))
        .collect();
    assert_eq!(
        names,
        [
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop"
        ]
    );
    assert!(c.contains(r#""stop_reason":"end_turn""#), "{c}");
    assert!(c.contains(r#""input_tokens":4"#), "{c}");
    // A stream that ends before any text still opens the message.
    let mut r = renderer("i", "m");
    let c = r.render(&StreamEvent::Done {
        finish_reason: None,
        usage: None,
    });
    assert!(c.starts_with("event: message_start"), "{c}");
    assert!(c.contains("event: message_stop"));
    // An answer with no content is still one empty text block.
    let start = c.find("event: content_block_start").expect(&c);
    let stop = c.find("event: content_block_stop").expect(&c);
    assert!(start < stop, "{c}");
    let (_, block) = events(&c)
        .into_iter()
        .find(|(name, _)| name == "content_block_start")
        .unwrap();
    assert_eq!(block["content_block"], json!({"type":"text","text":""}));
    assert_eq!(c.matches("event: content_block_start").count(), 1, "{c}");
}

fn req(messages: &str, extra: &str) -> Result<ChatRequest, TranslateError> {
    parse_request(
        format!(r#"{{"model":"m","max_tokens":1,{extra}"messages":{messages}}}"#).as_bytes(),
    )
}

#[test]
fn parses_tools_and_each_tool_choice() {
    let tools = r#""tools":[{"name":"w","description":"d","input_schema":{"type":"object","properties":{"a":{"type":"string"}}},"cache_control":{"type":"ephemeral"}},{"name":"n","input_schema":{"type":"object"}}],"#;
    let r = req(r#"[{"role":"user","content":"x"}]"#, tools).unwrap();
    assert_eq!(r.tools.len(), 2);
    assert_eq!(r.tools[0].name, "w");
    assert_eq!(r.tools[0].description.as_deref(), Some("d"));
    assert_eq!(r.tools[0].parameters["properties"]["a"]["type"], "string");
    assert_eq!(r.tools[1].description, None);
    assert_eq!(r.tool_choice, None);
    assert_eq!(r.parallel_tool_calls, None);
    for (choice, want) in [
        (r#"{"type":"auto"}"#, ToolChoice::Auto),
        (r#"{"type":"any"}"#, ToolChoice::Required),
        (r#"{"type":"none"}"#, ToolChoice::None),
        (
            r#"{"type":"tool","name":"w"}"#,
            ToolChoice::Tool("w".into()),
        ),
    ] {
        let r = req(
            r#"[{"role":"user","content":"x"}]"#,
            &format!(r#"{tools}"tool_choice":{choice},"#),
        )
        .unwrap();
        assert_eq!(r.tool_choice, Some(want), "{choice}");
        assert_eq!(r.parallel_tool_calls, None);
    }
    let r = req(
        r#"[{"role":"user","content":"x"}]"#,
        &format!(r#"{tools}"tool_choice":{{"type":"auto","disable_parallel_tool_use":true}},"#),
    )
    .unwrap();
    assert_eq!(r.parallel_tool_calls, Some(false));
}

#[test]
fn custom_tool_type_is_a_normal_tool() {
    let r = req(
        r#"[{"role":"user","content":"x"}]"#,
        r#""tools":[{"type":"custom","name":"w","input_schema":{"type":"object"}}],"#,
    )
    .unwrap();
    assert_eq!(r.tools[0].name, "w");
}

#[test]
fn parses_tool_use_and_tool_result_blocks() {
    let r = req(
        r#"[{"role":"user","content":"go"},
        {"role":"assistant","content":[{"type":"text","text":"a"},{"type":"tool_use","id":"t1","name":"w","input":{"q":"x"}},{"type":"text","text":"b"}]},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"r1"},
          {"type":"tool_result","tool_use_id":"t2","content":[{"type":"text","text":"r"},{"type":"text","text":"2"}],"is_error":true},
          {"type":"text","text":"thanks"}]}]"#,
        "",
    )
    .unwrap();
    let roles: Vec<Role> = r.messages.iter().map(|m| m.role).collect();
    assert_eq!(
        roles,
        [
            Role::User,
            Role::Assistant,
            Role::Tool,
            Role::Tool,
            Role::User
        ]
    );
    let a = &r.messages[1];
    assert_eq!(a.joined_text(), "ab");
    assert_eq!(a.tool_calls.len(), 1);
    assert_eq!(a.tool_calls[0].id, "t1");
    assert_eq!(a.tool_calls[0].name, "w");
    assert_eq!(a.tool_calls[0].arguments, r#"{"q":"x"}"#);
    assert_eq!(r.messages[2].tool_call_id.as_deref(), Some("t1"));
    assert_eq!(r.messages[2].joined_text(), "r1");
    assert_eq!(r.messages[3].tool_call_id.as_deref(), Some("t2"));
    // Two text blocks of one result stay two lines.
    assert_eq!(r.messages[3].joined_text(), "r\n2");
    assert_eq!(r.messages[4].joined_text(), "thanks");
    assert!(r.messages[4].tool_calls.is_empty());
    // Only tool results: no empty user message follows.
    let r = req(
        r#"[{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"r"}]}]"#,
        "",
    )
    .unwrap();
    assert_eq!(r.messages.len(), 1);
    assert_eq!(r.messages[0].role, Role::Tool);
    // Missing id and tool_use on a user message are refused.
    invalid(
        br#"{"model":"m","max_tokens":1,"messages":[{"role":"user","content":[{"type":"tool_result","content":"r"}]}]}"#,
    );
    invalid(
        br#"{"model":"m","max_tokens":1,"messages":[{"role":"user","content":[{"type":"tool_use","id":"a","name":"n","input":{}}]}]}"#,
    );
}

#[test]
fn parses_image_blocks_both_sources() {
    let r = req(
        r#"[{"role":"user","content":[{"type":"text","text":"look"},
          {"type":"image","source":{"type":"base64","media_type":"image/png","data":"QUJD"}},
          {"type":"image","source":{"type":"url","url":"https://x.test/a.png"}}]}]"#,
        "",
    )
    .unwrap();
    assert_eq!(
        r.messages[0].content,
        [
            Part::Text("look".into()),
            Part::Image(ImageSource::Base64 {
                media_type: "image/png".into(),
                data: "QUJD".into()
            }),
            Part::Image(ImageSource::Url("https://x.test/a.png".into())),
        ]
    );
    for bad in [
        r#"{"type":"base64","media_type":"image/svg+xml","data":"QUJD"}"#,
        r#"{"type":"base64","media_type":"image/png","data":"@@"}"#,
        r#"{"type":"url","url":"ftp://x/a.png"}"#,
        r#"{"type":"file","file_id":"f"}"#,
    ] {
        invalid(
            format!(
                r#"{{"model":"m","max_tokens":1,"messages":[{{"role":"user","content":[{{"type":"image","source":{bad}}}]}}]}}"#
            )
            .as_bytes(),
        );
    }
    // Images on an assistant message are refused.
    invalid(
        br#"{"model":"m","max_tokens":1,"messages":[{"role":"assistant","content":[{"type":"image","source":{"type":"url","url":"https://x/a.png"}}]}]}"#,
    );
}

#[test]
fn a_tool_result_image_follows_as_a_user_image() {
    let r = req(
        r#"[{"role":"user","content":[{"type":"tool_result","tool_use_id":"t","content":[{"type":"image","source":{"type":"url","url":"https://x/a.png"}}]}]}]"#,
        "",
    )
    .unwrap();
    assert_eq!(r.messages[0].role, Role::Tool);
    assert_eq!(r.messages[0].joined_text(), "");
    assert_eq!(r.messages[1].role, Role::User);
    assert!(r.messages[1].has_images());
}

fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: arguments.into(),
    }
}

#[test]
fn renders_tool_use_blocks() {
    let mut r = ChatResponse {
        id: "msg_1".into(),
        model: "m".into(),
        content: "let me".into(),
        tool_calls: vec![call("t1", "w", r#"{"q":"x"}"#), call("t2", "n", "{}")],
        finish_reason: Some(FinishReason::ToolCalls),
        usage: None,
    };
    let v = render_response(&r);
    assert_eq!(v["content"][0], json!({"type":"text","text":"let me"}));
    assert_eq!(
        v["content"][1],
        json!({"type":"tool_use","id":"t1","name":"w","input":{"q":"x"}})
    );
    assert_eq!(
        v["content"][2],
        json!({"type":"tool_use","id":"t2","name":"n","input":{}})
    );
    assert_eq!(v["stop_reason"], "tool_use");
    r.content.clear();
    let v = render_response(&r);
    assert_eq!(v["content"].as_array().unwrap().len(), 2);
    assert_eq!(v["content"][0]["type"], "tool_use");
    r.tool_calls.clear();
    let v = render_response(&r);
    assert_eq!(v["content"], json!([{"type":"text","text":""}]));
}

#[test]
fn tool_arguments_that_are_not_an_object_are_an_error() {
    for arguments in ["oops", "[1]", "3"] {
        let r = ChatResponse {
            id: "msg_1".into(),
            model: "m".into(),
            content: String::new(),
            tool_calls: vec![call("t1", "n", arguments)],
            finish_reason: Some(FinishReason::ToolCalls),
            usage: None,
        };
        match super::render_response(&r, &reply("msg_1", "m", 0)) {
            Err(TranslateError::Malformed(m)) => {
                assert!(m.contains("not a JSON object"), "{m}");
            }
            other => panic!("{arguments}: {other:?}"),
        }
    }
}

fn events(s: &str) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    let mut name = String::new();
    for l in s.lines() {
        if let Some(n) = l.strip_prefix("event: ") {
            name = n.to_string();
        } else if let Some(d) = l.strip_prefix("data: ") {
            out.push((name.clone(), serde_json::from_str(d).unwrap()));
        }
    }
    out
}

#[test]
fn stream_renderer_interleaves_text_and_two_tool_calls() {
    let mut r = renderer("m1", "m");
    let mut all = String::new();
    for ev in [
        StreamEvent::Delta { text: "hi".into() },
        StreamEvent::ToolCallStart {
            index: 0,
            id: "a".into(),
            name: "w".into(),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments: r#"{"q":"#.into(),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments: r#""x"}"#.into(),
        },
        StreamEvent::ToolCallStart {
            index: 1,
            id: "b".into(),
            name: "n".into(),
        },
        StreamEvent::ToolCallDelta {
            index: 1,
            arguments: "{}".into(),
        },
        StreamEvent::Delta { text: "bye".into() },
        StreamEvent::Done {
            finish_reason: Some(FinishReason::ToolCalls),
            usage: None,
        },
    ] {
        all.push_str(&r.render(&ev));
    }
    let evs = events(&all);
    let seq: Vec<(&str, Option<u64>)> = evs
        .iter()
        .map(|(n, d)| (n.as_str(), d["index"].as_u64()))
        .collect();
    assert_eq!(
        seq,
        [
            ("message_start", None),
            ("content_block_start", Some(0)),
            ("content_block_delta", Some(0)),
            ("content_block_stop", Some(0)),
            ("content_block_start", Some(1)),
            ("content_block_delta", Some(1)),
            ("content_block_delta", Some(1)),
            ("content_block_stop", Some(1)),
            ("content_block_start", Some(2)),
            ("content_block_delta", Some(2)),
            ("content_block_stop", Some(2)),
            ("content_block_start", Some(3)),
            ("content_block_delta", Some(3)),
            ("content_block_stop", Some(3)),
            ("message_delta", None),
            ("message_stop", None),
        ]
    );
    assert_eq!(evs[1].1["content_block"], json!({"type":"text","text":""}));
    assert_eq!(
        evs[4].1["content_block"],
        json!({"type":"tool_use","id":"a","name":"w","input":{}})
    );
    assert_eq!(
        evs[5].1["delta"],
        json!({"type":"input_json_delta","partial_json":"{\"q\":"})
    );
    assert_eq!(
        evs[8].1["content_block"],
        json!({"type":"tool_use","id":"b","name":"n","input":{}})
    );
    assert_eq!(evs[11].1["content_block"]["type"], "text");
    assert_eq!(evs[12].1["delta"]["text"], "bye");
    assert_eq!(evs[14].1["delta"]["stop_reason"], "tool_use");
}

fn render_all(evs: Vec<StreamEvent>) -> Vec<(String, Value)> {
    let mut r = renderer("m1", "m");
    let mut all = String::new();
    for ev in &evs {
        all.push_str(&r.render(ev));
    }
    events(&all)
}

fn start(index: u32, id: &str, name: &str) -> StreamEvent {
    StreamEvent::ToolCallStart {
        index,
        id: id.into(),
        name: name.into(),
    }
}

fn args(index: u32, a: &str) -> StreamEvent {
    StreamEvent::ToolCallDelta {
        index,
        arguments: a.into(),
    }
}

fn done() -> StreamEvent {
    StreamEvent::Done {
        finish_reason: Some(FinishReason::ToolCalls),
        usage: None,
    }
}

#[test]
fn stream_renderer_never_interleaves_parallel_tool_calls() {
    // The shape of tests/fixtures/openai/stream_tool_calls.txt.
    let evs = render_all(vec![
        start(0, "call_a", "get_weather"),
        start(1, "call_b", "get_time"),
        args(0, r#"{"city":"#),
        args(1, r#"{"tz":"UTC"}"#),
        args(0, r#""Paris"}"#),
        done(),
    ]);
    let seq: Vec<(&str, Option<u64>)> = evs
        .iter()
        .map(|(n, d)| (n.as_str(), d["index"].as_u64()))
        .collect();
    assert_eq!(
        seq,
        [
            ("message_start", None),
            ("content_block_start", Some(0)),
            ("content_block_delta", Some(0)),
            ("content_block_delta", Some(0)),
            ("content_block_stop", Some(0)),
            ("content_block_start", Some(1)),
            ("content_block_delta", Some(1)),
            ("content_block_stop", Some(1)),
            ("message_delta", None),
            ("message_stop", None),
        ]
    );
    assert_eq!(evs[1].1["content_block"]["id"], "call_a");
    assert_eq!(evs[2].1["delta"]["partial_json"], r#"{"city":"#);
    assert_eq!(evs[3].1["delta"]["partial_json"], r#""Paris"}"#);
    assert_eq!(evs[5].1["content_block"]["id"], "call_b");
    assert_eq!(evs[6].1["delta"]["partial_json"], r#"{"tz":"UTC"}"#);
}

#[test]
fn stream_renderer_buffers_later_calls_without_arguments_and_text_after_a_call() {
    let evs = render_all(vec![
        start(0, "a", "w"),
        args(0, "{}"),
        start(2, "c", "z"),
        StreamEvent::Delta { text: "he".into() },
        start(1, "b", "n"),
        StreamEvent::Delta { text: "llo".into() },
        args(1, "{\"k\":1}"),
        done(),
    ]);
    let seq: Vec<(&str, Option<u64>)> = evs
        .iter()
        .map(|(n, d)| (n.as_str(), d["index"].as_u64()))
        .collect();
    assert_eq!(
        seq,
        [
            ("message_start", None),
            ("content_block_start", Some(0)),
            ("content_block_delta", Some(0)),
            ("content_block_stop", Some(0)),
            // Buffered calls, in tool-index order: 1 then 2.
            ("content_block_start", Some(1)),
            ("content_block_delta", Some(1)),
            ("content_block_stop", Some(1)),
            ("content_block_start", Some(2)),
            ("content_block_delta", Some(2)),
            ("content_block_stop", Some(2)),
            // Then the text that came after the first call.
            ("content_block_start", Some(3)),
            ("content_block_delta", Some(3)),
            ("content_block_stop", Some(3)),
            ("message_delta", None),
            ("message_stop", None),
        ]
    );
    assert_eq!(evs[4].1["content_block"]["id"], "b");
    assert_eq!(evs[5].1["delta"]["partial_json"], "{\"k\":1}");
    assert_eq!(evs[7].1["content_block"]["id"], "c");
    assert_eq!(evs[8].1["delta"]["partial_json"], "{}");
    assert_eq!(evs[10].1["content_block"]["type"], "text");
    assert_eq!(evs[11].1["delta"]["text"], "hello");
}

#[test]
fn stream_renderer_tool_call_first_has_no_empty_text_block() {
    let mut r = renderer("m1", "m");
    let mut all = String::new();
    for ev in [
        StreamEvent::ToolCallStart {
            index: 0,
            id: "a".into(),
            name: "w".into(),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments: "{}".into(),
        },
        StreamEvent::Done {
            finish_reason: Some(FinishReason::ToolCalls),
            usage: None,
        },
    ] {
        all.push_str(&r.render(&ev));
    }
    let evs = events(&all);
    let names: Vec<&str> = evs.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop"
        ]
    );
    assert_eq!(evs[1].1["index"], 0);
    assert_eq!(evs[1].1["content_block"]["type"], "tool_use");
}

// Anthropic always enforces the schema, so the caller keeps that on an
// OpenAI-shaped target too.
#[test]
fn an_output_schema_stays_strict_on_an_openai_target() {
    use crate::wire::provider::{ProviderKind, Target, build_request};
    let r = parse_request(
        br#"{"model":"m","max_tokens":5,"messages":[{"role":"user","content":"x"}],
            "output_config":{"format":{"type":"json_schema","schema":{"type":"object"}}}}"#,
    )
    .unwrap();
    let target = Target {
        kind: ProviderKind::OpenAi,
        base_url: "https://api.example.com/v1".into(),
        api_key: Some("k".into()),
        model: "gpt-4o".into(),
    };
    let sent: Value = serde_json::from_slice(&build_request(&target, &r).unwrap().body).unwrap();
    assert_eq!(
        sent["response_format"]["json_schema"]["strict"],
        json!(true)
    );
}

#[test]
fn output_config_format_is_a_json_schema_response_format() {
    let body = |oc: &str| {
        format!(
            r#"{{"model":"m","max_tokens":5,"messages":[{{"role":"user","content":"x"}}],"output_config":{oc}}}"#
        )
    };
    let r = parse_request(
        body(r#"{"format":{"type":"json_schema","schema":{"type":"object"}}}"#).as_bytes(),
    )
    .unwrap();
    assert_eq!(
        r.response_format,
        Some(ResponseFormat::JsonSchema {
            name: "response".into(),
            schema: json!({"type":"object"}),
            strict: Some(true),
            description: None,
        })
    );
    assert_eq!(
        parse_request(body("null").as_bytes())
            .unwrap()
            .response_format,
        None
    );
    assert_eq!(
        parse_request(body("{}").as_bytes())
            .unwrap()
            .response_format,
        None
    );
    for bad in [
        r#"{"format":{"type":"text"}}"#,
        r#"{"format":{"type":"json_schema"}}"#,
        r#"{"format":{"type":"json_schema","schema":[]}}"#,
        r#"[]"#,
    ] {
        assert!(
            matches!(
                parse_request(body(bad).as_bytes()),
                Err(TranslateError::InvalidRequest(_))
            ),
            "{bad}"
        );
    }
}
