# Python bindings

Design of `sarathi-py`, the crate that makes Sarathi usable from Python. Status: step 1 of the
[order of work](#order-of-work) is written. The TypeScript binding (`sarathi-node`) reuses the parts marked "shared".

## Goals
- Build an agent in Python, give it Python functions as tools, and read its events as they happen.
- A Python tool can fail, block or be interrupted without a panic, a hung process or a turn left open in the log.
- One implementation of the loop, the permissions and the log: the binding adds no agent logic of its own.
- Small enough to ship inside another project's wheel.

Not in the first version: stores written in Python, custom providers written in Python, MCP and skills options,
hooks, and a standalone package on PyPI.

## The API
```python
import sarathi

@sarathi.tool(read_only=True)
def row_count(table: str) -> int:
    """Count the rows of a table."""
    return db.count(table)

agent = sarathi.Agent(
    model=sarathi.Anthropic("<model>"),      # or OpenAI(...), or ScriptedModel([...]) for tests
    system="You answer questions about the warehouse.",
    tools=[row_count],
    permissions=ask_the_user,                # optional: (tool name, input) -> "allow", "always" or "deny"
    store="sessions/",                       # optional: a folder of JSONL logs; in memory when absent
)

session = agent.session()
for event in session.run("How many orders do we have?"):
    if event["type"] == "delta":
        print(event["text"], end="")
```

- `session.run(text)` is an iterator; `session.run_async(text)` is an async iterator; `session.ask(text)` runs the turn
  and returns the final text. `ask` has no events to show a failure, so it raises `TurnError`, whose `outcome` says how
  the turn ended, unless the turn finished.
- `mode` is `"default"`, `"accept_edits"`, `"plan"` or `"bypass"`, as in the permission engine. `"bypass"` runs every
  tool without asking.
- `session.steer(text)` and `session.interrupt()` may be called from any thread. `agent.resume(session_id)` continues
  a stored session.
- One turn at a time per session. A second `run`, or a `run` from inside a tool of the same session, raises
  `SessionBusy`.
- An API key comes from the argument or the provider's environment variable. It is never in a `repr`, an event or an
  exception.

## The crate
- `crates/sarathi-py`, layer 6 (above the facade), `rlib` and `cdylib`.
- The `rlib` exposes `register(parent)`, which adds the module to a host's extension. That is how a host wheel embeds
  it. The `cdylib` is what our own tests import, and the start of a standalone package.
- `pyo3-ffi` declares `links = "python"`, so one build can hold only one version of it. A host and `sarathi-py` must
  use the same PyO3 minor: we follow the host's (0.30 today) and move together.
- The crate sets neither `abi3` nor `extension-module`: the host chooses the first (our own wheel does in
  `pyproject.toml`), and maturin sets the second through `PYO3_BUILD_EXTENSION_MODULE`, as `.cargo/config.toml` does.
  It must build for `abi3-py311` and for free-threaded Python, so every class
  is `frozen` and shared state is behind `Sync` types.
- PyO3 0.30 needs Rust 1.85, below our 1.94. Its macros are written to compile under `forbid(unsafe_code)`, so the
  plan is to keep the workspace lint. If hand-written `unsafe` turns out to be needed, only this crate gets its own
  lint table, and each block a `// SAFETY:` comment.

## Runtime and sessions (shared)
- One multi-thread tokio runtime per process, started on first use. A host that already has one passes its handle, so
  the process does not get a second pool.
- Each session is an actor: a task owns the `Driver`, and Python holds only a command sender and an event receiver.
- Closing the event iterator early, or dropping it, sends an interrupt and lets the turn end in the log. Dropping the
  `run_turn` future instead would leave the turn open, as after a crash.
- The event channel must not grow without limit when the reader is slow. Queued deltas of the same block are merged;
  other events are kept.
- After a `fork`, the child has no runtime threads. The binding records the process id and raises a clear error in the
  child. Building a new agent there is supported only if a prototype shows it is safe.
- At interpreter exit an `atexit` hook (step 2) interrupts running turns and shuts the runtime down without
  waiting for tools.
  Threads that attach to Python after that use the fallible attach call and give up quietly.

## Tools
`PyTool` implements the `Tool` trait of `sarathi-tools`; the driver does not know it is Python.

- **Threads.** The runtime's async threads never hold the GIL for user code. A plain function runs on the blocking
  pool, with the caller's `contextvars` copied. An `async def` tool runs on the caller's event loop under `run_async`,
  and in its own `asyncio.run` on a blocking thread under `run`.
- **The waiting thread.** `run` waits with the GIL released and wakes regularly to check for signals. Ctrl-C interrupts
  the turn, waits for it to end in the log, then raises `KeyboardInterrupt`.
- **Permissions.** `read_only=True`, `edits=True` and `evidence="..."` map to `ToolSpec`. `subject="path"` names the
  argument that permission rules match on; it is read from the JSON in Rust, without calling Python. A tool with no
  flag needs approval, so with no `permissions` callback it is refused. The documentation says so next to the first
  example.
- **Host tools.** An opaque `HostTool` class wraps an `Arc<dyn Tool>`, so a host's Rust tools go in the same `tools=`
  list as Python functions.
- **Order.** Tools reach the model in the order given, so the prompt prefix stays the same between runs.

### Results and errors
| The function | The model sees |
|---|---|
| returns a `str` | the text |
| returns anything else | its JSON; a value that is not JSON is an error result naming the type |
| returns text with a lone surrogate, as in some file names | U+FFFD in its place, also inside JSON |
| raises `sarathi.ToolError("...")` | an error result with exactly that text |
| raises another exception | an error result, `ValueError: ...`, cut to a fixed length |
| gets arguments that do not fit its signature | an error result naming the argument; the function is not called |
| raises `KeyboardInterrupt` or `SystemExit` | an error result, and the turn is interrupted |

Tracebacks go to the `sarathi` logger, not to the model: they can hold paths and values the author did not mean to
send. A panic or a failed task in the binding also becomes an error result.

### Input schema
The decorator reads the signature once, when the tool is defined. Step 1 has the types up to `Literal`, and `Annotated`.

- Supported: `str`, `int`, `float`, `bool`, `None`, `list[T]`, `dict[str, T]`, `Union` and `Optional`, `Literal`,
  `Enum`, `TypedDict`, dataclasses, `date`, `datetime`, and Pydantic models (by their own schema method, without
  importing Pydantic). `Annotated[T, "text"]` gives a parameter its description.
- The first paragraph of the docstring is the tool's description. A tool without one is refused.
- A missing or unsupported hint, `*args`, `**kwargs` or a positional-only parameter raises `SchemaError` at the
  decorator, naming the parameter. `schema={...}` replaces inference.
- Objects are closed (`additionalProperties: false`), and a parameter with a default is optional. Their
  order is `serde_json`'s: alphabetical, unless the host build turns on `preserve_order`.
- Inference is written in Rust over `inspect` and `typing`, so a host wheel ships no extra Python files except stubs.

## Cancellation
Python code cannot be stopped from outside safely, so cancellation is a request:

- An `async def` tool gets `task.cancel()`.
- A plain function can poll `sarathi.cancelled()`. If it does not, the turn still ends: the core drops a read-only
  call at once and gives a writing call its grace period (30 s). The function then runs on alone in its thread and its
  result is dropped. A writing tool stopped this way may still take effect; the log records its effect as unknown.
- We do not raise exceptions into running threads (`PyThreadState_SetAsyncExc`): it can break the invariants of the
  user's code and does not reach blocking calls.

**Gap in the core.** `ToolboxTools::run` receives a `StopSignal` and discards it, so a `Tool` cannot learn that it
should stop. Until the trait carries the signal, the binding keeps its own token per call. It fires when the binding
interrupts and when the call's future is dropped. That covers every interrupt sent through the binding. Passing the
signal to `Tool::call` would make the token unnecessary; this crate does not wait for it.

## Permission callback
`PermissionHost::ask` is synchronous and runs in the driver's loop, so it must not wait for Python. The binding
answers `Pending`, runs the callback on the blocking pool (or awaits it, if async), and sends the answer as
`Op::ToolDecision`. A callback that raises, or returns anything other than the three answers, denies the call. With
no callback, everything that would ask is denied.

## Events (shared)
- An event is a plain `dict` with the serde form of `Event` and its name under `"type"`. (`"kind"` is already a field
  of two events.) The stubs declare a union of `TypedDict`s, so type checkers narrow on `"type"`.
- `Event` is non-exhaustive: a reader must ignore a `"type"` it does not know.
- The TypeScript binding uses the same serializer. A shared fixture of a scripted session, with its expected events,
  is run by both.
- A turn that fails still ends with `done` and its outcome. An exception is raised only when the turn could not run
  or be recorded. All exceptions derive from `sarathi.SarathiError`.

## Models
`ModelCaller` has an associated type and cannot be a trait object, so the binding has one enum over the Anthropic
caller, the OpenAI caller and a scripted one. `ScriptedModel` replays given replies with no network. It is public,
because users need to test their own tools too.

## Sharing with TypeScript
The session actor, the event serializer, the caller enum and the schema of a parameter list live in `sarathi-binding`,
which does not know PyO3. It is a crate from the start because tests of a crate that links PyO3 need a libpython, and
this code is where most of the tests are. The cancel token joins it in step 2.

## Size
The binding must fit the host wheel's size gate without an exemption. The first host already links the same `reqwest`,
`rustls` and `tokio`, so the expected cost is the binding, the loop and the wire clients, not a second TLS stack. This
is an expectation, not a measurement. The first working version is measured as a wheel built with and without it,
before any more features go in. If it does not fit, it becomes a cargo feature of the host build.

## Tests and gates
- Rust unit tests for the parts without PyO3. The extension itself sets `test = false`.
- `pytest` against the built `cdylib`, always with `ScriptedModel`: each row of the results table, schema inference,
  both iterators, early close, Ctrl-C, interrupt during a read and a write tool, a busy session, resume, fork, exit
  during a tool, and a threaded stress test. CI runs them on Python 3.11, the newest release and a free-threaded build.
- `ruff`, `ty` over the tests and `sarathi.pyi`, and a check that the stubs name exactly what the module exports.
- No test calls a live model.

## Order of work
1. The crate, `Agent`, `run`, plain-function tools, the results table, `ScriptedModel`; then the size measurement.
2. `async`, cancellation, the permission callback. Until then an `async def` or generator tool is refused when it is
   defined.
3. Full schema inference, stubs, resume and host tools.

Step 1 builds on the facade's `AgentBuilder` (#56).

## Open questions
- Does the size gate hold? Answered by step 1.
- Can a forked child build a new agent safely, or should it always raise?
- Should `Tool::call` receive the `StopSignal`? This is a change to a public trait, best made before the first release.
