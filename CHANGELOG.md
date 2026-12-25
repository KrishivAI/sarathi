# Changelog

Notable changes to the Sarathi crates. The eight library crates (`sarathi-protocol`, `sarathi-log`,
`sarathi-provider`, `sarathi-tools`, `sarathi-context`, `sarathi-core`, the facade `sarathi` and `sarathi-eval`) share
one version.
The other workspace crates are not part of a release.

Before 1.0 a minor version (0.x) may change the public API; a patch version does not. The on-disk session log has its
own format version: a release reads its own format and the one before it.

## 0.1.1 (unreleased)

### `sarathi-core`

- A hook's `stop` is now called: when the model finishes, a stop hook can send it back to work with a message. It is
  asked after the host's `Completion`, and the two share the limit of refusals in a turn. A host with its own `Tools`
  takes part through `Tools::has_stop_hooks` and `Tools::check_stop`.
- `Price`, and `with_price` on `AnthropicCaller` and `OpenAiCaller`: the callers report what an answer costs, so
  `Limits::max_cost_micros` ends a turn. Without a price an answer still counts as free.

### `sarathi-tools`

- `Hooks::is_empty`.

## 0.1.0 (unreleased)

The first version. The API is unstable.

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

### `sarathi-provider`

- The native Anthropic Messages call and OpenAI-style chat completions, both with streaming.
- `Client::embed`: embeddings from an OpenAI-style API, one finite vector per input text, all of one
  length, or an error. `Capabilities::embeddings` says whether a target has the call.
- Feature `server` (off by default): the Azure OpenAI, OpenAI Responses and Gemini providers, embeddings from Azure
  OpenAI and Gemini, image and audio calls, and what a gateway needs to read a client's request and write the answer.
- Retries, failover, a circuit breaker and a budget check, in `resilience`.
- TLS through rustls, offering post-quantum key exchange (X25519MLKEM768) first.
- `wire` is hidden and outside the version promise.

### `sarathi-tools`

- The tool trait and toolbox, `Tool(pattern)` rules (allow, ask, deny), permission modes, a permission callback to the
  host, and hooks before and after a call.
- A permission ask names the subject of the call, such as a path or a command, so a host can show what "always allow"
  would cover.
- `GateHost` is the trait a host implements to answer permission asks.
- A call receives a `CallContext`: its call id and a stop signal that fires on an interrupt.

### `sarathi-context`

- Compaction by a model call, using the provider's own compaction or a summary the client asks for.
- Overflow recovery that needs no model call.
- A spill store for large tool outputs, in memory or on disk (feature `fs`, on by default).

### `sarathi-core`

- The run loop as an IO-free state machine, and a driver that carries out its actions.
- Callers for Anthropic (with prompt caching) and OpenAI-style APIs (features `anthropic` and `openai`, on by default).
- A completion gate: a run with stated criteria finishes only with evidence gathered after the last edit.
- Resume after a crash. A read-only call that had started runs again. A call with side effects that had started never
  does: it is reported to the model as cut short.
- `CallFailure` is a `std::error::Error`, so `?` passes it on from a function that returns a boxed error.
- A model caller receives a `SendContext` that takes the pieces of a streamed answer (`Event::Delta`), and a permission
  host an `AskContext`. The built-in callers do not stream in 0.1.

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
- Cassettes: a model caller recorded once is replayed offline, and a request that differs from the recording is refused.
- Not part of the facade; hosts that run evals add it themselves. Its API changes faster than the other crates'.
