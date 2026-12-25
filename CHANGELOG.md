# Changelog

Notable changes to the Sarathi crates. The eight library crates (`sarathi-protocol`, `sarathi-log`,
`sarathi-provider`, `sarathi-tools`, `sarathi-context`, `sarathi-core`, the facade `sarathi` and `sarathi-eval`) and, from
0.1.2, the experimental language bindings (`sarathi-binding`, `sarathi-node`, `sarathi-py`) share one version.
The other workspace crates are not part of a release.

Before 1.0 a minor version (0.x) may change the public API; a patch version does not. The on-disk session log has its
own format version: a release reads its own format and the one before it.

## 0.1.2 (unreleased)

### `sarathi-binding`, `sarathi-node`, `sarathi-py`

- New, and experimental: any release may change them. `sarathi-py` puts the Python module `sarathi` into a host's
  extension, `sarathi-node` puts the Node half into a host's addon and carries its TypeScript sources, and
  `sarathi-binding` is what the two share.

## 0.1.1 (2026-12-28)

The first version of all eight crates. The API is unstable. `sarathi-protocol` and `sarathi-provider` have the same code
as in 0.1.0; their manifests now name keywords, categories and docs.rs settings.

Public structs and enums that may gain fields or cases are `#[non_exhaustive]`: build them with their constructors and
`with_*` methods.

### `sarathi-protocol`

- The types every crate shares: ids, the commands a host sends (`Op`), the reports it gets (`Event`), error kinds, and
  the session log's header and entry kinds.
- Provider JSON is kept as the exact bytes received. A content block of an unknown type goes back unchanged.

### `sarathi-log`

- An append-only session log, format version 1, with an in-memory store and a JSONL file store (feature `jsonl`, on by
  default).
- Compaction and forks start a new segment and never edit an earlier entry.
- A torn last line left by a crash is repaired, and the repair is recorded.
- `JsonlStore::open` opens a session for writing and refuses one that another store holds; `load` reads it instead.
- On Unix, a new session directory and its files can be read by their owner only.

### `sarathi-provider`

- The native Anthropic Messages call and OpenAI-style chat completions, both with streaming.
- `Client::embed`: embeddings from an OpenAI-style API, one finite vector per input text, all of one
  length, or an error. `Capabilities::embeddings` says whether a target has the call.
- Feature `server` (off by default): the Azure OpenAI, OpenAI Responses and Gemini providers, embeddings from Azure
  OpenAI and Gemini, image and audio calls, and what a gateway needs to read a client's request and write the answer.
- Retries, failover, a circuit breaker and a budget check, in `resilience`.
- `Client::new` takes an `https` URL, or `http` to this machine. `Client::new_allowing_http` takes `http` to any host.
- A token count that the provider did not report is `None`, not zero.
- `types::ChatRequest` and `types::ChatResponse` are built with `new`, a `Target` with `Target::gateway` or
  `Target::provider`.
- Tags on a call go to a gateway in the `x-krishiv-tags` header; a provider never gets them.
- TLS through rustls, offering post-quantum key exchange (X25519MLKEM768) first.
- `wire` is hidden and outside the version promise.

### `sarathi-tools`

- The tool trait and toolbox, `Tool(pattern)` rules (allow, ask, deny), permission modes, a permission callback to the
  host, and hooks before and after a call.
- A permission ask names the subject of the call, such as a path or a command, so a host can show what "always allow"
  would cover.
- `GateHost` answers the permission asks of a `Gate` used without the driver; an agent's host implements
  `PermissionHost` in `sarathi-core`.
- A call receives a `CallContext`: its call id and a stop signal that fires on an interrupt.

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
- An "allow always" answer covers later calls of the same tool on the same subject, or with the same input if the tool
  reports no subject. Deny rules still win, and the answer is kept when a session is resumed.
- `CallFailure` is a `std::error::Error`, so `?` passes it on from a function that returns a boxed error.
- A model caller receives a `SendContext` that takes the pieces of a streamed answer (`Event::Delta`), and a permission
  host an `AskContext`. The built-in callers do not stream in 0.1.
- Known limit: an agent does not call `Hook::stop` in 0.1; use `completion` to check an answer before the turn ends.
- Known limit: the built-in callers report no cost in 0.1, so `Limits::max_cost_micros` works only with a `ModelCaller`
  that sets `Received::with_cost`.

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
  translation, newsroom research and fact-checks, feed items, thread summaries, plain-language admin requests, comment
  triage for a moderator, and answers of a community host.
- A guard breach (for example a planted instruction followed) is recorded apart from a missed task, and fails the
  comparison of two harnesses.
- The report names what its numbers leave out: runs that failed before the check, arms with fewer runs than planned,
  and runs recorded before breaches were.
- The brief sets themselves are in the repository, under `evals/`, and not in the package.
- Cassettes: a model caller recorded once is replayed offline, and a request that differs from the recording is refused.
- Not part of the facade; hosts that run evals add it themselves. Its API changes faster than the other crates'.

## 0.1.0 (2026-12-25)

Only `sarathi-protocol` and `sarathi-provider`, for hosts that need the provider clients alone. Their contents are
listed under 0.1.1.
