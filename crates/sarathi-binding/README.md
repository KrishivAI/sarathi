# sarathi-binding

> **Experimental.** First version: 0.1.2. This crate serves Sarathi's own Python and Node bindings. Its API follows
> their needs and may change in any release. To build an agent in Rust, use
> [`sarathi`](https://crates.io/crates/sarathi).

What the language bindings of Sarathi share, with nothing of any one language in it:

- **Sessions as actors** (`Session`, `Turn`). A task owns the run loop. The binding starts turns and reads each turn's
  events, blocking or async. A reader that goes away interrupts its turn, and the turn still ends in the log.
- **Models by name** (`Model`): Anthropic, OpenAI-style APIs, or a script for tests.
- **Events as JSON** (`event_json`), the same objects in every language.
- **Questions** (`Approver`): who answers when a permission rule says to ask.
- **Tool parameters** (`schema`), as JSON Schema and as a check of the arguments.

## Example

One turn with a scripted model: no network and no key.

```toml
[dependencies]
sarathi = "0.1.2"
sarathi-binding = "0.1.2"
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use sarathi::tools::Mode;
use sarathi_binding::{Model, Next, Session, SessionConfig, event_json};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = SessionConfig {
        model: Model::scripted(vec![json!("Hello.")])?,
        system: "You greet people.".to_owned(),
        store: None,
        mode: Mode::Default,
        max_steps: None,
    };
    let session = Session::start(config, Vec::new(), None).await?;
    let turn = session.run("Hi!")?;
    while let Next::Event(event) = turn.next().await {
        println!("{}", event_json(&event)?);
    }
    Ok(())
}
```

## Known limits

- One turn runs at a time in a session.
- It needs a running Tokio runtime.
- Models are Anthropic, OpenAI-style APIs, or a script. You can't pass your own provider.
- A session is stored in a JSONL file or in memory. You can't pass your own store.
- It has no options for MCP servers, skills or hooks.
- With no approver, every call that needs approval is denied. A question nobody answers is a denial.
- A scripted model starts its script again in every session.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. The bindings are
[`sarathi-py`](https://crates.io/crates/sarathi-py) and [`sarathi-node`](https://crates.io/crates/sarathi-node).

> **Status: pre-release, experimental.** The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
