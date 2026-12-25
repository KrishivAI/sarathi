# sarathi-tools

Tools, permissions and hooks (layer S2).

Three of Sarathi's four host seams live here: the tools a host offers (`Toolbox`), the permission callback
(`PermissionHost`), and the hooks that run around a call (`Hook`). Every call goes through `ToolRunner` in this
order: pre-tool hooks, the permission check (rules, then mode, then host), the tool, post-tool hooks. The
`sarathi-core` driver uses the parts in a different order: the permission check first, then pre-tool hooks. A hook
that rewrites the input sends the rewritten call through the rules again, and only an allow lets it run; a rewrite
that would need asking is refused, not asked about. When a tool
itself fails, the model reads the failure as an observation; it never fails the run.

Rules take the form `Tool(pattern)` with an effect: allow, ask or deny. Deny always wins, then ask, then allow. A call
that no rule matches falls back to the permission mode (`Mode`). Two exceptions: in plan mode a tool that is not
read-only is denied even when an allow rule matches, and in `ToolRunner` a host's "allow always" answer adds a
session allow rule for that exact call, which then runs later matching calls without asking even where an ask rule
matches. The `sarathi-core` driver keeps "allow always" itself instead: no session rule is added; the core records
the answer in the log (so it survives a restart) and runs later calls of that tool on the same subject without
asking (for a tool that reports no subject: later calls with the same input). Deny rules still win in both.

Part of [Sarathi](https://github.com/KrishivAI/sarathi), an embeddable agent harness in Rust. Most hosts depend on the
[`sarathi`](https://crates.io/crates/sarathi) facade crate, which re-exports this one.

> **Status: pre-release.** The API is unstable until 1.0. The minimum supported Rust version is 1.94.

## Example

Define a tool, add it to a set and ask the policy what would happen before anything runs.

In your `Cargo.toml`:

```toml
[dependencies]
sarathi-tools = "0.1"
serde_json = "1"
```

```rust
use sarathi_tools::{BoxFuture, CallContext, Mode, Policy, Tool, ToolSet, ToolSpec, Toolbox, Verdict};
use serde_json::{Value, json};

struct WordCount;

impl Tool for WordCount {
    fn spec(&self) -> ToolSpec {
        let schema = json!({"type": "object", "properties": {"text": {"type": "string"}}});
        ToolSpec::new("word_count", "Counts the words in a text.", schema).read_only()
    }

    fn call<'a>(&'a self, input: &'a Value, _: &'a CallContext) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let text = input["text"].as_str().ok_or("`text` is missing")?;
            Ok(text.split_whitespace().count().to_string())
        })
    }
}

fn main() -> Result<(), sarathi_tools::ToolError> {
    let mut tools = ToolSet::new();
    tools.add(WordCount)?;
    let policy = Policy::new(Mode::Default);
    for spec in tools.tools() {
        assert_eq!(policy.evaluate(&spec, None), Verdict::Allow);
    }
    Ok(())
}
```

## License

Apache-2.0. See `LICENSE` and `NOTICE` in this package.
