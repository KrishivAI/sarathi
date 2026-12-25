# sarathi-provider

Provider wire clients and translation (layer S1).

The crate has two parts. `wire` builds request bytes and parses response bytes and SSE streams, with no IO. `http` sends
them over reqwest with rustls (aws-lc-rs), offering post-quantum key exchange (X25519MLKEM768) first. The client does
not retry, route or cache. A base URL is `https`, or `http` to this machine; `Client::new_allowing_http` also takes
`http` to other hosts, for a gateway on a trusted network. An `http` URL is reached directly; the environment's proxy
settings apply to `https` only. Every error says whether trying again could help
(`retryable`) and, when the provider said, how long to wait first (`retry_after`, otherwise `None`: the caller picks the
wait). Retries, failover, the circuit breaker and the budget check live in `resilience` and are built on those two
fields.

For Anthropic, the native Messages call keeps thinking blocks, unknown block types and every escape byte for byte.
Other providers use OpenAI-style chat completions. `chat_spliced` sends a request body spliced from slices rendered
once, so their bytes go out unchanged; `chat` builds the body as a JSON value and serializes it, so it keeps no bytes.

`embed` asks an OpenAI-style API for embeddings and returns one vector per input text, in input order; an answer that
misses one, holds vectors of different lengths, or holds a number that is not finite, is an error. With the `server`
feature it also asks Azure OpenAI and Gemini. Anthropic has no embeddings API.

`wire` is hidden from the docs and outside the version promise: it may change in any release, and so may the `server`
feature's modules inside it (a gateway that uses them pins the exact version). The types re-exported at the crate root
and `types` are the public surface; build them with their constructors and `with_*` methods.
`sarathi-core` and `sarathi-eval` use `wire`, so the workspace pins this crate exactly: they and the `sarathi` facade
take its matching version.

## Example

Build a chat-completions request and read an answer, with no network and no key. To send requests, make a `Client`
from a `Target`.

In your `Cargo.toml`:

```toml
[dependencies]
sarathi-provider = "0.1"
sarathi-protocol = "0.1"
bytes = "1"
serde_json = "1"
```

```rust
use bytes::Bytes;
use sarathi_protocol::RawJson;
use sarathi_provider::{ChatAnswer, ChatBody, ChatParams, TokenField};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let params = ChatParams::new("my-model", 256, TokenField::MaxTokens);
    let mut request = ChatBody::new(params, Some(RawJson::string("You are brief.")), None);
    request.push(RawJson::from_string(
        r#"{"role":"user","content":"Say hello."}"#.into(),
    )?);
    assert!(
        String::from_utf8(request.body())?.starts_with(r#"{"model":"my-model","max_tokens":256"#)
    );

    let raw = br#"{"choices":[{"message":{"role":"assistant","content":"Hello."},"finish_reason":"stop"}]}"#;
    let answer = ChatAnswer::parse(Bytes::from_static(raw))?;
    assert_eq!(answer.view.stop_reason.as_deref(), Some("stop"));
    Ok(())
}
```

Parts are derived from Ultrafast Gateway; see `PROVENANCE.md` in the repository and `NOTICE` in this package.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
