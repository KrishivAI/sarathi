# sarathi-node

> **Experimental.** First version: 0.1.2. The exports and the TypeScript API may change in any release.

Sarathi for Node, as a Rust crate: an agent whose tools are TypeScript functions. This crate is for the author of a
Node addon written with [napi-rs](https://napi.rs) who wants to ship Sarathi inside it. It is not an npm package.

It has two halves, which must be of the same version:

- **The native half**, the Rust code. Its exports are private to the other half.
- **The TypeScript half**, in `js/src` of this package. That is the public API. Compile it into your own npm package.

## Example

Name the crate once in your addon, which puts its exports there:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
sarathi-node = "0.1.2"

[build-dependencies]
napi-build = "2"
```

```rust,ignore
extern crate sarathi_node;
```

Your addon needs its own `build.rs`, as every napi-rs addon does: this crate can't set the link options of yours.

```rust,ignore
fn main() {
    napi_build::setup();
}
```

In your package, with `js/src` copied to `src/sarathi`, say how the addon is loaded:

```ts
import { createRequire } from "node:module";
import { setAddon } from "./sarathi/host.js";

setAddon(() => createRequire(import.meta.url)("../your-addon.node"));
export * from "./sarathi/index.js";
```

Your users then write:

```ts
import { Agent, anthropic, tool } from "your-package";

const add = tool<{ a: number; b: number }>({
  name: "add",
  description: "Adds two numbers.",
  input: {
    type: "object",
    properties: { a: { type: "number" }, b: { type: "number" } },
    required: ["a", "b"],
  },
  readOnly: true,
  run: ({ a, b }) => a + b,
});

// The key is read from ANTHROPIC_API_KEY.
const agent = new Agent({ model: anthropic("claude-opus-5-6"), system: "You do sums.", tools: [add] });
const session = await agent.session();
console.log(await session.ask("What is 2 + 3?"));
```

Node 22 or later.

## Known limits

- This is a Rust crate and its TypeScript sources for the author of a napi-rs addon. There is no npm package.
- The host addon must use the same napi major version as this crate.
- A tool's `input` is a JSON Schema you write. Arguments are checked only if you give `parse`.
- There is no synchronous `run` or `ask`.
- A tool that computes without awaiting blocks the event loop: no interrupt reaches it.
- Integers above 2^53 lose digits.
- No JavaScript stores or providers, MCP or skills options, hooks, or browser use.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. To build an agent in Rust,
use the [`sarathi`](https://crates.io/crates/sarathi) facade crate.

> **Status: pre-release, experimental.** The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
