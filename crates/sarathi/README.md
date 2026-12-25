# sarathi

Sarathi: an embeddable agent harness in Rust (the facade crate).

Sarathi runs agents safely with **your** tools inside **your** application. It provides the run loop, context and
compaction, tools and permissions, and an append-only session log. It is not a workflow framework and not a model
gateway.

This crate is the one dependency a host needs. Each layer crate is re-exported under a short name, and the run loop's
main types sit at the root:

| Module | Crate | Layer |
|---|---|---|
| `protocol` | `sarathi-protocol` | S0: shared types |
| `provider` | `sarathi-provider` | S1: provider wire clients |
| `session_log` | `sarathi-log` | S1: the session log |
| `tools` | `sarathi-tools` | S2: tools, permissions, hooks |
| `context` | `sarathi-context` | S2: context management |
| `agent` | `sarathi-core` | S3: the run loop and its driver |

No module is named like a standard or common crate (`core`, `log`), so `use sarathi::*;` keeps those paths.

## An agent

`AgentBuilder` puts a model, a system prompt and tools together. This agent calls the Anthropic API: set
`ANTHROPIC_API_KEY` and `MODEL` (a model id) before you run it.

In your `Cargo.toml`:

```toml
[dependencies]
sarathi = "0.1"
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt"] }
```

```rust,no_run
use sarathi::AgentBuilder;
use sarathi::agent::anthropic::AnthropicCaller;
use sarathi::protocol::{Op, RawJson};
use sarathi::provider::{Chain, Client, Slot, Target};
use sarathi::tools::{BoxFuture, CallContext, Tool, ToolSpec};
use serde_json::{Value, json};

struct WordCount;

impl Tool for WordCount {
    fn spec(&self) -> ToolSpec {
        let schema = json!({"type": "object", "properties": {"text": {"type": "string"}}});
        ToolSpec::new("word_count", "Counts the words in a text.", schema).read_only()
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        _: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let text = input["text"].as_str().ok_or("`text` is missing")?;
            Ok(text.split_whitespace().count().to_string())
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::new(Target::anthropic(std::env::var("ANTHROPIC_API_KEY")?))?;
    let chain = Chain::new(vec![Slot::new(
        "anthropic",
        client,
        std::env::var("MODEL")?,
    )])?;
    let caller = AnthropicCaller::new(chain, 1024).map_err(|e| e.detail.into_string())?;

    let (mut agent, _handle) = AgentBuilder::new(caller, "You count words.")
        .tool(WordCount)
        .build()
        .await?;
    let content = RawJson::string("How many words are in \"to be or not to be\"?");
    let end = agent
        .run_turn(Op::UserMessage { content }, &mut |_| {})
        .await?;
    println!("{}", end.reply.as_deref().unwrap_or("(no reply)"));
    Ok(())
}
```

The defaults are the careful ones: the session log stays in memory, a call that is not read-only is asked about, and
every ask is refused. Open up what you mean to with `rule`, `mode` or `permissions`, keep the log with `store`, and go
on with a session after a restart with `resume`. `build` returns the `agent::driver::Driver` itself.

`cargo run -p sarathi --example offline_agent` runs a whole agent with a scripted model: no network, no key.

## Features

| Feature | Default | What it adds |
|---|---|---|
| `anthropic` | on | The Anthropic Messages API as the driver's model (`sarathi-core`). |
| `openai` | on | OpenAI-style chat completions as the driver's model (`sarathi-core`). |
| `jsonl` | on | The JSONL file store for session logs (`sarathi-log`). |
| `fs` | on | The file spill store next to the session logs (`sarathi-context`). |

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

Source, design notes and contributing: <https://github.com/KrishivAI/sarathi>.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
