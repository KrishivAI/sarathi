# sarathi-py

> **Experimental.** First version: 0.1.2. The Rust API and the Python API may change in any release.

Sarathi for Python, as a Rust crate: an agent whose tools are Python functions. This crate is for the author of a
Python extension written with [PyO3](https://pyo3.rs) who wants to ship Sarathi inside it. It is not a Python package:
`pip` can't install it.

- `register(parent)` adds the module `sarathi` to your extension module.
- `HostTool` hands a tool written in Rust to the Python side, for `Agent(tools=[...])`.

## Example

An extension `host` with the module `host.sarathi` in it:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
pyo3 = "0.30"
sarathi-py = "0.1.2"
```

```rust,ignore
use pyo3::prelude::*;

#[pymodule(gil_used = false)]
fn host(m: &Bound<'_, PyModule>) -> PyResult<()> {
    sarathi_py::register(m)
}
```

Then, in Python:

```python
from host import sarathi


@sarathi.tool(read_only=True)
def add(a: int, b: int) -> int:
    """Add two numbers."""
    return a + b


model = sarathi.Anthropic("claude-opus-5-6")  # the key is read from ANTHROPIC_API_KEY
agent = sarathi.Agent(model=model, system="You do sums.", tools=[add])
print(agent.session().ask("What is 2 + 3?"))
```

`examples/host.rs` in this package also hands out a Rust tool. `sarathi.pyi` has the types of the module; copy it into
your own package. Python 3.11 or later, also free-threaded. The PyO3 version must be the one this crate uses.

## Known limits

- This is a Rust crate for the author of a PyO3 extension. There is no standalone PyPI package.
- In the mode `default`, every tool that is not `read_only` needs approval, so it is refused without a `permissions`
  callback. `accept_edits` also allows the tools marked `edits`, `plan` allows only the `read_only` ones, and `bypass`
  allows all.
- A plain (not `async`) function can't be stopped from outside. It has to poll `sarathi.cancelled()`, and threads it
  starts may not inherit the context that this reads. A tool that is not `read_only` gets 30 seconds to stop, and may
  still take effect after that.
- Parameters come from type hints. Supported: `str`, `int`, `float`, `bool`, `None`, `list[T]`, `dict[str, T]`, unions,
  `Literal`, `Enum`, `TypedDict`, dataclasses, `date`, `datetime` and Pydantic models. A missing or other hint,
  `*args`, `**kwargs`, a positional-only parameter or a type that contains itself raises `SchemaError`, unless you give
  the schema with `schema=`.
- A tool needs a docstring or `description=`, and can't be a generator function.
- No custom stores or providers, MCP or skills options, or hooks from Python.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. To build an agent in Rust,
use the [`sarathi`](https://crates.io/crates/sarathi) facade crate.

> **Status: pre-release, experimental.** The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
