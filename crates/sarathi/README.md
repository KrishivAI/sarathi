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

`AgentBuilder` puts a model, a system prompt and tools together:

```rust,ignore
let (mut agent, handle) = AgentBuilder::new(caller, "You count words.")
    .tool(WordCount)
    .build()
    .await?;
let end = agent.run_turn(Op::UserMessage { content }, &mut |event| println!("{event:?}")).await?;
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
