// SPDX-License-Identifier: Apache-2.0
//! Tools a host extension wrote in Rust, and the list that takes them next to Python functions.

use std::sync::Arc;

use pyo3::prelude::*;
use sarathi::tools::{BoxFuture, StopSignal, ToolSpec};
use serde_json::Value;

use crate::call::Link;
use crate::tool::{Tool, from_json};

/// A tool written in Rust, for the same `tools=` list as Python functions. Python code cannot make or call one: a host
/// extension makes it with [`HostTool::new`] and hands it out.
///
/// The tool runs on the async threads of Sarathi's runtime. One that blocks, or that attaches to Python, does that on
/// `tokio::task::spawn_blocking`.
#[pyclass(frozen, module = "sarathi")]
pub struct HostTool {
    tool: Arc<dyn sarathi::tools::Tool>,
    /// Read once, so the name checked in `Agent` is the name the model sees.
    spec: ToolSpec,
}

impl HostTool {
    /// Makes `tool` ready for Python. One value may be used by many sessions at the same time.
    pub fn new(tool: Arc<dyn sarathi::tools::Tool>) -> Self {
        let spec = tool.spec();
        Self { tool, spec }
    }
}

#[pymethods]
impl HostTool {
    /// The name the model calls it by.
    #[getter]
    fn name(&self) -> &str {
        &self.spec.name
    }

    /// What the model reads about it.
    #[getter]
    fn description(&self) -> &str {
        &self.spec.description
    }

    /// The JSON Schema of its arguments.
    #[getter]
    fn schema<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        from_json(py, &self.spec.input_schema.to_string())
    }

    fn __repr__(&self) -> String {
        format!("<sarathi.HostTool {}>", self.spec.name)
    }
}

/// One entry of `tools=`.
pub(crate) enum AnyTool {
    Function(Tool),
    Host(Shared),
}

impl AnyTool {
    /// `HostTool` and `Tool` objects, or functions taken as `tool` with no options takes them.
    pub(crate) fn list(tools: &[Bound<'_, PyAny>]) -> PyResult<Vec<Self>> {
        let one = |tool: &Bound<'_, PyAny>| match tool.cast::<HostTool>() {
            Ok(host) => Ok(Self::Host(Shared::of(host.get()))),
            Err(_) => Tool::of(tool).map(Self::Function),
        };
        tools.iter().map(one).collect()
    }

    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Function(tool) => tool.name_str(),
            Self::Host(tool) => &tool.spec.name,
        }
    }

    /// The tool for one session.
    pub(crate) fn bind(&self, link: &Arc<Link>) -> Box<dyn sarathi::tools::Tool> {
        match self {
            Self::Function(tool) => tool.bind(link),
            Self::Host(tool) => Box::new(tool.clone()),
        }
    }
}

/// A host's tool, shared by the sessions of an agent.
#[derive(Clone)]
pub(crate) struct Shared {
    tool: Arc<dyn sarathi::tools::Tool>,
    spec: ToolSpec,
}

impl Shared {
    fn of(host: &HostTool) -> Self {
        Self {
            tool: Arc::clone(&host.tool),
            spec: host.spec.clone(),
        }
    }
}

impl sarathi::tools::Tool for Shared {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    fn subject(&self, input: &Value) -> Option<String> {
        self.tool.subject(input)
    }

    fn call<'a>(&'a self, input: &'a Value) -> BoxFuture<'a, Result<String, String>> {
        self.tool.call(input)
    }

    fn call_until<'a>(
        &'a self,
        input: &'a Value,
        stop: StopSignal,
    ) -> BoxFuture<'a, Result<String, String>> {
        self.tool.call_until(input, stop)
    }
}
