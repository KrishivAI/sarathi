// SPDX-License-Identifier: Apache-2.0
//! A host extension: it embeds the module as `host.sarathi` and hands out a tool written in Rust.
//!
//! `tests/test_host.py` loads it.

use std::sync::Arc;

use pyo3::prelude::*;
use sarathi::tools::{BoxFuture, CallContext, Tool, ToolSpec};
use sarathi_py::HostTool;
use serde_json::{Value, json};

/// Counts the characters of a text.
struct Count;

impl Tool for Count {
    fn spec(&self) -> ToolSpec {
        let text = json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]});
        ToolSpec::new("count", "Counts the characters of a text.", text).read_only()
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        _: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let text = input["text"].as_str().ok_or("`text` is not a string")?;
            Ok(text.chars().count().to_string())
        })
    }
}

/// The host's tool, for `sarathi.Agent(tools=...)`.
#[pyfunction]
fn count() -> HostTool {
    HostTool::new(Arc::new(Count))
}

#[pymodule(gil_used = false)]
fn host(m: &Bound<'_, PyModule>) -> PyResult<()> {
    sarathi_py::register(m)?;
    m.add_function(wrap_pyfunction!(count, m)?)
}
