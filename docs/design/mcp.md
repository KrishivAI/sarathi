# MCP client and server (`sarathi-mcp`)

## Client

`McpServer` connects to one server over a child process's standard streams or streamable HTTP
and offers its tools. The handshake is `server/discover`, falling back to `initialize`.

| Subject | Rule |
|---|---|
| Name | `mcp__<server>__<tool>`; a server name is 1 to 32 of `a-z`, `0-9`, `-` |
| Permission | writing tool unless listed in `ServerOptions::read_only`; `readOnlyHint` is ignored |
| Limits | 256 tools, 2 KiB description, 32 KiB schema, 64 KiB result or error; 32 skipped tools named, the rest counted; 30 s connect, 120 s call |
| Child process | inherits `PATH`, `HOME`, `LANG`, `LC_ALL`, `TMPDIR`; on Windows `SystemRoot`, `USERPROFILE`, `TEMP`, `TMP` |
| HTTP | https, or http to this machine, which never uses a proxy; redirects are not followed; errors show only scheme, host and port |
| Order | tools are sorted by name, so the prompt prefix does not depend on the server |

A tool that cannot be offered is reported by `McpServer::skipped`. Only text reaches the model;
other content is named and omitted. Not done: OAuth, resources, prompts, tool-list changes
during a session.

## Server

`McpService` offers the tools of a host's `ToolRunner` to outside agents, over standard streams
(`serve_stdio`) or any byte stream (`serve`). An agent is offered as a tool: the host wraps a run
of it as a `Tool`. The host chooses every tool; this crate adds none.

| Subject | Rule |
|---|---|
| Listed | read-only tools, and the writing tools named in `ServeOptions::writing_tools` (default none) |
| Unlisted | a call is answered as an unknown tool and never reaches the runner |
| Permission | every call passes the runner's hooks and gate; the opt-in lists a tool but does not allow it |
| Order | one call at a time, 4 waiting, the next is refused |
| Limits | 10 minutes for a call, the wait for its turn and a permission question included; 64 KiB result or error. A call cut while waiting for its turn says it did not run; any other says its effect is unknown |
| Failures | a result with `isError`, so the caller's model can read it |

`readOnlyHint` is sent as information; nothing is enforced by it. Not done: HTTP, resources,
prompts, progress notifications.
