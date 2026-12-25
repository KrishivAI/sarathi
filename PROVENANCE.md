# Provenance

Where copied code came from. One entry per copy; a copied file carries a header line naming this file.

## Ultrafast Gateway

The provider layer (`sarathi-provider`) is derived from the MIT-licensed Ultrafast Gateway
(<https://github.com/techgopal/ultrafast-ai-gateway>, crates `ufaigw-translate` and `ufaigw-client`).

**Status: copied** into `crates/sarathi-provider`.

| Field | Value |
|---|---|
| Source | `github.com/techgopal/ultrafast-ai-gateway` |
| Source licence | MIT |
| Source commit | `c9c3eafa5c03ae4ac503b4b544a48774bbffe500` (tag `v3.1.0`) |
| Taken | provider clients, request and response translation, SSE streaming, tool-call mapping, timeouts and error classification (the copied client does not retry; retries, failover and the circuit breaker are `src/resilience/`, below) |
| Left | console, storage, admin API, routing tables, gateway-side budgets |
| Renames | crate `ufaigw-translate` → module `sarathi_provider::wire`, `ufaigw-client` → module `sarathi_provider::http` (one crate); no type carried a gateway prefix, so no type was renamed; the header `x-uf-tags` → `x-krishiv-tags` (a gateway that reads only the old name ignores the tags) |
| Licence here | Apache-2.0; the MIT notice is kept in `NOTICE` for any file not rewritten |

### Files

| Copied to (`crates/sarathi-provider/`) | From (`crates/` at c9c3eaf) | Changes |
|---|---|---|
| `src/wire/{classify,error,sse,tags,types}.rs` | `translate/src/` | module paths; docs added; doc text naming removed providers or the gateway's other clients rewritten; `ErrorKind` is `sarathi_protocol::ErrorKind` (re-exported), and `ErrorKind::of_status` became `classify::kind_of_status`; `Usage` counts are `Option` (not reported is not zero) and gain `reasoning_tokens`; `ChatRequest::new`, `ChatResponse::new`; `ChatRequest`, `ChatResponse` and `Capabilities` are `#[non_exhaustive]` |
| `src/wire/provider/mod.rs` | `translate/src/provider/mod.rs` | the Azure and Responses arms are written here; Gemini, Azure and Responses run only with the `server` feature; docs |
| `src/wire/provider/gemini.rs` | `translate/src/provider/` | behind the `server` feature; missing counts are `None`; `reasoning_tokens`; the prefix of the call ids is an FNV-1a hash written here; the model is escaped as one path segment; consecutive assistant messages are one model turn; what the format cannot express is refused; tests |
| `src/wire/provider/{anthropic,openai}.rs` | `translate/src/provider/` | the two ingress round-trip tests run only with the `server` feature; a key-order assertion compares values (no `preserve_order`) and two tests pin the sorted-key effect; `openai::body` takes a `Dialect` (what differs between OpenAI and Azure), written here; one index replaced by `get` |
| `src/wire/ingress/{mod,openai,anthropic,responses}.rs`, `src/wire/ingress/{openai,anthropic,responses}/tests.rs` | `translate/src/ingress/` | behind the `server` feature; one entry point (`parse_request`, `write_response`, `write_error`, `ResponseStream`) over the three formats; a size limit on the body; prompt references removed; fields that are not carried over are named in `ChatRequest::dropped`; `seed` and the two penalties of a chat request are among them, no longer refused; counts that were not reported are left out; a stream ends exactly once, with its end or an error; errors do not repeat the body; a whole answer names the requested model too; `item_reference` items are refused; assistant items in a row are one message; a streamed answer has a size limit; unknown fields of a tool choice's function are refused; text blocks of a `tool_result` are joined with a newline; the tests moved to files of their own and follow these changes |
| `tests/fixtures/agents/*` | `gateway/tests/fixtures/agents/` | the README says where the recording scripts are |
| `src/http/{client,error,request,stream,target}.rs` | `client/src/` | `embed` moved to `src/http/embeddings.rs`; the Azure target is written here; `Client::new` returns `Result` (a non-retryable `Network` error) instead of panicking; `Client::new` takes `https`, or `http` to this machine, and `new_allowing_http` any `http` host; `http` is reached directly; capability flags per target; `Target::provider` is public; a base URL with a user name or password is refused |
| `tests/{chat,embed,errors,stream,fixtures}.rs`, `tests/common/mod.rs` | `client/tests/` | Gemini and Azure cases removed (`tests/{gemini,azure}.rs` are written here), the redirect test counts 3 requests; the embed size-cap half of a test moved to `tests/embed.rs`, which also has cases for the stricter answer checks; the key-scrub test's Gemini and embed cases become Anthropic `chat` and `chat_stream`; `Client::new(..).unwrap()`; lint attributes; helpers `pub(crate)` |
| `tests/fixtures/{anthropic,openai,gemini,azure}/*` | `translate/tests/fixtures/` | none |
| `tests/fixtures/parity/*.json` | `clients/fixtures/` | Gemini and Azure cases removed (re-serialised); the tags header is `x-krishiv-tags`; a stream that ends before its end event is `network`, retryable (was `malformed`), in `streams.json` |
| `src/wire/embeddings.rs` | `translate/src/embeddings.rs` | the OpenAI format, always built; Gemini and the caller's side are in files of their own (next row); `prompt_tokens` is `None` when not reported (was 0); an answer without exactly one finite vector per input, or with an error object under a success status, is an error |
| `src/wire/embeddings/{gemini,server}.rs`, `tests/embeddings.rs` | `translate/src/embeddings.rs`, `client/tests/embed.rs` | behind the `server` feature; the body has a size limit; ignored fields are listed in `dropped`; the same checks of the answer; tests added |
| `src/http/embeddings.rs` | `client/src/{client,request}.rs` | `embed` and its request in a file of their own; no input, or more than 100 texts for Gemini, is refused when the request is built |
| `src/wire/images.rs`, `tests/images.rs` | `translate/src/images.rs` | behind the `server` feature; the limits are checked again before a call; the call and its tests are new here |
| `src/wire/audio.rs`, `tests/audio.rs` | `translate/src/audio.rs` | behind the `server` feature; the multipart body is written here; counts that are missing stay missing; rewritten subtitle cues keep their line structure; the calls and their tests are new here |

Not copied: `client-py`, `client-wasm`, `gateway`, `client/tests/parity.rs`.
The two crates' `lib.rs` files were replaced by `src/lib.rs`, `src/wire/mod.rs` and `src/http/mod.rs` (the client
crate's doc moved into `lib.rs`). Written here, not copied: the Anthropic-native call (`src/wire/native/`,
`src/http/native.rs`), the spliced OpenAI chat call (`src/{wire,http}/openai_chat.rs`), `src/resilience/{mod,retry}.rs`,
the pass-through (`src/wire/passthrough.rs`, `src/http/forward.rs`), the token estimate (`src/wire/estimate.rs`), the
Azure provider (`src/wire/provider/azure.rs`, from Microsoft's published API description), the Responses provider
(`src/wire/provider/responses.rs` and `responses/tests.rs`, from OpenAI's published API description; its stream fixture
`tests/fixtures/responses/` was made by hand, not recorded) and
`tests/{native,native_prop,openai_chat,resilience,passthrough,server_streams,azure,gemini,public_kinds}.rs` with
`tests/fixtures/anthropic-native/`.

Whole-copy changes: edition 2021 → 2024, so rustfmt and clippy rewrote some code mechanically (nested `if let`
collapsed into let-chains in `provider/{mod,anthropic,openai}.rs`, import order); behaviour is the same. Workspace
change: `serde_json` without `preserve_order` (feature unification would turn it on for every embedding host); the
translated path's keys therefore come back sorted, which two tests pin.

After the copy the two code bases diverge on purpose: no shared crate, no obligation to port fixes either way. Each
copied file keeps a header line `// Derived from Ultrafast Gateway @ <short hash> (MIT); see PROVENANCE.md` above its
`SPDX-License-Identifier: Apache-2.0` line.

## Vyasa

Three files of `sarathi-provider::resilience` and four of `sarathi-core` (the run loop and its tests) are rewritten
from Vyasa (<https://github.com/vyasa-cms/vyasa>).

| Field | Value |
|---|---|
| Source | `github.com/vyasa-cms/vyasa`, `crates/ai/src/{circuit,failover,budget,agent}.rs` |
| Source licence | MIT OR Apache-2.0 (used under Apache-2.0) |
| Source commit | `2403be1a61f4e3147019671c49b95c02afe91a99` |

| Written to (`crates/sarathi-provider/src/resilience/`) | From | Changes |
|---|---|---|
| `circuit.rs` | `circuit.rs` | `tokio::time::Instant` (tests use a paused clock); a failed probe opens the breaker for a new cooldown (the original kept the first opening time, so once cooled it never refused again); `record` and `trips` decide which errors count (outages: `upstream`, `network`, `timeout`); a threshold of 0 is 1 |
| `failover.rs` | `failover.rs` | against Sarathi's `Error` and `Client`, not `LlmProvider`; a slot is a client and a model; retries per slot (`retry.rs`, new); no failover on `invalid_request`, `history_mismatch`, `budget_exceeded`; the result names the slot that answered and every failed attempt (the original logged them with `tracing`); the most actionable error is ranked by `ErrorKind` |
| `budget.rs` | `budget.rs` | whole micro-dollars (`u64`) instead of `f64` dollars; the window is the caller's (the original fixed the UTC month); the error is `ErrorKind::BudgetExceeded` |

Each file keeps a header line naming its source above its SPDX line.

### The run loop (`sarathi-core`), from `crates/ai/src/agent.rs` @ `2403be1`

Rewritten as a state machine with no IO (Vyasa's loop is one async function).

| Written to (`crates/sarathi-core/src/`) | From | Changes |
|---|---|---|
| `step.rs` | `agent.rs`: `StepReply`, the correction, unknown-tool, refusal and ran-out wordings | the step is read with its `input` bytes kept as written; a fenced step is read; the unknown-tool text has a form without `"done"` for native tool calls |
| `profile.rs` | `agent.rs`: `step_schema`, `protocol` | the schema is a constant; the protocol text says results come back as `observation:` messages and drops the page-specific sentence (the host's system prompt carries it) |
| `core.rs` | `agent.rs`: `run_agent`, `MAX_STEPS_CEILING`, `MAX_CONSECUTIVE_FAILURES` | a multi-turn conversation instead of a transcript rebuilt every step (the prefix stays byte-stable); no observation truncation or collapsing (context size is handled elsewhere); native tool calls, permissions, steering, interrupts, a spend cap and a repeated-call guard are new |
| `core/tests.rs` | `agent.rs` tests: acts then finishes, an unknown tool becomes a correction, the step cap ends the run, a tool refusal is an observation | the same scenarios as input and action sequences against the state machine instead of a mock provider; every other test in the file is new |

## Docs pages in the docs sync set

**Status: copied, as data** into `evals/vyasa/docs-sync/sources/` by `scripts/docs_sources.py`. No page is code of a
Sarathi crate, and none is in a published package.

| Written to | Source | Source licence | Source commit |
|---|---|---|---|
| `krishiv.jsonl` | `github.com/KrishivAI/krishiv-engine`, 59 pages of `docs/` | Apache-2.0 | `4339f2288db450e34987610b39cd2317c3eb7041` (tag `v0.3.1`) |
| `vyasa.jsonl` | `github.com/vyasa-cms/vyasa`, 20 pages of `docs/` | MIT OR Apache-2.0 (used under Apache-2.0) | `bb3681edbae1bef808beee2914110c0815ae8da6` (tag `v0.4.9`) |

Changes: Markdown to block documents, long pages cut, links outside the set dropped (the `README.md` there has the list).
The field `from` of each page names its file.

`scripts/gen_docs_v1.py` puts some of these pages into `evals/vyasa/docs-sync/briefs.jsonl`, as they are and with invented
changes (a page moved or gone, another name, value or sentence). No release of the two projects made these changes.

## Rules

- Code copied from any other project adds a row here and an entry in `NOTICE`.
- Design ideas borrowed from other projects are credited in documentation, not copied as code.
