# Changelog

Notable changes to the Sarathi crates. The eight library crates (`sarathi-protocol`, `sarathi-log`,
`sarathi-provider`, `sarathi-tools`, `sarathi-context`, `sarathi-core`, the facade `sarathi` and `sarathi-eval`) share
one version.
The other workspace crates are not part of a release.

Before 1.0 a minor version (0.x) may change the public API; a patch version does not. The on-disk session log has its
own format version: a release reads its own format and the one before it.

## 0.1.0 (2026-12-28)

The first version. The API is unstable.

### `sarathi-protocol`

- The types every crate shares: ids, the commands a host sends (`Op`), the reports it gets (`Event`), error kinds, and
  the session log's header and entry kinds.
- Provider JSON is kept as the exact bytes received. A content block of an unknown type goes back unchanged.

### `sarathi-log`

- An append-only session log, format version 1, with an in-memory store and a JSONL file store (feature `jsonl`, on by
  default).
- Compaction and forks start a new segment and never edit an earlier entry.
- A torn last line left by a crash is repaired, and the repair is recorded.
- On Unix, a new session directory and its files can be read by their owner only.

### `sarathi-provider`

- The native Anthropic Messages call and OpenAI-style chat completions, both with streaming.
- Retries, failover, a circuit breaker and a budget check, in `resilience`.
- `Client::new` takes an `https` URL, or `http` to this machine. `Client::new_allowing_http` takes `http` to any host.
- A token count that the provider did not report is `None`, not zero.
- The public enums are `#[non_exhaustive]`: a `match` on one needs a wildcard arm. The structs `types::ChatRequest`,
  `types::ChatResponse` and `wire::provider::Target` are too, and are built with `new`.
- Tags on a call go to a gateway in the `x-krishiv-tags` header; a provider never gets them.
- TLS through rustls, offering post-quantum key exchange (X25519MLKEM768) first.

### `sarathi-tools`

- The tool trait and toolbox, `Tool(pattern)` rules (allow, ask, deny), permission modes, a permission callback to the
  host, and hooks before and after a call.
- A permission ask names the subject of the call, such as a path or a command, so a host can show what "always allow"
  would cover.

### `sarathi-context`

- Compaction by a model call, using the provider's own compaction or a summary the client asks for.
- Overflow recovery that needs no model call.
- A spill store for large tool outputs, in memory or on disk (feature `fs`, on by default). On Unix, new spill files
  can be read by their owner only.

### `sarathi-core`

- The run loop as an IO-free state machine, and a driver that carries out its actions.
- Callers for Anthropic (with prompt caching) and OpenAI-style APIs (features `anthropic` and `openai`, on by default).
- A completion gate: a run with stated criteria finishes only with evidence gathered after the last edit.
- Resume after a crash. A read-only call that had started runs again. A call with side effects that had started never
  does: it is reported to the model as cut short.
- A command sent while a call runs (steer, interrupt, decision) is read before that call's result.
- `CallFailure` is a `std::error::Error`, so `?` passes it on from a function that returns a boxed error.

### `sarathi`

- The facade: it re-exports the six crates above under short module names.
- `AgentBuilder` puts a model caller, a system prompt and tools together and starts or resumes a session. By default
  the log stays in memory, a call that is not read-only is asked about, and every ask is refused.
- An example, `offline_agent`, that runs a whole agent with a scripted model: no network, no key.
- Two more offline examples, `approval` and `resume`; a getting-started guide; a tested example in each library
  crate's README.

### `sarathi-eval`

- A brief runner for an agent harness: versioned brief files, acceptance checks in plain code, spend caps, and a report
  with pass rates, tokens and cost.
- Checks that judge by rule, with no model as judge, for site work: site audits, docs sync, analytics insights, page
  design, visitor questions, social drafts, answer texts, accessibility repairs, import cleanup, updates of old posts,
  translation, newsroom research and fact-checks, feed items, thread summaries and plain-language admin requests.
- A guard breach (for example a planted instruction followed) is recorded apart from a missed task, and fails the
  comparison of two harnesses.
- The report names what its numbers leave out: runs that failed before the check, arms with fewer runs than planned,
  and runs recorded before breaches were.
- The brief sets themselves are in the repository, under `evals/`, and not in the package.
- Cassettes: a model caller recorded once is replayed offline, and a request that differs from the recording is refused.
- Not part of the facade; hosts that run evals add it themselves. Its API changes faster than the other crates'.
