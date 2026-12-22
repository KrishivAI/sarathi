// SPDX-License-Identifier: Apache-2.0
//! Sarathi for Python: an agent whose tools are Python functions.
//!
//! The classes here only convert values; sessions, events and models are in `sarathi-binding`. The extension is the
//! module `sarathi`. A host extension embeds the same module with [`register`] and adds its own Rust tools as
//! [`HostTool`]s (`examples/host.rs`).

mod agent;
mod async_turn;
mod call;
mod errors;
mod host;
mod infer;
mod models;
mod permit;
mod runtime;
mod shape;
mod tool;

use pyo3::prelude::*;

pub use crate::host::HostTool;

/// The `sarathi` extension module.
#[pymodule(name = "sarathi", gil_used = false)]
fn extension(m: &Bound<'_, PyModule>) -> PyResult<()> {
    fill(m)
}

/// Adds the module to `parent` as its attribute `sarathi`, for a host extension.
///
/// # Errors
/// Python refused the module.
pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "sarathi")?;
    fill(&m)?;
    parent.add_submodule(&m)
}

fn fill(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<agent::Agent>()?;
    m.add_class::<agent::Session>()?;
    m.add_class::<agent::Turn>()?;
    m.add_class::<async_turn::AsyncTurn>()?;
    m.add_class::<tool::Tool>()?;
    m.add_class::<HostTool>()?;
    m.add_class::<models::Model>()?;
    m.add_class::<models::Anthropic>()?;
    m.add_class::<models::OpenAI>()?;
    m.add_class::<models::ScriptedModel>()?;
    m.add_function(wrap_pyfunction!(tool::tool, m)?)?;
    m.add_function(wrap_pyfunction!(call::cancelled, m)?)?;
    m.add("SarathiError", py.get_type::<errors::SarathiError>())?;
    m.add("SessionBusy", py.get_type::<errors::SessionBusy>())?;
    m.add("SchemaError", py.get_type::<errors::SchemaError>())?;
    m.add("ToolError", py.get_type::<errors::ToolError>())?;
    m.add("TurnError", py.get_type::<errors::TurnError>())
}
