# sarathi-py (S6)

Sarathi for Python: the extension module `sarathi`. Design: `docs/design/python-bindings.md`.

## Boundary
- Converts values and calls functions. Sessions, events, models and schema checks are in `sarathi-binding`, shared with
  the TypeScript binding: logic that TypeScript also needs goes there.
- `register(parent)` puts the same module in a host extension.

## Files
- `src/lib.rs` the module and `register`. `src/agent.rs` `Agent`, `Session`, `Turn`. `src/async_turn.rs` `AsyncTurn`.
  `src/call.rs` calls of Python functions, plain and `async`, their context and their cancellation; `src/call.py` the
  threads they run on. `src/tool.rs` `tool`, `Tool`. `src/host.rs` `HostTool` and the `tools=` list. `src/permit.rs`
  the permission callback. `src/infer.rs` description and schema from a function, `src/shape.rs` the schema of its
  parameters' types. `src/models.rs` the model classes.
  `src/runtime.rs` the one tokio runtime. `src/errors.rs` the exceptions.
- `sarathi.pyi` the stubs: change them with the module (`tests/test_stubs.py` compares names and parameters, `ty` the
  types). `examples/host.rs` a host extension, for `tests/test_host.py`.

## Rules
- Never wait with the interpreter attached: `py.detach` around every wait, and look for signals between waits.
- Never hold a Rust lock while Python code runs. Dropping a `Py` can run Python code.
- An event is taken from the turn only in the step that returns it, so a cancelled `await` loses none.
- A tool's failure is a result the model reads, never an exception out of the turn.
- A key never reaches a `repr`, an exception or a log.

## Tests
`cargo test` has none (the code needs a running Python). They are `tests/*.py`:
`cd crates/sarathi-py && uv venv && uv pip install pytest pydantic && uvx maturin develop --uv && .venv/bin/pytest`. No test uses
a network or a key.

`tests/test_host.py` is skipped unless `SARATHI_HOST` names the built example. For the interpreter in `.venv`:
`PYO3_BUILD_EXTENSION_MODULE=1 PYO3_PYTHON=$PWD/.venv/bin/python cargo build -p sarathi-py --example host`, then
`SARATHI_HOST=<target>/debug/examples/libhost.so`. Types: `uvx ty@0.0.89 check --python .venv`.
