// SPDX-License-Identifier: Apache-2.0
//! The model classes.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use sarathi_binding::{ModelError, Provider};

use crate::tool::to_value;

/// The answer's token limit unless the caller gives one.
const MAX_TOKENS: u32 = 8192;

/// The base of the model classes.
#[pyclass(frozen, subclass, module = "sarathi")]
pub(crate) struct Model {
    pub(crate) model: sarathi_binding::Model,
    repr: String,
}

#[pymethods]
impl Model {
    fn __repr__(&self) -> &str {
        &self.repr
    }
}

fn wrong(error: ModelError) -> PyErr {
    PyValueError::new_err(error.to_string())
}

fn hosted(
    provider: Provider,
    class: &str,
    variable: &str,
    name: &str,
    key: Option<String>,
    max_tokens: u32,
    base_url: Option<String>,
) -> PyResult<Model> {
    // The environment's key is the provider's: it is not sent to another server unasked.
    let from_env = || base_url.is_none().then(|| std::env::var(variable).ok())?;
    let key = key.or_else(from_env).unwrap_or_default();
    if key.is_empty() && base_url.is_none() {
        return Err(PyValueError::new_err(format!(
            "{class} needs an API key: pass `api_key` or set {variable}"
        )));
    }
    let model = sarathi_binding::Model::hosted(provider, name, key, max_tokens, base_url);
    Ok(Model {
        model: model.map_err(wrong)?,
        repr: format!("{class}({name:?})"),
    })
}

/// A model of Anthropic's API. The key is `api_key` or `ANTHROPIC_API_KEY`.
#[pyclass(frozen, extends = Model, module = "sarathi")]
pub(crate) struct Anthropic;

#[pymethods]
impl Anthropic {
    #[new]
    #[pyo3(signature = (model, *, api_key = None, max_tokens = MAX_TOKENS, base_url = None))]
    fn new(
        model: &str,
        api_key: Option<String>,
        max_tokens: u32,
        base_url: Option<String>,
    ) -> PyResult<PyClassInitializer<Self>> {
        let (kind, variable) = (Provider::Anthropic, "ANTHROPIC_API_KEY");
        let model = hosted(
            kind,
            "Anthropic",
            variable,
            model,
            api_key,
            max_tokens,
            base_url,
        )?;
        Ok(PyClassInitializer::from(model).add_subclass(Self))
    }
}

/// A model of OpenAI's API, or with `base_url` of a server that speaks it. The key is `api_key` or `OPENAI_API_KEY`.
#[pyclass(frozen, extends = Model, module = "sarathi")]
pub(crate) struct OpenAI;

#[pymethods]
impl OpenAI {
    #[new]
    #[pyo3(signature = (model, *, api_key = None, max_tokens = MAX_TOKENS, base_url = None))]
    fn new(
        model: &str,
        api_key: Option<String>,
        max_tokens: u32,
        base_url: Option<String>,
    ) -> PyResult<PyClassInitializer<Self>> {
        let (kind, variable) = (Provider::OpenAi, "OPENAI_API_KEY");
        let model = hosted(
            kind, "OpenAI", variable, model, api_key, max_tokens, base_url,
        )?;
        Ok(PyClassInitializer::from(model).add_subclass(Self))
    }
}

/// A model that gives `replies` in order, for tests. Each is a string, a content block or a list of blocks.
#[pyclass(frozen, extends = Model, module = "sarathi")]
pub(crate) struct ScriptedModel;

#[pymethods]
impl ScriptedModel {
    #[new]
    fn new(replies: Vec<Bound<'_, PyAny>>) -> PyResult<PyClassInitializer<Self>> {
        let replies: Vec<_> = replies.iter().map(to_value).collect::<PyResult<_>>()?;
        let repr = format!("ScriptedModel({} replies)", replies.len());
        let model = sarathi_binding::Model::scripted(replies).map_err(wrong)?;
        Ok(PyClassInitializer::from(Model { model, repr }).add_subclass(Self))
    }
}
