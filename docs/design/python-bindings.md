# Python bindings

Design of `sarathi-py`, the crate that makes Sarathi usable from Python. Status: steps 1 to 3 of
the [order of work](#order-of-work) are written. The TypeScript binding (`sarathi-node`) reuses the parts marked "shared".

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
  a stored session; it needs the `store`, prompt, tools and model the session was started with, and fails while the
  session is open elsewhere, in this process or another.
- A resumed session whose last turn was cut short has `session.unfinished` true. `session.finish()` (or
  `finish_async()`) runs that turn to its end and gives its events like `run`; until then `run` raises `SarathiError`.
  Nothing is finished silently, because a continued turn calls the model and may run tools.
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
  crate keeps the workspace lint: no hand-written `unsafe`.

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
- At interpreter exit an `atexit` hook interrupts running turns and shuts the runtime down without
  waiting for tools beyond one second.
  Before 3.14, CPython ends a thread that wants the GIL during finalization by unwinding its stack, and that crashes
  the process when Rust frames that own Python objects lie on it. So a tool's code never has a Rust frame of ours
  below it, and the hook lets no thread enter a stretch of Rust that calls Python any more and waits, without a limit,
  for those inside one. These stretches are short, but a slow `__str__` or validator in one delays the exit.
  A daemon thread that the author starts and that waits in one of our objects at exit is not covered.

## Tools
`PyTool` implements the `Tool` trait of `sarathi-tools`; the driver does not know it is Python.

- **Threads.** The runtime's async threads never hold the GIL for user code. A plain function runs on a
  Python daemon thread of its own, with the caller's `contextvars` copied. An `async def` tool runs on the caller's
  event loop under `run_async`, and on a loop of its own on such a thread under `run`. Converting the
  arguments runs the author's constructors and validators. For a plain function that is on a thread of the blocking
  pool, before its own thread starts; for an `async def` tool it is on the loop's thread, so under `run_async` a slow
  one blocks the caller's event loop.
- **The waiting thread.** `run` waits with the GIL released and wakes regularly to check for signals. Ctrl-C interrupts
  the turn, waits for it to end in the log, then raises `KeyboardInterrupt`.
- **Permissions.** `read_only=True`, `edits=True` and `evidence="..."` map to `ToolSpec`. `subject="path"` names the
  argument that permission rules match on; it is read from the JSON in Rust, without calling Python, and must be one of
  the schema's `properties` if the schema has them, also with `schema=`. A tool with no
  flag needs approval, so with no `permissions` callback it is refused. The documentation says so next to the first
  example.
- **Host tools.** An opaque `HostTool` class wraps an `Arc<dyn Tool>`, so a host's Rust tools go in the same `tools=`
  list as Python functions. The host makes it with `HostTool::new`; Python can read its name, description and schema,
  not call it. It runs on the runtime's async threads, so one that blocks moves that work to a blocking thread.
  `examples/host.rs` is a host with one such tool.
- **Order.** Tools reach the model in the order given, so the prompt prefix stays the same between runs.

### Results and errors
| The function | The model sees |
|---|---|
| returns a `str` | the text |
| returns anything else | its JSON, also for the types a parameter can have; a value that is not JSON is an error result naming the type |
| returns text with a lone surrogate, as in some file names | U+FFFD in its place, also inside JSON |
| raises `sarathi.ToolError("...")` | an error result with exactly that text |
| raises another exception | an error result, `ValueError: ...`, cut to a fixed length |
| gets arguments that do not fit its signature | an error result naming the argument; the function is not called |
| raises `KeyboardInterrupt` or `SystemExit` | an error result, and the turn is interrupted |

Tracebacks go to the `sarathi` logger, not to the model: they can hold paths and values the author did not mean to
send. A panic or a failed task in the binding also becomes an error result.

### Input schema
The decorator reads the signature once, when the tool is defined.

- Supported: `str`, `int`, `float`, `bool`, `None`, `list[T]`, `dict[str, T]`, `Union` and `Optional`, `Literal`,
  `Enum`, `TypedDict`, dataclasses, `date`, `datetime`, and Pydantic models (by their own schema method, without
  importing Pydantic). `Annotated[T, "text"]` gives a parameter its description.
- The function gets values of the types it names: an `Enum` member, a `date`, an instance of the dataclass or model.
  Of a `Union` it gets the first type that can be made from the value. What a class refuses (`2026-02-31`, an error in
  `__post_init__`, a Pydantic validation error) is an error result naming the argument, such as `points[1]`.
- A model's `$defs` move to the root of the tool's schema, numbered, so that its references hold and two models with a
  type of the same name stay apart.
- A dataclass or `TypedDict` that contains itself is refused; a Pydantic model may.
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

Both read the `StopSignal` in the `CallContext` that the core gives `Tool::call`. `cancelled()` finds it through a
context variable, so it works in whatever the tool calls in its own thread or task. A thread that the tool starts
itself does not inherit the context (free-threaded 3.14 does pass it on), and there `cancelled()` is `False`.

## Permission callback
`PermissionHost::ask` is synchronous and runs in the driver's loop, so it must not wait for Python. The binding
answers `Pending`, has an `Approver` decide on a task of its own, and sends the answer as `Op::ToolDecision`. The
callback runs as a tool does: a plain function on a thread of its own, an `async` one on the caller's loop. A callback
that raises, or returns anything other than the three answers, denies the call, and the exception goes to the
`sarathi` logger. An interrupt ends the question. With no callback, everything that would ask is denied.

`"always"` covers, for the rest of the session, later calls of the same tool with the same `subject`. A tool that names
no subject is covered only for the same input.

## Async turns
- `run_async` needs a running loop and returns an async iterator that belongs to it: reading it on another loop, or
  from two tasks at once, raises `RuntimeError`.
- An event leaves the queue only when the waiting task resumes. A read cancelled by `asyncio.wait_for` loses nothing,
  and the next read goes on from the same event.
- Dropping the iterator, `close()` and `aclose()` interrupt the turn. None of them waits for its end.

## Events (shared)
- An event is a plain `dict` with the serde form of `Event` and its name under `"type"`. (`"kind"` is already a field
  of two events.) The stubs declare a union of `TypedDict`s, so type checkers narrow on `"type"`.
  Those types are `@type_check_only`: the module does not have them, so they are imported under `if TYPE_CHECKING:`.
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
this code is where most of the tests are.

## Size
The binding must fit the host wheel's size gate, a growth of at most 5% (about 0.52 MB for the first host), without an
exemption. The first host already links the same `reqwest`, `rustls` and `tokio`, so the cost is the binding, the loop
and the wire clients, not a second TLS stack.

An estimate after step 1, on Linux x86_64 with the host's release profile: the extension minus one that only links the
shared dependencies is 1.36 MB, 0.70 MB compressed. **That is over the gate by about a third.** The number that counts
is the host wheel built with and without the binding. If that is over too, the binding becomes a cargo feature of the
host build, or it gets smaller first.

## Tests and gates
- Rust unit tests for the parts without PyO3. The extension itself sets `test = false`.
- `pytest` against the built `cdylib`, always with `ScriptedModel`: each row of the results table, schema inference,
  both iterators, a host extension with a Rust tool, early close, Ctrl-C, interrupt during a read and a write tool, a busy session, resume, fork, exit
  during a tool, and a threaded stress test. CI runs them on Python 3.11, the newest release and a free-threaded build.
- `ruff`, `ty` over the tests and `sarathi.pyi`, and a check that the stubs name exactly what the module exports.
- No test calls a live model.

## Order of work
1. The crate, `Agent`, `run`, plain-function tools, the results table, `ScriptedModel`; then the size measurement.
2. `async`, cancellation, the permission callback.
3. Full schema inference, stubs, resume and host tools.

Step 1 builds on the facade's `AgentBuilder` (#56).

## Open questions
- Does the size gate hold? The estimate says no; the host wheel decides (see [Size](#size)).
- Can a forked child build a new agent safely, or should it always raise?
