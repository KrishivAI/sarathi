# sarathi-core

The run loop as an IO-free state machine, and its driver (layer S3).

`Core` decides everything a turn does: what to append to the session log, which model call to make, which tool call
to evaluate and run, and when a guard or an interrupt ends the turn. A driver carries out its `Action`s and feeds back
each result as an `Input`. Two step protocols are supported: the provider's native tool calls, and one JSON object
per step for models without them.

`driver::Driver` carries out the actions against the session log, a model and the tools.

## Example

The run loop does no I/O: give it an input and it returns the actions to carry out. [`driver::Driver`] does that for
you against a log, a model and tools.

In your `Cargo.toml`:

```toml
[dependencies]
sarathi-core = "0.1"
sarathi-protocol = "0.1"
```

```rust
use sarathi_core::{Action, Core, CoreConfig, Input, ModelProfile};
use sarathi_protocol::{Event, Op, RawJson, Seq};

fn main() {
    // The session's prefix (system prompt and tools) is entry 1 of its log.
    let mut core = Core::new(CoreConfig::new(ModelProfile::native(), Vec::new(), Seq(1)));
    let actions = core.step(Input::Op(Op::UserMessage {
        content: RawJson::string("hello"),
    }));

    assert!(matches!(
        actions.first(),
        Some(Action::Emit(Event::TurnStarted { .. }))
    ));
    assert!(actions.iter().any(|a| matches!(a, Action::Append { .. })));
}
```

[`driver::Driver`]: https://docs.rs/sarathi-core/latest/sarathi_core/driver/struct.Driver.html

## Features

| Feature | Default | What it adds |
|---|---|---|
| `anthropic` | on | `AnthropicCaller`, the Anthropic Messages API as the driver's model. |
| `openai` | on | `OpenAiCaller`, OpenAI-style chat completions (OpenAI and compatible APIs) as the driver's model. |
| `fault-injection` | off | A hook called after every append, for crash tests. Never turn it on in a host's build. |

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
