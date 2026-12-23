# MCP client (`sarathi-mcp`)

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
during a session, and the server side.
