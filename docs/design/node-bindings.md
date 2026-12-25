# Node bindings

Design of `sarathi-node`, the crate that makes Sarathi usable from JavaScript and TypeScript. Status: steps 1 to 3
of the [order of work](#order-of-work) are written. The parts that
[`python-bindings.md`](python-bindings.md) marks "shared" are not repeated here; they are the crate `sarathi-binding`.

## Goals
- Build an agent in TypeScript, give it functions as tools, and read its events with `for await`.
- A tool can throw, reject, never settle or be interrupted without a crash or a turn left open in the log.
- Nothing blocks the event loop: there is no synchronous `run` or `ask`.
- Same behaviour, event objects and tool results as the Python binding, checked by one set of cases.

Not in the first version: stores and providers written in JavaScript, MCP and skills options, browsers, and a
standalone npm package.

## The API
```ts
const rowCount = sarathi.tool({
  name: "row_count",
  description: "Count the rows of a table.",
  readOnly: true,
  input: z.toJSONSchema(Args),            // any JSON Schema object
  parse: Args.parse,                      // optional: checks the input and gives it a type
  run: async ({ table }, { signal }) => db.count(table, { signal }),
});

const agent = new sarathi.Agent({
  model: sarathi.anthropic("<model>"),    // or openai(...), or scriptedModel([...]) for tests
  system: "You answer questions about the warehouse.",
  tools: [rowCount],
  permissions: async (tool, input) => "allow",   // or "always" or "deny"
  store: "sessions/",
});

const session = await agent.session();
for await (const event of session.run("How many orders do we have?", { signal })) {
  if (event.type === "delta") process.stdout.write(event.text);
}
```

- `await session.ask(text)` gives the final text, or rejects with `TurnError`, whose `outcome` says how the turn ended.
- `session.steer(text)`, `session.interrupt()`, `session.unfinished`, `session.finish()` and `agent.resume(id)` mean
  what they mean in Python, but a malformed id rejects with `SarathiError` (`ValueError` there). A second `run`
  while a turn runs throws `SessionBusyError`.
- Names are camelCase; event objects keep the field names of the log, so an event reads the same in every language.
- There is no schema inference: TypeScript types are gone at run time. `input` is a JSON Schema object and `parse` any
  function, so Zod works without being a dependency and without our reading its internals.

## The crate
- `crates/sarathi-node`, layer 6, `rlib` and `cdylib`, on `sarathi-binding` and `napi`. The `cdylib` is what our own
  tests load. A host that already ships an addon links the `rlib`, so one process has one addon and one runtime.
- Two halves. The Rust half exports a small private interface: strings in, JSON strings out. The TypeScript half
  (`crates/sarathi-node/js/`) is the public API: classes, types, error classes, the iterator.
- The TypeScript half takes the loaded addon from a function the host gives it, and calls that function on first use.
  Importing the module loads no native code.
- `napi` 3.16 needs Rust 1.88, below our 1.94. A host and `sarathi-node` must use the same `napi` major: we follow the
  host's.
- Exports are thin shells over plain Rust functions. A test binary cannot link Node-API, so the shells are built
  only outside `cfg(test)` and the logic is tested without Node.

## Events
- The addon has `next(): Promise<string | null>`; the TypeScript half wraps it in an async iterator. It is a pull, so
  a slow reader is not flooded, and deltas that wait are merged by the shared code.
- `break`, `return` or a throw in the loop calls the iterator's `return()`, which abandons the turn, as closing the
  Python iterator does. If the iterator is collected instead, its finaliser does the same.
- `signal` interrupts the turn when it aborts. The turn still ends with its `done` event; the iterator does not throw
  `AbortError`, because the events up to the end are what the log holds. A signal that is already aborted throws
  before the turn starts.
- The runtime of `napi` runs the session's task. `Session::start` spawns on the current runtime, so it is called only
  from an async export.

## Tools and permissions
- Each tool and the permission callback is one thread-safe function. A call goes from the turn's task to the event
  loop, and the answer comes back through a one-shot channel. No lock is held on either side.
- The JavaScript side of a call is one wrapper written in TypeScript. It parses the input, runs `parse` and `run`,
  awaits the result, and answers with a JSON string: a result or an error. The native side never sees a user's
  exception.
- Results follow the Python rules: a string is the text, anything else is its JSON, `undefined` is empty. A value that
  has no JSON (a cycle, a `bigint`) is an error result that says so.
- `throw new sarathi.ToolError("...")` is an error result with exactly that text. Any other throw or rejection is an
  error result with the error's name and message, cut to the same length as in Python. The stack goes to an optional
  `onToolError` callback of the agent, not to the model.
- Text with a lone surrogate has U+FFFD in its place, also inside JSON.
- `signal` in the tool's second argument aborts when the turn is interrupted, or abandoned because its reader went away.
  As for every tool, a read-only call is dropped at once and a writing call gets the core's grace period; an answer that
  comes later is ignored.
- A tool that computes without awaiting blocks the event loop, and then no interrupt is delivered. This is Node's rule,
  and the documentation says so; there is no `cancelled()` poll, because the signal could not change while the tool
  holds the loop.
- A permission callback that throws, or answers with anything else, denies the call. An interrupt ends the question,
  also when the callback never settles.
- Integers above 2^53 lose digits in `JSON.parse`. The input a tool gets has that limit; the log keeps the exact text.

## Errors and panics
- A Rust error crosses as an `Error` whose message is JSON with a code; the TypeScript half turns it into
  `SarathiError`, `SessionBusyError` or `TurnError`.
- A panic that reaches Node-API can end the process, so every export runs behind one guard that turns it into an
  error. The addon must be built with unwinding.
- An API key is in no error, event or inspected object.

## Exit
- The thread-safe functions are unreferenced: an agent that only exists does not keep Node running. A pending `next()`
  does, so a turn that is being read is not cut off.
- A turn nobody reads does not hold the process. If the process ends first, the stored session is unfinished and can be
  resumed.
- Worker threads: a session belongs to its worker, and its turns are abandoned when the worker ends. Its open tool
  calls lose their function a moment before that, so a call that lost its function waits up to five seconds for the
  turn's stop before it is an error result. The five seconds are a bound, not a guarantee: if the worker takes longer
  to drop the session, the turn can still ask the model once more. A call can also lose its function in a session that
  goes on (nothing can settle its promise any more), so the loss alone does not end the turn.

## Size
The addon is measured with and without Sarathi in the host's release profile, compressed as npm ships it, for each
platform. The budget is the Python one: 5% of the host's artifact. If it does not fit, Sarathi goes behind a build
feature and into a package of its own; there is no exemption. The Rust code is the same as in the wheel, so the wheel's
measured number is the first estimate.

## Tests and gates
- Rust: the logic behind the shells, with the scripted provider and no Node.
- `vitest` on Node 22 and 24 with the built addon: events, `break`, both signals, a tool that throws, rejects, never
  settles or answers late, the permission callback, resume, and a child process that must exit by itself in each case
  of [Exit](#exit).
- Parity: one JSON file of scripted turns with the expected events and tool results, run by the Python and
  the Node tests. Fields that differ by run (ids, times) are left out of the comparison, but not in a
  tool's input.
- `tsc --noEmit`, a lint, and a check that the public declarations did not change unnoticed. No test calls a live model.

## Order of work
1. Done: a spike that answers the three questions under [Checked with a spike](#checked-with-a-spike).
2. The addon and the TypeScript half: session, events, signals, tools, permissions, errors.
3. Resume, the parity file, worker threads, exit tests, the CI job.
4. The host: linking, the export from its package, the size measurement.

## Checked with a spike
One `rlib` with a function and a class, linked into a separate `cdylib`; `napi` 3.16.3, `napi-derive` 3.7.2, Linux x64,
Node 26. Node 22 and 24, macOS and Windows are not tried yet.

1. **`unsafe`.** `#[napi]` does not compile under `forbid(unsafe_code)`: its code has `allow(unsafe_code)`, which
   `forbid` refuses. Under `deny` it compiles with no exception in our code. So this crate has its own lint table, the
   workspace's with `unsafe_code = "deny"`, and the pull request that adds it changes the rule in `CLAUDE.md`.
2. **Registration.** The exports survive the link, in a debug build and with fat LTO, one codegen unit and stripped
   symbols. The host only has `extern crate sarathi_node;`.
3. **Event loop.** While only a `next()` promise is pending, the process stays alive and a weak (unreferenced)
   thread-safe function still delivers its call; the promise the function returns is awaited from Rust. An agent that
   only exists does not keep the process alive.

## Open questions
- How the TypeScript half reaches a host's package before there is an npm package of ours. Proposal: the host keeps a
  copy, and a check fails when it differs from the crate's.
- Whether a host's package exports `sarathi` from its main entry or from a subpath. The main entry is the plan; since
  no native code loads at import, its cost is only the size of the TypeScript half.
