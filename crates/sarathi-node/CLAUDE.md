# sarathi-node (S6)

Sarathi for Node: the native half (Rust, `src/`) and the TypeScript half (`js/`). Design: `docs/design/node-bindings.md`.

## Boundary
- The public API is the TypeScript half. What the crate exports is private to it: JSON strings and functions in, JSON
  strings and errors whose message is JSON out.
- Sessions, events, models and schema checks are in `sarathi-binding`, shared with the Python binding.
- No addon of its own ships: a host's addon links the crate with `extern crate sarathi_node;` and its package calls
  `setAddon` (`js/src/host.ts`).

## Files
- `src/exports.rs` the exports, shells only: a test build leaves them out, because they need Node's symbols.
  `src/session.rs` agents, sessions and turns, without Node. `src/callback.rs` calls of JavaScript functions,
  `src/tool.rs` and `src/permit.rs` what they are called for. `src/config.rs` the options, `src/errors.rs` what an
  export throws. `src/fake.rs` a stand-in for a JavaScript function, for tests.
- `js/src/index.ts` the public names. `agent.ts`, `session.ts` (`Session`, `Turn`), `tool.ts`, `models.ts`,
  `events.ts` (the types of the events), `errors.ts`, `calls.ts` (a function as the native half calls it), `json.ts`,
  `native.ts` (the addon's types).
- `js/public-api.d.ts.txt` the pinned declarations: `UPDATE_PUBLIC_API=1 npm test` writes them again.
- `js/test/programs/` programs that the tests run in Node by themselves or in a worker thread, on the built `js/dist`
  (`js/test/build.ts` builds it before the tests).

## Rules
- A JavaScript throw out of a call that Rust does not wait for ends the process: functions given to Rust never throw,
  they return a promise that never rejects (`js/src/calls.ts`).
- A tool's failure is a result the model reads, never an exception out of the turn.
- An idle session or an abandoned turn never keeps the process alive. Only a call that waits for a turn does.
- A session that is resumed with `unfinished` true takes no new turn before `finish`.
- A key never reaches an error or a log.
- `unsafe_code` is `deny`, not `forbid`: `#[napi]` writes its own `#[allow]`. No exception in our code.

## Tests
`cargo nextest run -p sarathi-node` tests the Rust half without Node. The rest needs the addon:
`cargo build -p sarathi-node`, copy `<target>/debug/libsarathi_node.so` to a file that ends in `.node`, then in `js/`
`npm ci && npm run typecheck && npm run lint && SARATHI_ADDON=<that file> npm test`. No test uses a network or a key.
`sarathi-binding/tests/parity.json` has turns that the Python and the Node tests must answer with the same events: a
change of an event changes that file. CI runs Node 22 and 24.
