# sarathi-eval

Offline evaluation of an agent harness (layer S4).

A brief is one task with a check that code can decide. The runner gives each brief to a harness, checks the result, and
records what the run cost: tokens, model calls, time and money. The report compares harnesses over the same briefs,
and a decision rule fixed before the run says which one stays.

- **Briefs and runs** (`brief`, `runner`, `metrics`, `report`): versioned JSONL files, tuning and test splits, spend
  caps, and pass rates with their counts.
- **Cassettes** (`caller`, `cassette`): record a model caller once and replay it offline. Replay refuses a request that
  differs from the recorded one. A cassette with a request or a response that holds text shaped like a credential is
  not written. Its header (the model id and the date on the first line) is not scanned, and the scan is a
  guard, not a proof: read a cassette before you commit it.
- **Scripted runs** (`caller`): a caller that answers from a list, for tests of a harness.
- **Acceptance checks** (`structural`, `seo`, `writing`, `audit`, `docs_sync`, `expect`): checks for site-editing work,
  in plain code with no model as judge.

Nothing here makes a model call unless you hand it a harness or a caller that does.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. The
[`sarathi`](https://crates.io/crates/sarathi) facade crate does not re-export this one: add it next to `sarathi` where
you run evals. The brief sets themselves are in the repository, under `evals/`, and are not in this package.

> **Status: pre-release.** The API is unstable until 1.0. This crate changes faster than the others: a new kind of
> check adds fields and trait methods, so expect breaking changes in any 0.x minor version. The minimum supported Rust
> version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
