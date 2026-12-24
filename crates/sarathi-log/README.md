# sarathi-log

The append-only session log (layer S1).

The log is the source of truth that a run is resumed, forked, audited and replayed from. A session is a header and a
dense sequence of entries. Nothing is ever edited: compaction, a provider protocol switch and a fork each start a new
segment. The next model request is a projection of the log, and every request the log records can be rebuilt and
checked against the hash of the body that was sent.

The on-disk format carries a version. A reader of format N reads N and, once there is one, N−1; it refuses any other
format. Format 1 is the first, so today a reader reads format 1 only.

## Example

Create a session, append an entry and load it back.

In your `Cargo.toml`:

```toml
[dependencies]
sarathi-log = "0.1"
sarathi-protocol = "0.1"
tokio = { version = "1", features = ["macros", "rt"] }
```

```rust
use sarathi_log::{Body, Durability, Entry, LogStore, MemoryStore, SegmentId};
use sarathi_protocol::{RawJson, Seq};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), sarathi_log::LogError> {
    let store = MemoryStore::new();
    let header = store.create(1_764_057_600_000, None).await?;
    let message = Entry {
        seq: Seq(1),
        seg: SegmentId(0),
        ts: 1_764_057_600_000,
        body: Body::UserMessage {
            content: RawJson::string("make the header blue"),
            steer: false,
        },
    };
    store
        .append(header.session, Seq(1), vec![message], Durability::Durable)
        .await?;

    let loaded = store.load(header.session).await?;
    assert_eq!(loaded.log.entries().len(), 1);
    assert_eq!(loaded.log.next_seq(), Seq(2));
    Ok(())
}
```

## Features

| Feature | Default | What it adds |
|---|---|---|
| `jsonl` | on | `JsonlStore`, one JSONL file per session. When it is off, only the in-memory `MemoryStore` is available. |

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
