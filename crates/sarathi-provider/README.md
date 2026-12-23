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

`wire` is hidden from the docs and outside the version promise: it may change in any release. The types re-exported at
the crate root and `types` are the public surface; build them with their constructors and `with_*` methods.
`sarathi-core` and `sarathi-eval` use `wire`, so the workspace pins this crate exactly: they and the `sarathi` facade
take its matching version.

Parts are derived from Ultrafast Gateway; see `PROVENANCE.md` in the repository and `NOTICE` in this package.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
