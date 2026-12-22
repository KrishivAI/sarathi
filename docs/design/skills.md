# Skill, subagent and instruction files

`sarathi-skills` reads three file formats into plain values. It runs nothing: a host decides how a skill's text, an
agent's prompt and a tool list are used, under its own permission rules.

| Format | Where | Fields read |
|---|---|---|
| `SKILL.md` ([Agent Skills](https://agentskills.io/specification)) | `<root>/<name>/SKILL.md` | `name`, `description`, `license`, `compatibility`, `metadata`, `allowed-tools`, body |
| Subagent definition ([Claude Code](https://code.claude.com/docs/en/sub-agents)) | `<root>/*.md` | `name`, `description`, `tools`, `disallowedTools`, `model`, body |
| `AGENTS.md` | each directory from the project root to the working directory | whole file |

## Rules

- **Frontmatter is a YAML subset**: plain, quoted and block scalars, block and `[..]` lists, one level of string map.
  Unknown keys are ignored, whatever their shape. No YAML dependency is added.
- **Limits fail closed.** An absent `tools` means the parent's tools; an empty one means none; a shape that cannot be
  read rejects the file. `allowed-tools` in a skill is a request, never a grant.
  A nested collection is not a string, and an open quote or parenthesis in a tool list rejects the file.
- **Paths.** A file that resolves outside its root is refused, and so is a link swapped in between the check and the open (on Unix, any swapped
  file). A process that can rename directories under the root while it is being read is not defended against.
- **Deterministic.** Results are sorted by name, and earlier roots win over later ones, so a catalog built from them is
  stable in a session's fixed prefix.
- **Bounded and contained.** A file is at most 256 KiB. A file that resolves outside its root is refused.
- **Errors.** A bad skill or agent is skipped and reported. A bad `AGENTS.md` is an error.

## Not here

Loading a skill on demand (a tool that returns a skill's body) and running a subagent belong to the core and the hosts.
