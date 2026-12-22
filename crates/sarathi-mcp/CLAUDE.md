# sarathi-mcp

`rmcp` client and server: an MCP server's tools as `sarathi_tools::Tool`s, and a host's
`ToolRunner` served to outside agents. Design: `docs/design/mcp.md`.

- A server is untrusted. A tool is a writing tool unless the caller names it as read-only; never
  derive that from the server's annotations.
- Every server-supplied size that is kept is capped; the client library has by then read the whole
  answer and every page of the tool list into memory. Tool names are used as they are or the tool is
  skipped.
- A child process does not inherit the environment beyond the listed variables.
- `Cargo.lock` holds the exact `rmcp` version and a bump is its own PR; no `auth` feature. Run `cargo deny check` when changing it.
- Served tools are read-only unless named in `ServeOptions::writing_tools`; every call goes
  through the `ToolRunner`, never to a `Toolbox` directly.
- This crate defines no tool of its own; a new public tool in a product needs an ADR.
