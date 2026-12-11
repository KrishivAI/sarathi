# sarathi-tools

Tools, permissions and hooks (layer S2).

Three of Sarathi's four host seams live here: the tools a host offers (`Toolbox`), the permission callback
(`PermissionHost`), and the hooks that run around a call (`Hook`). Every call goes through `ToolRunner` in this
order: pre-tool hooks, the permission check (rules, then mode, then host), the tool, post-tool hooks. When a tool
itself fails, the model reads the failure as an observation; it never fails the run.

Rules take the form `Tool(pattern)` with an effect: allow, ask or deny. Deny always wins, then ask, then allow. A call
that no rule matches falls back to the permission mode (`Mode`).

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
