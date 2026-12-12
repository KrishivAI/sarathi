# sarathi (S5, facade)
Re-exports every layer crate under a short module name (`protocol`, `provider`, `session_log`, `tools`, `context`,
`agent`) and the run loop's main types at the root; features pass through (`anthropic`, `openai`, `jsonl`, `fs`, all
default).
Status: re-exports only. The builder and the minimal example agent are still to come.
