# sarathi-mcp

`rmcp` client: an MCP server's tools as `sarathi_tools::Tool`s. Design: `docs/design/mcp.md`.

- A server is untrusted. A tool is a writing tool unless the caller names it as read-only; never
  derive that from the server's annotations.
- Every server-supplied size that is kept is capped; the client library has by then read the whole
  answer and every page of the tool list into memory. Tool names are used as they are or the tool is
  skipped.
- A child process does not inherit the environment beyond the listed variables.
- `rmcp` is pinned exactly and has no `auth` feature. Run `cargo deny check` when changing it.
- A server side (agents as MCP tools) is not here yet; a new public tool needs an ADR.
