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

The builder and an example agent are not here yet. Until they are, a host builds an `agent::driver::Driver` itself.
No module is named like a standard or common crate (`core`, `log`), so `use sarathi::*;` keeps those paths.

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
