# sarathi-context

Context management over a session log (layer S2).

This crate decides what happens when the next request will not fit:

- **Overflow recovery with no model call** (`deterministic_seed`, `shrink_to_fit`). A new segment keeps the
  segment's head when asked to (otherwise the session's first user message), a fixed note and the last turns.
  Nothing is guaranteed to stay: when the head is kept the first user message may go, and between turns
  `shrink_to_fit` drops the last turn too if that is the only way to fit.
- **Tool-output spill** (`SpillStore`, `spill_output`, `read_output`). Output above a size limit is stored outside
  the log. The log keeps a bounded preview and a handle. The standard toolbox has no tool that reads it: for the model
  to read the omitted ranges, the host offers a tool that calls `read_output`.
- **Compaction planning** (`before_request`, `compaction_request`, `compaction_seed`). These decide whether the next
  request fits, needs an exact token count or is due for compaction, and turn a compaction call into a new segment.

The crate makes no model calls. The run loop makes the calls it asks for.

## Example

Spill a long tool output: the model sees a short preview, and reads the rest in ranges.

In your `Cargo.toml`:

```toml
[dependencies]
sarathi-context = "0.1"
sarathi-protocol = "0.1"
tokio = { version = "1", features = ["macros", "rt"] }
```

```rust
use sarathi_context::{MemorySpill, SpillLimits, read_output, spill_output};
use sarathi_protocol::SessionId;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), sarathi_context::ContextError> {
    let store = MemorySpill::new();
    let limits = SpillLimits::default();
    let session = SessionId(1);
    let output = "a line of build output\n".repeat(10_000);

    let spilled = spill_output(&store, session, "toolu_01", &output, &limits).await?;
    let Some(spilled) = spilled else {
        panic!("the output is over the limit")
    };
    assert!(spilled.preview.len() < output.len());

    let part = read_output(&store, session, &spilled.record.handle, 0, 22, &limits).await?;
    assert!(part.contains("a line of build output"));
    Ok(())
}
```

## Features

| Feature | Default | What it adds |
|---|---|---|
| `fs` | on | The file spill store, next to the JSONL session logs. When it is off, only the in-memory spill store is available. |

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
