// SPDX-License-Identifier: Apache-2.0
//! A tool that asks before it runs, answered three ways: allow once, allow always and deny.
//!
//! `cargo run -p sarathi --example approval`
//!
//! The model is a script, so no key or network is needed; `offline_agent.rs` explains it. With a real provider, the
//! permission host is where your program asks the person in front of it.

use std::collections::VecDeque;
use std::error::Error;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use sarathi::AgentBuilder;
use sarathi::agent::ToolDef;
use sarathi::agent::anthropic;
use sarathi::agent::driver::{AskContext, AskReply, PermissionHost};
use sarathi::agent::driver::{BoxFuture, CallFailure, ModelCaller, Received, SendContext};
use sarathi::protocol::{CallId, Decision, ErrorKind, Op, RawJson};
use sarathi::provider::Endpoint;
use sarathi::session_log::RequestParts;
use sarathi::tools::{BoxFuture as ToolFuture, CallContext, Tool, ToolSpec};
use serde_json::{Value, json};

/// A tool with side effects, so the default mode asks before each call.
struct SendNote;

impl Tool for SendNote {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "send_note",
            "Sends a note to the team.",
            json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}),
        )
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        _: &'a CallContext,
    ) -> ToolFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let text = input["text"].as_str().ok_or("`text` is missing")?;
            println!("  (sent: {text})");
            Ok("sent".to_owned())
        })
    }
}

/// Answers each ask with the next decision in the list, and denies once the list is used up.
struct Answers(Mutex<VecDeque<Decision>>);

impl PermissionHost for Answers {
    fn ask(&self, cx: &AskContext<'_>) -> AskReply {
        let decision = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or_else(|| Decision::Deny {
                reason: "no answer".into(),
            });
        println!("ask: {} {} -> {decision:?}", cx.tool, cx.input.as_str());
        AskReply::Decided(decision)
    }
}

/// A model that gives its answers in order, in the Anthropic Messages format.
struct Scripted(Mutex<VecDeque<RawJson>>);

impl Scripted {
    fn new(answers: impl IntoIterator<Item = Value>) -> Result<Self, Box<dyn Error>> {
        let bodies = answers
            .into_iter()
            .map(|content| {
                let stop = if content[0]["type"] == "tool_use" {
                    "tool_use"
                } else {
                    "end_turn"
                };
                RawJson::from_string(
                    json!({
                        "id": "msg_01", "type": "message", "role": "assistant", "model": "scripted",
                        "content": content, "stop_reason": stop,
                        "usage": {"input_tokens": 10, "output_tokens": 5},
                    })
                    .to_string(),
                )
            })
            .collect::<Result<_, _>>()?;
        Ok(Scripted(Mutex::new(bodies)))
    }
}

impl ModelCaller for Scripted {
    type Prepared = Vec<u8>;

    fn protocol(&self) -> &str {
        anthropic::PROTOCOL
    }

    fn params(&self) -> RawJson {
        RawJson::from_string(json!({"model": "scripted", "max_tokens": 1024}).to_string())
            .unwrap_or_else(|_| RawJson::null())
    }

    fn render_tools(&self, tools: &[ToolDef]) -> Result<Option<RawJson>, CallFailure> {
        anthropic::render_tools(tools)
    }

    fn result_block(&self, call: &CallId, content: &RawJson, is_error: bool) -> RawJson {
        anthropic::result_block(call, content, is_error)
    }

    fn prepare(&self, parts: &RequestParts<'_>) -> Result<(Vec<u8>, Vec<u8>), CallFailure> {
        let request =
            anthropic::request(parts).map_err(|e| CallFailure::new(ErrorKind::Upstream, e))?;
        let body = request.body(Endpoint::Messages);
        Ok((body.clone(), body))
    }

    fn send(&self, _body: Vec<u8>, _: SendContext) -> BoxFuture<'_, Result<Received, CallFailure>> {
        let next = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        Box::pin(std::future::ready(match next {
            Some(body) => anthropic::answer(&body),
            None => Err(CallFailure::new(ErrorKind::Upstream, "the script is over")),
        }))
    }

    fn read(&self, body: &RawJson, content: Range<u32>) -> Result<Received, CallFailure> {
        let mut received = anthropic::answer(body)?;
        received.content = content;
        Ok(received)
    }
}

/// A script step that calls `send_note`.
fn call(id: &str, text: &str) -> Value {
    json!([{"type": "tool_use", "id": id, "name": "send_note", "input": {"text": text}}])
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let model = Scripted::new([
        call("toolu_01", "build is green"),
        call("toolu_02", "release is tagged"),
        call("toolu_03", "release is tagged"),
        call("toolu_04", "ship it now"),
        json!([{"type": "text", "text": "Done."}]),
    ])?;

    // "Allow always" covers this tool with this same input, so the third call is not asked.
    let answers = Answers(Mutex::new(VecDeque::from([
        Decision::AllowOnce,
        Decision::AllowAlways,
        Decision::Deny {
            reason: "not before Monday".into(),
        },
    ])));

    let (mut agent, _handle) = AgentBuilder::new(model, "You send notes.")
        .tool(SendNote)
        .permissions(answers)
        .build()
        .await?;

    let content = RawJson::string("Tell the team about the release.");
    let end = agent
        .run_turn(Op::UserMessage { content }, &mut |_| {})
        .await?;
    println!(
        "{:?}: {}",
        end.outcome,
        end.reply.as_deref().unwrap_or("(none)")
    );
    Ok(())
}
