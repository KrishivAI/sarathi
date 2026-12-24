// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::wire::types::*;
use serde_json::json;

fn reply(id: &str, model: &str, created: u64, echo: Echo) -> Reply {
    Reply {
        id: id.into(),
        model: model.into(),
        created,
        echo,
    }
}

fn render_response(r: &ChatResponse, id: &str, created: u64, echo: &Echo) -> Value {
    super::render_response(r, &reply(id, "m", created, echo.clone()))
}

fn renderer(id: &str, model: &str, created: u64, echo: Echo) -> StreamRenderer {
    StreamRenderer::new(reply(id, model, created, echo))
}

fn parse(v: Value) -> Result<ChatRequest, TranslateError> {
    parse_request(v.to_string().as_bytes())
}

fn ok(v: Value) -> ChatRequest {
    parse(v).unwrap()
}

fn refused(v: Value) -> String {
    match parse(v).unwrap_err() {
        TranslateError::InvalidRequest(m) | TranslateError::Unsupported(m) => m,
        e => panic!("{e}"),
    }
}

#[test]
fn input_tokens_include_cached_tokens() {
    let v = usage_json(Some(&Usage {
        input_tokens: Some(20),
        output_tokens: Some(5),
        cache_read_input_tokens: Some(100),
        cache_write_input_tokens: Some(10),
        reasoning_tokens: None,
    }));
    assert_eq!(v["input_tokens"], 130);
    assert_eq!(v["input_tokens_details"]["cached_tokens"], 100);
    assert_eq!(v["total_tokens"], 135);
}

#[test]
fn a_string_input_is_one_user_message_and_instructions_come_first() {
    let r = ok(json!({"model":"p/m","input":"hi","instructions":"be brief",
        "max_output_tokens":9,"temperature":0.5,"top_p":0.9,"stream":true,
        "parallel_tool_calls":false,"metadata":{"a":"b"},"user":"u","store":false}));
    assert_eq!(r.model, "p/m");
    assert_eq!(
        r.messages,
        vec![
            Message::text(Role::System, "be brief"),
            Message::text(Role::User, "hi")
        ]
    );
    assert_eq!(r.max_tokens, Some(9));
    assert_eq!(r.temperature, Some(0.5));
    assert_eq!(r.top_p, Some(0.9));
    assert!(r.stream);
    assert_eq!(r.parallel_tool_calls, Some(false));
    assert_eq!(r.stop, None);
}

#[test]
fn message_items_of_every_role_and_content_kind() {
    let r = ok(json!({"model":"m","input":[
        {"type":"message","role":"developer","content":"rules"},
        {"role":"system","content":[{"type":"input_text","text":"more"}]},
        {"type":"message","role":"user","content":[
            {"type":"input_text","text":"look"},
            {"type":"input_image","image_url":"https://x.test/a.png","detail":"auto"},
            {"type":"input_image","image_url":"data:image/png;base64,QUJD"}]},
        {"type":"message","role":"assistant","content":[{"type":"output_text","text":"seen","annotations":[]}]},
        {"role":"user","content":"thanks"}
    ]}));
    assert_eq!(r.messages.len(), 5);
    assert_eq!(r.messages[0], Message::text(Role::System, "rules"));
    assert_eq!(r.messages[1], Message::text(Role::System, "more"));
    assert_eq!(
        r.messages[2].content,
        vec![
            Part::Text("look".into()),
            Part::Image(ImageSource::Url("https://x.test/a.png".into())),
            Part::Image(ImageSource::Base64 {
                media_type: "image/png".into(),
                data: "QUJD".into()
            }),
        ]
    );
    assert_eq!(r.messages[3], Message::text(Role::Assistant, "seen"));
    assert_eq!(r.messages[4], Message::text(Role::User, "thanks"));
}

#[test]
fn function_calls_and_their_outputs_round_trip() {
    let r = ok(json!({"model":"m","input":[
        {"role":"user","content":"weather?"},
        {"type":"function_call","id":"fc_1","call_id":"call_1","name":"w","arguments":"{\"a\":1}","status":"completed"},
        {"type":"function_call","call_id":"call_2","name":"x","arguments":"{}"},
        {"type":"function_call_output","call_id":"call_1","output":"sunny"},
        {"type":"function_call_output","call_id":"call_2","output":"rain"}
    ]}));
    assert_eq!(r.messages.len(), 4);
    // Two calls in a row are one assistant turn.
    assert_eq!(r.messages[1].role, Role::Assistant);
    assert!(r.messages[1].content.is_empty());
    assert_eq!(
        r.messages[1].tool_calls,
        vec![
            ToolCall {
                id: "call_1".into(),
                name: "w".into(),
                arguments: "{\"a\":1}".into()
            },
            ToolCall {
                id: "call_2".into(),
                name: "x".into(),
                arguments: "{}".into()
            },
        ]
    );
    assert_eq!(r.messages[2].role, Role::Tool);
    assert_eq!(r.messages[2].tool_call_id.as_deref(), Some("call_1"));
    assert_eq!(r.messages[2].joined_text(), "sunny");
    assert_eq!(r.messages[3].tool_call_id.as_deref(), Some("call_2"));
}

#[test]
fn a_call_after_assistant_text_joins_that_turn() {
    let r = ok(json!({"model":"m","input":[
        {"role":"user","content":"x"},
        {"role":"assistant","content":[{"type":"output_text","text":"checking"}]},
        {"type":"function_call","call_id":"c","name":"w","arguments":"{}"}
    ]}));
    assert_eq!(r.messages.len(), 2);
    assert_eq!(r.messages[1].joined_text(), "checking");
    assert_eq!(r.messages[1].tool_calls.len(), 1);
}

#[test]
fn tools_tool_choice_and_text_format() {
    let r = ok(json!({"model":"m","input":"x",
        "tools":[{"type":"function","name":"w","description":"d","parameters":{"type":"object","properties":{"a":{"type":"string"}}},"strict":true}],
        "tool_choice":{"type":"function","name":"w"},
        "text":{"format":{"type":"json_schema","name":"out","schema":{"type":"object"},"strict":true,"description":"dd"}}}));
    assert_eq!(r.tools.len(), 1);
    assert_eq!(r.tools[0].name, "w");
    assert_eq!(r.tools[0].description.as_deref(), Some("d"));
    assert_eq!(r.tools[0].strict, Some(true));
    assert_eq!(r.tool_choice, Some(ToolChoice::Tool("w".into())));
    assert_eq!(
        r.response_format,
        Some(ResponseFormat::JsonSchema {
            name: "out".into(),
            schema: json!({"type":"object"}),
            strict: Some(true),
            description: Some("dd".into())
        })
    );
    for (s, want) in [
        ("auto", ToolChoice::Auto),
        ("none", ToolChoice::None),
        ("required", ToolChoice::Required),
    ] {
        assert_eq!(
            ok(json!({"model":"m","input":"x","tool_choice":s})).tool_choice,
            Some(want)
        );
    }
    assert_eq!(
        ok(json!({"model":"m","input":"x","text":{"format":{"type":"json_object"}}}))
            .response_format,
        Some(ResponseFormat::JsonObject)
    );
    assert_eq!(
        ok(json!({"model":"m","input":"x","text":{"format":{"type":"text"}}})).response_format,
        Some(ResponseFormat::Text)
    );
}

#[test]
fn everything_the_gateway_does_not_do_is_refused_with_a_reason() {
    let table: Vec<(Value, &str)> = vec![
        (
            json!({"store":true}),
            "store is not supported: no response is kept",
        ),
        (
            json!({"previous_response_id":"resp_1"}),
            "previous_response_id",
        ),
        (json!({"conversation":"conv_1"}), "conversation"),
        (json!({"background":true}), "background"),
        (json!({"reasoning":{"effort":"loud"}}), "reasoning"),
        (json!({"reasoning":{"effort":3}}), "reasoning"),
        (json!({"reasoning":{"summary":"verbose"}}), "summary"),
        (json!({"reasoning":"low"}), "reasoning"),
        (json!({"include":["file_search_call.results"]}), "include"),
        (
            json!({"include":["reasoning.encrypted_content","message.output_text.logprobs"]}),
            "include",
        ),
        (json!({"include":"reasoning.encrypted_content"}), "include"),
        (json!({"truncation":"auto"}), "truncation"),
        (json!({"truncation":"sometimes"}), "truncation"),
        (json!({"store":"true"}), "store"),
        (json!({"store":1}), "store"),
        (json!({"background":"true"}), "background"),
        (json!({"background":0}), "background"),
        (json!({"tool_choice":"sometimes"}), "sometimes"),
        (
            json!({"input":[{"type":"reasoning","summary":[]}]}),
            "input has no item that can be carried",
        ),
        (
            json!({"input":[{"role":"user","content":[{"type":"input_file","file_id":"f"}]}]}),
            "input_file",
        ),
        (
            json!({"input":[{"role":"user","content":[{"type":"input_image","file_id":"f"}]}]}),
            "image_url",
        ),
        (
            json!({"input":[{"role":"user","content":[{"type":"output_text","text":"x"}]}]}),
            "output_text",
        ),
        (
            json!({"input":[{"role":"assistant","content":[{"type":"input_text","text":"x"}]}]}),
            "input_text",
        ),
        (
            json!({"input":[{"role":"assistant","content":[{"type":"refusal","refusal":"no"}]}]}),
            "refusal",
        ),
        (
            json!({"input":[{"role":"user","content":[{"type":"input_text","text":"x","bogus":1}]}]}),
            "bogus",
        ),
        (json!({"input":[{"role":"tool","content":"x"}]}), "tool"),
        (json!({"input":[{"role":"user"}]}), "content"),
        (
            json!({"input":[{"type":"function_call","name":"w","arguments":"{}"}]}),
            "call_id",
        ),
        (
            json!({"input":[{"type":"function_call_output","call_id":"c","output":5}]}),
            "output",
        ),
        (
            json!({"input":[{"type":"function_call_output","output":"x"}]}),
            "call_id",
        ),
        (json!({"input":[]}), "input"),
        (json!({"input":5}), "input"),
        (json!({"input":"x","stream":"yes"}), "stream"),
    ];
    for (extra, want) in table {
        let mut body = json!({"model":"m","input":"x"});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let m = refused(body.clone());
        assert!(m.contains(want), "{body}: {m}");
    }
    // Falsy forms of the refused fields are accepted.
    ok(
        json!({"model":"m","input":"x","store":false,"background":false,"previous_response_id":null,"conversation":null,"reasoning":null}),
    );
    // No model, or no input.
    assert!(refused(json!({"input":"x"})).contains("model"));
    assert!(refused(json!({"model":"m"})).contains("input"));
}

const FIXTURE: &str = include_str!("../../../../tests/fixtures/agents/codex-0.160.1.json");

#[test]
fn codex_request_parses() {
    let r = ok(serde_json::from_str(FIXTURE).unwrap());
    assert_eq!(r.reasoning_effort.as_deref(), Some("medium"));
    assert!(r.stream);
    for name in [
        "client_metadata",
        "text.verbosity",
        "tools[8]:tool_search",
        "tools[9]:web_search",
    ] {
        assert!(
            r.dropped.contains(&name.to_string()),
            "{name}: {:?}",
            r.dropped
        );
    }
    // function tools and the freeform apply_patch survive
    assert_eq!(r.tools.len(), 8);
    let patch = r.tools.iter().find(|t| t.name == "apply_patch").unwrap();
    assert!(patch.freeform);
    assert_eq!(patch.parameters, Tool::freeform_parameters());
    assert!(
        patch
            .description
            .as_deref()
            .unwrap()
            .contains("Input grammar:\n")
    );
    assert!(
        r.tools
            .iter()
            .filter(|t| !t.freeform)
            .all(|t| t.strict.is_some())
    );
    // the developer message is a system message
    assert_eq!(r.messages[0].role, Role::System);
    assert_eq!(r.messages[1].role, Role::System);
    assert_eq!(r.messages[2].role, Role::User);
}

#[test]
fn developer_messages_become_system() {
    let r = ok(json!({"model":"m","input":[
        {"type":"message","role":"developer","content":[{"type":"input_text","text":"d"}]},
        {"type":"message","role":"user","content":[{"type":"input_text","text":"u"}]}]}));
    assert_eq!(r.messages[0], Message::text(Role::System, "d"));
    assert_eq!(r.messages[1], Message::text(Role::User, "u"));
}

#[test]
fn unknown_fields_items_and_tools_are_dropped_and_named() {
    let r = ok(json!({"model":"m","bogus":1,"nothing":null,
        "input":[{"type":"web_search_call","id":"x"},{"role":"user","content":"hi"}],
        "tools":[{"type":"function","name":"w","extra":1},{"type":"namespace","name":"n","tools":[]}],
        "tool_choice":{"type":"file_search"},
        "reasoning":{"effort":"low","mode":"pro"}}));
    assert_eq!(
        r.dropped,
        vec![
            "bogus",
            "input[0]:web_search_call",
            "reasoning.mode",
            "tools[0].extra",
            "tools[1]:namespace",
            "tool_choice:file_search"
        ]
    );
    assert_eq!(r.tool_choice, Some(ToolChoice::Auto));
    assert_eq!(r.tools.len(), 1);
    // a list of allowed tools would change the meaning: refused, not dropped
    let m = refused(json!({"model":"m","input":"x",
        "tools":[{"type":"function","name":"w"}],
        "tool_choice":{"type":"allowed_tools"}}));
    assert!(m.contains("allowed_tools"), "{m}");
    // with no tool left, a choice has nothing to choose from
    let r = ok(
        json!({"model":"m","input":"x","tools":[{"type":"web_search"}],"tool_choice":"required"}),
    );
    assert_eq!(r.tool_choice, None);
    assert!(r.dropped.contains(&"tool_choice".to_string()));
}

#[test]
fn custom_tool_round_trip() {
    let body = json!({"model":"m","tools":[{"type":"custom","name":"apply_patch","description":"edit files",
            "format":{"type":"grammar","syntax":"lark","definition":"start: x"}}],
        "input":[{"role":"user","content":"go"},
            {"type":"custom_tool_call","call_id":"c1","name":"apply_patch","input":"*** Begin Patch","status":"completed"},
            {"type":"custom_tool_call_output","call_id":"c1","output":"done"}]});
    let r = ok(body);
    assert!(r.tools[0].freeform);
    assert_eq!(
        r.tools[0].description.as_deref(),
        Some("edit files\n\nInput grammar:\nstart: x")
    );
    assert_eq!(r.messages.len(), 3);
    assert_eq!(r.messages[1].role, Role::Assistant);
    assert_eq!(r.messages[1].tool_calls[0].id, "c1");
    assert_eq!(r.messages[1].tool_calls[0].name, "apply_patch");
    assert_eq!(
        serde_json::from_str::<Value>(&r.messages[1].tool_calls[0].arguments).unwrap(),
        json!({"input":"*** Begin Patch"})
    );
    assert_eq!(r.messages[2].role, Role::Tool);
    assert_eq!(r.messages[2].tool_call_id.as_deref(), Some("c1"));
    assert_eq!(r.messages[2].joined_text(), "done");

    // The answer: a call to the freeform tool is a custom_tool_call item.
    let echo = Echo::of(&r);
    let a = answer(
        "",
        vec![ToolCall {
            id: "c2".into(),
            name: "apply_patch".into(),
            arguments: r#"{"input":"*** Begin Patch"}"#.into(),
        }],
        Some(FinishReason::ToolCalls),
    );
    let v = render_response(&a, "resp_a", 1, &echo);
    let item = &v["output"][0];
    assert_eq!(item["type"], "custom_tool_call");
    assert_eq!(item["call_id"], "c2");
    assert_eq!(item["name"], "apply_patch");
    assert_eq!(item["input"], "*** Begin Patch");
    assert_eq!(v["tools"][0]["type"], "custom");

    // Streamed: the input arrives whole once the arguments are complete.
    let evs = [
        StreamEvent::ToolCallStart {
            index: 0,
            id: "c2".into(),
            name: "apply_patch".into(),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments: r#"{"inp"#.into(),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments: r#"ut":"*** Begin Patch"}"#.into(),
        },
        StreamEvent::Done {
            finish_reason: Some(FinishReason::ToolCalls),
            usage: None,
        },
    ];
    let mut renderer = renderer("resp_a", "m", 1, echo);
    let out: String = evs.iter().map(|e| renderer.render(e)).collect();
    assert!(!out.contains("function_call_arguments"), "{out}");
    assert!(out.contains(r#""type":"custom_tool_call""#));
    assert_eq!(
        out.matches("response.custom_tool_call_input.delta").count() / 2,
        1
    );
    assert!(out.contains(r#""delta":"*** Begin Patch""#));
    assert!(out.contains(r#""input":"*** Begin Patch""#));
    let done: Vec<&str> = out
        .split("event: response.output_item.done\ndata: ")
        .skip(1)
        .collect();
    assert_eq!(done.len(), 1, "{out}");
    let done: Value = serde_json::from_str(done[0].lines().next().unwrap()).unwrap();
    assert_eq!(done["item"]["type"], "custom_tool_call");
    assert_eq!(done["item"]["status"], "completed");
    assert_eq!(done["item"]["input"], "*** Begin Patch");
}

#[test]
fn tool_output_may_be_text_parts() {
    let r = ok(json!({"model":"m","input":[
        {"type":"function_call","call_id":"c","name":"f","arguments":"{}"},
        {"type":"function_call_output","call_id":"c","output":[{"type":"input_text","text":"a"},{"type":"input_text","text":"b"}]}]}));
    assert_eq!(r.messages[1].joined_text(), "ab");
}

#[test]
fn reasoning_effort_summary_include_and_truncation_are_accepted() {
    for e in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
        let r = ok(json!({"model":"m","input":"x","reasoning":{"effort":e}}));
        assert_eq!(r.reasoning_effort.as_deref(), Some(e));
    }
    let r = ok(
        json!({"model":"m","input":"x","reasoning":{"effort":null,"summary":"auto","generate_summary":"concise"}}),
    );
    assert_eq!(r.reasoning_effort, None);
    assert_eq!(
        ok(json!({"model":"m","input":"x","reasoning":null})).reasoning_effort,
        None
    );
    // The summary is accepted and ignored: nothing of it reaches the request.
    let r = ok(json!({"model":"m","input":"x","reasoning":{"summary":"detailed"}}));
    assert_eq!(r.reasoning_effort, None);
    ok(json!({"model":"m","input":"x","include":["reasoning.encrypted_content"]}));
    ok(json!({"model":"m","input":"x","include":[]}));
    ok(json!({"model":"m","input":"x","include":null,"truncation":null}));
    ok(json!({"model":"m","input":"x","truncation":"disabled"}));
    ok(json!({"model":"m","input":"x","store":false,"background":false}));
}

#[test]
fn reasoning_items_are_accepted_and_dropped() {
    let r = ok(json!({"model":"m","input":[
        {"role":"user","content":"weather?"},
        {"type":"reasoning","id":"rs_1","summary":[{"type":"summary_text","text":"thinking"}],"encrypted_content":"abc","status":"completed"},
        {"type":"function_call","call_id":"c1","name":"w","arguments":"{}"},
        {"type":"reasoning","id":"rs_2","summary":[]},
        {"type":"function_call","call_id":"c2","name":"x","arguments":"{}"},
        {"type":"function_call_output","call_id":"c1","output":"a"},
        {"type":"function_call_output","call_id":"c2","output":"b"}
    ]}));
    // The two calls stay one assistant turn; no message stands for the reasoning.
    assert_eq!(r.messages.len(), 4);
    assert_eq!(r.messages[1].tool_calls.len(), 2);
    // Only reasoning in the input is still an empty conversation.
    assert!(
        refused(json!({"model":"m","input":[{"type":"reasoning","summary":[]}]})).contains("input")
    );
}

fn answer(content: &str, calls: Vec<ToolCall>, finish: Option<FinishReason>) -> ChatResponse {
    ChatResponse {
        id: "c".into(),
        model: "m".into(),
        content: content.into(),
        tool_calls: calls,
        finish_reason: finish,
        usage: Some(Usage {
            input_tokens: Some(4),
            output_tokens: Some(2),
            ..Default::default()
        }),
    }
}

fn echo() -> Echo {
    Echo::of(&ok(json!({"model":"m","input":"x"})))
}

#[test]
fn renders_a_response_with_text_and_calls() {
    let r = answer(
        "hello",
        vec![ToolCall {
            id: "call_1".into(),
            name: "w".into(),
            arguments: "{\"a\":1}".into(),
        }],
        Some(FinishReason::ToolCalls),
    );
    let v = render_response(&r, "resp_abc", 77, &echo());
    assert_eq!(v["id"], "resp_abc");
    assert_eq!(v["object"], "response");
    assert_eq!(v["created_at"], 77);
    assert_eq!(v["status"], "completed");
    assert_eq!(v["incomplete_details"], Value::Null);
    assert_eq!(v["error"], Value::Null);
    assert_eq!(v["model"], "m");
    assert_eq!(v["parallel_tool_calls"], true);
    assert_eq!(v["tool_choice"], "auto");
    assert_eq!(v["tools"], json!([]));
    let out = v["output"].as_array().unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out[0]["type"], "message");
    assert_eq!(out[0]["role"], "assistant");
    assert_eq!(out[0]["status"], "completed");
    assert_eq!(
        out[0]["content"],
        json!([{"type":"output_text","text":"hello","annotations":[]}])
    );
    assert!(out[0]["id"].as_str().unwrap().starts_with("msg_"));
    assert_eq!(out[1]["type"], "function_call");
    assert_eq!(out[1]["call_id"], "call_1");
    assert_eq!(out[1]["name"], "w");
    assert_eq!(out[1]["arguments"], "{\"a\":1}");
    assert!(out[1]["id"].as_str().unwrap().starts_with("fc_"));
    assert_ne!(out[0]["id"], out[1]["id"]);
    assert_eq!(v["usage"]["input_tokens"], 4);
    assert_eq!(v["usage"]["output_tokens"], 2);
    assert_eq!(v["usage"]["total_tokens"], 6);
    // Counts nobody reported are left out, not written as 0.
    assert!(v["usage"].get("input_tokens_details").is_none());
    assert!(v["usage"].get("output_tokens_details").is_none());
}

#[test]
fn calls_only_have_no_message_and_empty_arguments_are_an_object() {
    let r = answer(
        "",
        vec![ToolCall {
            id: "c".into(),
            name: "w".into(),
            arguments: String::new(),
        }],
        Some(FinishReason::ToolCalls),
    );
    let v = render_response(&r, "resp_a", 1, &echo());
    assert_eq!(v["output"].as_array().unwrap().len(), 1);
    assert_eq!(v["output"][0]["arguments"], "{}");
}

#[test]
fn finish_reasons_map_to_status() {
    let v = render_response(
        &answer("a", vec![], Some(FinishReason::Length)),
        "resp_a",
        1,
        &echo(),
    );
    assert_eq!(v["status"], "incomplete");
    assert_eq!(
        v["incomplete_details"],
        json!({"reason":"max_output_tokens"})
    );
    let v = render_response(
        &answer("a", vec![], Some(FinishReason::ContentFilter)),
        "resp_a",
        1,
        &echo(),
    );
    assert_eq!(v["status"], "incomplete");
    assert_eq!(v["incomplete_details"], json!({"reason":"content_filter"}));
    for f in [
        None,
        Some(FinishReason::Stop),
        Some(FinishReason::ToolCalls),
    ] {
        let v = render_response(&answer("a", vec![], f), "resp_a", 1, &echo());
        assert_eq!(v["status"], "completed");
    }
    let mut r = answer("a", vec![], None);
    r.usage = None;
    assert_eq!(
        render_response(&r, "resp_a", 1, &echo())["usage"],
        Value::Null
    );
}

#[test]
fn the_response_repeats_the_request_settings() {
    let req = ok(
        json!({"model":"m","input":"x","temperature":0.2,"top_p":0.5,"max_output_tokens":7,
        "parallel_tool_calls":false,"tool_choice":"required",
        "tools":[{"type":"function","name":"w","description":"d","parameters":{"type":"object"},"strict":false}]}),
    );
    let v = render_response(&answer("a", vec![], None), "resp_a", 1, &Echo::of(&req));
    assert_eq!(v["parallel_tool_calls"], false);
    assert_eq!(v["tool_choice"], "required");
    assert_eq!(v["max_output_tokens"], 7);
    assert_eq!(v["top_p"], 0.5);
    assert_eq!(
        v["tools"],
        json!([{"type":"function","name":"w","description":"d","parameters":{"type":"object"},"strict":false}])
    );
    let req = ok(json!({"model":"m","input":"x","tool_choice":{"type":"function","name":"w"}}));
    assert_eq!(
        Echo::of(&req).tool_choice,
        json!({"type":"function","name":"w"})
    );
}

/// `(event name, data)` of every event.
pub(crate) fn events(body: &str) -> Vec<(String, Value)> {
    body.split("\n\n")
        .filter(|e| !e.trim().is_empty())
        .map(|e| {
            let name = e.lines().find_map(|l| l.strip_prefix("event: ")).unwrap();
            let data = e.lines().find_map(|l| l.strip_prefix("data: ")).unwrap();
            let v: Value = serde_json::from_str(data).unwrap();
            assert_eq!(v["type"], name, "{e}");
            (name.to_string(), v)
        })
        .collect()
}

fn stream(evs: &[StreamEvent]) -> String {
    let mut r = renderer("resp_abc", "m", 5, echo());
    evs.iter().map(|e| r.render(e)).collect()
}

fn text_two_calls() -> Vec<StreamEvent> {
    vec![
        StreamEvent::Delta { text: "Hel".into() },
        StreamEvent::Delta { text: "lo".into() },
        StreamEvent::ToolCallStart {
            index: 0,
            id: "call_a".into(),
            name: "w".into(),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments: "{\"a\":".into(),
        },
        StreamEvent::ToolCallStart {
            index: 1,
            id: "call_b".into(),
            name: "x".into(),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments: "1}".into(),
        },
        StreamEvent::ToolCallDelta {
            index: 1,
            arguments: "{}".into(),
        },
        StreamEvent::Done {
            finish_reason: Some(FinishReason::ToolCalls),
            usage: Some(Usage {
                input_tokens: Some(3),
                output_tokens: Some(8),
                ..Default::default()
            }),
        },
    ]
}

#[test]
fn a_stream_of_text_then_two_calls_is_ordered_and_consistent() {
    let all = events(&stream(&text_two_calls()));
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.content_part.added",
            "response.output_text.delta",
            "response.output_text.delta",
            "response.output_item.added",
            "response.function_call_arguments.delta",
            "response.output_item.added",
            "response.function_call_arguments.delta",
            "response.function_call_arguments.delta",
            "response.output_text.done",
            "response.content_part.done",
            "response.output_item.done",
            "response.function_call_arguments.done",
            "response.output_item.done",
            "response.function_call_arguments.done",
            "response.output_item.done",
            "response.completed",
        ]
    );
    // sequence_number counts 0.. without a gap.
    for (i, (_, v)) in all.iter().enumerate() {
        assert_eq!(v["sequence_number"], i, "{v}");
    }
    // Created and in_progress carry an empty in-progress response.
    assert_eq!(all[0].1["response"]["status"], "in_progress");
    assert_eq!(all[0].1["response"]["output"], json!([]));
    assert_eq!(all[0].1["response"]["id"], "resp_abc");
    assert_eq!(all[1].1["response"]["status"], "in_progress");
    // The text is output 0, the calls 1 and 2.
    let msg_id = all[2].1["item"]["id"].as_str().unwrap().to_string();
    assert_eq!(all[2].1["output_index"], 0);
    assert_eq!(all[2].1["item"]["type"], "message");
    assert_eq!(all[2].1["item"]["status"], "in_progress");
    assert_eq!(all[2].1["item"]["content"], json!([]));
    assert_eq!(all[3].1["item_id"], msg_id.as_str());
    assert_eq!(all[3].1["content_index"], 0);
    assert_eq!(
        all[3].1["part"],
        json!({"type":"output_text","text":"","annotations":[]})
    );
    assert_eq!(all[4].1["delta"], "Hel");
    assert_eq!(all[4].1["item_id"], msg_id.as_str());
    assert_eq!(all[4].1["output_index"], 0);
    assert_eq!(all[4].1["logprobs"], json!([]));
    let fc_a = all[6].1["item"]["id"].as_str().unwrap().to_string();
    let fc_b = all[8].1["item"]["id"].as_str().unwrap().to_string();
    assert_ne!(fc_a, fc_b);
    assert_eq!(all[6].1["output_index"], 1);
    assert_eq!(all[6].1["item"]["type"], "function_call");
    assert_eq!(all[6].1["item"]["call_id"], "call_a");
    assert_eq!(all[6].1["item"]["name"], "w");
    assert_eq!(all[6].1["item"]["arguments"], "");
    assert_eq!(all[8].1["output_index"], 2);
    // Argument deltas name their item and output index.
    assert_eq!(all[7].1["item_id"], fc_a.as_str());
    assert_eq!(all[7].1["output_index"], 1);
    assert_eq!(all[9].1["item_id"], fc_a.as_str());
    assert_eq!(all[9].1["delta"], "1}");
    assert_eq!(all[10].1["item_id"], fc_b.as_str());
    assert_eq!(all[10].1["output_index"], 2);
    // The closing events repeat the whole text and arguments.
    assert_eq!(all[11].1["text"], "Hello");
    assert_eq!(all[11].1["item_id"], msg_id.as_str());
    assert_eq!(all[11].1["content_index"], 0);
    assert_eq!(all[11].1["output_index"], 0);
    assert_eq!(all[11].1["logprobs"], json!([]));
    assert_eq!(all[12].1["content_index"], 0);
    assert_eq!(all[12].1["item_id"], msg_id.as_str());
    assert_eq!(all[12].1["output_index"], 0);
    // The same index on the delta events and on content_part.added.
    assert_eq!(all[3].1["output_index"], 0);
    assert_eq!(all[5].1["content_index"], 0);
    assert_eq!(all[5].1["item_id"], msg_id.as_str());
    assert_eq!(all[5].1["output_index"], 0);
    assert_eq!(
        all[12].1["part"],
        json!({"type":"output_text","text":"Hello","annotations":[]})
    );
    assert_eq!(all[13].1["item"]["status"], "completed");
    assert_eq!(all[13].1["item"]["content"][0]["text"], "Hello");
    assert_eq!(all[14].1["arguments"], "{\"a\":1}");
    assert_eq!(all[14].1["output_index"], 1);
    assert_eq!(all[15].1["item"]["arguments"], "{\"a\":1}");
    assert_eq!(all[15].1["item"]["status"], "completed");
    assert_eq!(all[16].1["arguments"], "{}");
    assert_eq!(all[17].1["output_index"], 2);
    // The final response has the same items.
    let fin = &all[18].1["response"];
    assert_eq!(fin["status"], "completed");
    assert_eq!(fin["output"].as_array().unwrap().len(), 3);
    assert_eq!(fin["output"][0]["id"], msg_id.as_str());
    assert_eq!(fin["output"][1]["id"], fc_a.as_str());
    assert_eq!(fin["output"][1]["arguments"], "{\"a\":1}");
    assert_eq!(fin["output"][2]["id"], fc_b.as_str());
    assert_eq!(fin["usage"]["total_tokens"], 11);
    // No [DONE] on this API.
    assert!(!stream(&text_two_calls()).contains("[DONE]"));
}

#[test]
fn a_length_stop_ends_with_incomplete() {
    let all = events(&stream(&[
        StreamEvent::Delta { text: "a".into() },
        StreamEvent::Done {
            finish_reason: Some(FinishReason::Length),
            usage: None,
        },
    ]));
    let (name, last) = all.last().unwrap();
    assert_eq!(name, "response.incomplete");
    assert_eq!(last["response"]["status"], "incomplete");
    assert_eq!(
        last["response"]["incomplete_details"],
        json!({"reason":"max_output_tokens"})
    );
    assert_eq!(last["response"]["usage"], Value::Null);
}

#[test]
fn text_after_a_call_joins_the_one_message_and_empty_arguments_get_an_object() {
    let all = events(&stream(&[
        StreamEvent::ToolCallStart {
            index: 0,
            id: "c".into(),
            name: "w".into(),
        },
        StreamEvent::Delta {
            text: "late".into(),
        },
        StreamEvent::Done {
            finish_reason: Some(FinishReason::ToolCalls),
            usage: None,
        },
    ]));
    let fin = &all.last().unwrap().1["response"];
    assert_eq!(fin["output"][0]["type"], "function_call");
    assert_eq!(fin["output"][0]["arguments"], "{}");
    assert_eq!(fin["output"][1]["type"], "message");
    assert_eq!(fin["output"][1]["content"][0]["text"], "late");
    // Every delta names an output index that was added before it.
    let mut added = Vec::new();
    for (n, v) in &all {
        if n == "response.output_item.added" {
            added.push(v["output_index"].as_u64().unwrap());
        }
        if n.ends_with(".delta") {
            assert!(added.contains(&v["output_index"].as_u64().unwrap()), "{n}");
        }
    }
    for (i, (_, v)) in all.iter().enumerate() {
        assert_eq!(v["sequence_number"], i);
    }
}

#[test]
fn an_empty_answer_still_opens_and_completes() {
    let all = events(&stream(&[StreamEvent::Done {
        finish_reason: None,
        usage: None,
    }]));
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "response.created",
            "response.in_progress",
            "response.completed"
        ]
    );
}

#[test]
fn a_stream_error_is_an_error_event_with_the_next_sequence_number() {
    let mut r = renderer("resp_abc", "m", 5, echo());
    let a = r.render(&StreamEvent::Delta { text: "a".into() });
    let n = events(&a).len();
    let e = events(&r.error("lost"));
    assert_eq!(e[0].0, "error");
    assert_eq!(e[0].1["message"], "lost");
    assert_eq!(e[0].1["sequence_number"], n);
    assert!(e[0].1["code"].is_null() || e[0].1["code"].is_string());
    // Before anything was sent the error is still sequence 0.
    let mut r = renderer("resp_abc", "m", 5, echo());
    assert_eq!(events(&r.error("x"))[0].1["sequence_number"], 0);
}

#[test]
fn an_item_reference_is_refused() {
    let m = refused(json!({"model":"m",
        "input":[{"role":"user","content":"hi"},{"type":"item_reference","id":"x"}]}));
    assert_eq!(m, "input[1]: 'item_reference' is not supported yet");
}

#[test]
fn assistant_items_in_a_row_are_one_turn() {
    let call = json!({"type":"function_call","call_id":"c","name":"w","arguments":"{}"});
    let text = |t: &str| json!({"role":"assistant","content":t});
    let r = ok(json!({"model":"m","input":[
        call, text("a"), text("b"),
        {"type":"function_call_output","call_id":"c","output":"sunny"}]}));
    assert_eq!(r.messages.len(), 2);
    assert_eq!(r.messages[0].role, Role::Assistant);
    assert_eq!(r.messages[0].tool_calls.len(), 1);
    assert_eq!(
        r.messages[0].content,
        vec![Part::Text("a".into()), Part::Text("b".into())]
    );
    assert_eq!(r.messages[1].role, Role::Tool);

    let r = ok(json!({"model":"m","input":[
        text("a"), {"role":"user","content":"u"}, text("b")]}));
    assert_eq!(r.messages.len(), 3);
}
