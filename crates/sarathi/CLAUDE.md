# sarathi (S5, facade)
Re-exports every layer crate under a short module name (`protocol`, `provider`, `session_log`, `tools`, `context`,
`agent`) and the run loop's main types at the root; features pass through (`anthropic`, `openai`, `jsonl`, `fs`, all
default).
`src/builder.rs`: `AgentBuilder` (safe defaults: memory store, default mode, asks refused) returns the core's `Driver`.
The driver adds the JSON-step protocol text to the system prompt itself; the builder must not. The gate goes in before
`ToolboxTools::defs`, since it adds the plan tool. `examples/offline_agent.rs` and `tests/builder.rs` need `anthropic`.
