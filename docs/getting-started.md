# Getting started

From an empty project to an agent that runs offline: no network and no API key. The model is a script, so you can see
the whole loop before you pay for a call. You need Rust 1.94 or newer.

## 1. Create a project

```text
cargo new hello-agent
cd hello-agent
```

Sarathi is not on crates.io yet, so take it from git:

```text
cargo add sarathi --git https://github.com/KrishivAI/sarathi
cargo add serde_json
cargo add tokio --features macros,rt
```

The code below goes into `src/main.rs`, in order. Together it is
[`offline_agent.rs`](../crates/sarathi/examples/offline_agent.rs).

## 2. Import what you need

```rust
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
use sarathi::session_log::RequestParts;
use sarathi::tools::{BoxFuture as ToolFuture, CallContext, Tool, ToolSpec};
use serde_json::{Value, json};
```

## 3. Give the agent a tool

A tool has a name, a description, a JSON schema for its input and a function. `read_only` says it changes nothing, so
it runs without asking.

```rust
/// Counts the words of a text. It is read-only, so it runs without an ask.
struct WordCount;

impl Tool for WordCount {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "word_count",
            "Counts the words of a text.",
            json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}),
        )
        .read_only()
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        _: &'a CallContext,
    ) -> ToolFuture<'a, Result<String, String>> {
        let out = input
            .get("text")
            .and_then(Value::as_str)
            .map(|t| t.split_whitespace().count().to_string())
            .ok_or_else(|| "word_count needs a `text`".to_owned());
        Box::pin(std::future::ready(out))
    }
}
```

## 4. Add a model

A model is a [`ModelCaller`](../crates/sarathi-core/src/driver.rs). This one answers from a list. For a real model, use
`AnthropicCaller` or `OpenAiCaller` in its place.

```rust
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
```

## 5. Build the agent and run a turn

```rust
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let model = Scripted::new([
        json!([{"type": "tool_use", "id": "toolu_1", "name": "word_count",
                "input": {"text": "the quick brown fox"}}]),
        json!([{"type": "text", "text": "The text has 4 words."}]),
    ])?;

    // The handle steers or interrupts a turn from another task; this example has no use for it.
    let (mut agent, _handle) = AgentBuilder::new(model, "You count words.")
        .tool(WordCount)
        .build()
        .await?;

    let question = Op::UserMessage {
        content: RawJson::string("How many words are in 'the quick brown fox'?"),
    };
    let end = agent
        .run_turn(question, &mut |event| println!("event: {event:?}"))
        .await?;

    println!("outcome: {:?}", end.outcome);
    println!("reply: {}", end.reply.as_deref().unwrap_or("(none)"));
    Ok(())
}
```

```text
cargo run
```

## Next

- [`approval.rs`](../crates/sarathi/examples/approval.rs): a tool that asks first, with allow once, allow always and
  deny.
- [`resume.rs`](../crates/sarathi/examples/resume.rs): stop a session and resume it from its log.

In a clone of the repository, run any of them with `cargo run -p sarathi --example <name>`.
