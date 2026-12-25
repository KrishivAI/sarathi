// SPDX-License-Identifier: Apache-2.0
//! A session that is stopped and then resumed from its log, in a file store.
//!
//! `cargo run -p sarathi --example resume`
//!
//! The model is a script, so no key or network is needed; `offline_agent.rs` explains it.

use std::collections::VecDeque;
use std::error::Error;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use sarathi::AgentBuilder;
use sarathi::agent::ToolDef;
use sarathi::agent::anthropic;
use sarathi::agent::driver::{BoxFuture, CallFailure, ModelCaller, Received, SendContext};
use sarathi::protocol::{CallId, ErrorKind, Op, RawJson};
use sarathi::provider::Endpoint;
use sarathi::session_log::{JsonlStore, RequestParts};
use serde_json::{Value, json};

const SYSTEM: &str = "You are a helpful assistant.";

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

/// A scripted model that gives one text answer.
fn says(text: &str) -> Result<Scripted, Box<dyn Error>> {
    Scripted::new([json!([{"type": "text", "text": text}])])
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;

    // The first run: one turn, then the program "stops" by dropping the agent.
    let (mut agent, _handle) = AgentBuilder::new(says("The header is blue now.")?, SYSTEM)
        .store(JsonlStore::new(dir.path()))
        .build()
        .await?;
    let content = RawJson::string("Make the header blue.");
    let end = agent
        .run_turn(Op::UserMessage { content }, &mut |_| {})
        .await?;
    println!("first run: {}", end.reply.as_deref().unwrap_or("(none)"));
    let session = agent.session();
    drop(agent);

    // A later run: the same system prompt and tools, and the session id. The log holds the rest.
    let (mut agent, _handle) = AgentBuilder::new(says("I made the header blue.")?, SYSTEM)
        .store(JsonlStore::new(dir.path()))
        .resume(session)
        .await?;
    println!(
        "resumed with {} entries in the log",
        agent.log().entries().len()
    );
    let content = RawJson::string("What did you change?");
    let end = agent
        .run_turn(Op::UserMessage { content }, &mut |_| {})
        .await?;
    println!("second run: {}", end.reply.as_deref().unwrap_or("(none)"));
    Ok(())
}
