# sarathi-protocol

The types every Sarathi crate shares (layer S0).

Raw JSON kept exactly as received (the value's bytes; whitespace around the value is not kept), message slices, the view of a model answer and its content blocks (thinking and
unknown block types included), ids, the commands a host sends (`Op`), the reports it gets (`Event`), the error kinds,
and the session log's header and entry kinds. The crate does no IO.

Provider bytes survive a round trip untouched. A content block is never parsed into a tree and written again: it is
kept as `RawJson` and described by a `BlockView` of ranges into it. A block type this crate does not know
(`BlockKind::Opaque`) goes back to the provider exactly as it came.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## Example

A host talks to the agent in [`Op`]s. They serialize to JSON, so they can cross a pipe or a socket.

In your `Cargo.toml`:

```toml
[dependencies]
sarathi-protocol = "0.1"
serde_json = "1"
```

```rust
use sarathi_protocol::{Op, RawJson};

fn main() -> Result<(), serde_json::Error> {
    let op = Op::UserMessage {
        content: RawJson::string("How many words are in README.md?"),
    };
    let line = serde_json::to_string(&op)?;
    assert!(line.starts_with(r#"{"user_message""#));
    assert_eq!(serde_json::from_str::<Op>(&line)?, op);
    Ok(())
}
```

[`Op`]: https://docs.rs/sarathi-protocol/latest/sarathi_protocol/enum.Op.html

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
