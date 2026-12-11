# sarathi-provider

Provider wire clients and translation (layer S1).

The crate has two parts. `wire` builds request bytes and parses response bytes and SSE streams, with no IO. `http`
sends them over reqwest with rustls (aws-lc-rs), offering post-quantum key exchange (X25519MLKEM768) first. The client does not retry, route or cache. Every error says whether trying again
could help (`retryable`) and how long to wait first (`retry_after`). Retries, failover, the circuit breaker and the
budget check live in `resilience` and are built on those two fields.

For Anthropic, the native Messages call keeps thinking blocks, unknown block types and every escape byte for byte.
Other providers use OpenAI-style chat completions, whose request body is spliced from slices rendered once.

Parts are derived from Ultrafast Gateway; see `PROVENANCE.md` in the repository and `NOTICE` in this package.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
