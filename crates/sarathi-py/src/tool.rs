// SPDX-License-Identifier: Apache-2.0
//! Python functions as tools.

use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use pyo3::exceptions::{PyKeyboardInterrupt, PySystemExit, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyString, PyTuple};
use sarathi::tools::{BoxFuture, CallContext, ToolSpec};
use sarathi_binding::Session;
use sarathi_binding::schema::Params;
use serde_json::Value;

use crate::errors::{SchemaError, ToolError};
use crate::infer;

/// How much of an unexpected exception's text the model reads, in characters.
const MAX_ERROR: usize = 2000;

/// A Python function the model can call. Made by `sarathi.tool`; calling it calls the function.
#[pyclass(frozen, module = "sarathi")]
pub(crate) struct Tool(Arc<Function>);

struct Function {
    call: Py<PyAny>,
    spec: ToolSpec,
    /// Absent when the author gave the schema: then the function checks its own arguments.
    params: Option<Params>,
    subject: Option<String>,
}

#[pymethods]
impl Tool {
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        py: Python<'_>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        self.0.call.call(py, args, kwargs)
    }

    /// The name the model calls it by.
    #[getter]
    fn name(&self) -> &str {
        &self.0.spec.name
    }

    /// What the model reads about it.
    #[getter]
    fn description(&self) -> &str {
        &self.0.spec.description
    }

    /// The JSON Schema of its arguments.
    #[getter]
    fn schema<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        from_json(py, &self.0.spec.input_schema.to_string())
    }

    /// The function.
    #[getter]
    fn __wrapped__(&self, py: Python<'_>) -> Py<PyAny> {
        self.0.call.clone_ref(py)
    }

    fn __repr__(&self) -> String {
        format!("<sarathi.Tool {}>", self.0.spec.name)
    }
}

impl Tool {
    /// The tools of `tools=`: `Tool` objects, or functions taken as `tool` with no options takes them.
    pub(crate) fn list(tools: Vec<Bound<'_, PyAny>>) -> PyResult<Vec<Self>> {
        let one = |tool: &Bound<'_, PyAny>| match tool.cast::<Self>() {
            Ok(tool) => Ok(Self(Arc::clone(&tool.get().0))),
            Err(_) => Options::default().build(tool),
        };
        tools.iter().map(one).collect()
    }

    pub(crate) fn name_str(&self) -> &str {
        &self.0.spec.name
    }

    /// The tool for one session.
    pub(crate) fn bind(&self, link: &Arc<Link>) -> Box<dyn sarathi::tools::Tool> {
        Box::new(Bridge {
            function: Arc::clone(&self.0),
            link: Arc::clone(link),
            _release: Release,
        })
    }
}

#[derive(Clone, Default)]
struct Options {
    name: Option<String>,
    description: Option<String>,
    read_only: bool,
    edits: bool,
    evidence: Option<String>,
    subject: Option<String>,
    schema: Option<Value>,
}

/// Makes a function a tool: `@tool` or `@tool(read_only=True)`.
///
/// The arguments' schema comes from the type hints and the description from the docstring's first paragraph. A tool
/// that is not `read_only` changes things. In the mode `default` each of its calls needs approval, and nothing can
/// give that approval yet, so the call is refused; `accept_edits` allows the tools that `edits`, `plan` none of them
/// and `bypass` all.
#[pyfunction]
#[pyo3(signature = (
    function = None, /, *, name = None, description = None, read_only = false, edits = false, evidence = None,
    subject = None, schema = None
))]
#[expect(
    clippy::too_many_arguments,
    reason = "keyword arguments of a Python function"
)]
pub(crate) fn tool<'py>(
    py: Python<'py>,
    function: Option<Bound<'py, PyAny>>,
    name: Option<String>,
    description: Option<String>,
    read_only: bool,
    edits: bool,
    evidence: Option<String>,
    subject: Option<String>,
    schema: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    if read_only && edits {
        return Err(PyValueError::new_err(
            "a tool is `read_only` or it `edits`, not both",
        ));
    }
    let options = Options {
        name,
        description,
        read_only,
        edits,
        evidence,
        subject,
        schema: schema.as_ref().map(to_value).transpose()?,
    };
    if let Some(function) = function {
        return Ok(Bound::new(py, options.build(&function)?)?.into_any());
    }
    let decorate = move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
        options.build(&args.get_item(0)?)
    };
    Ok(PyCFunction::new_closure(py, None, None, decorate)?.into_any())
}

impl Options {
    fn build(&self, function: &Bound<'_, PyAny>) -> PyResult<Tool> {
        if !function.is_callable() {
            return Err(SchemaError::new_err(format!(
                "a tool must be a function, not {}",
                function.get_type().name()?
            )));
        }
        let own = || function.getattr("__name__").and_then(|n| n.extract()).ok();
        let name: String = self.name.clone().or_else(own).unwrap_or_default();
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        if name.is_empty() || name.len() > 64 || !name.chars().all(allowed) {
            return Err(SchemaError::new_err(format!(
                "`{name}` cannot be a tool's name: use 1 to 64 letters, digits, `_` or `-` (pass `name=`)"
            )));
        }
        infer::refuse_async(function, &name)?;
        let description = match &self.description {
            Some(text) => text.clone(),
            None => infer::description(function)?.ok_or_else(|| {
                SchemaError::new_err(format!(
                    "tool `{name}` needs a docstring or `description=`: the model reads it to choose the tool"
                ))
            })?,
        };
        let params = match self.schema {
            Some(_) => None,
            None => Some(infer::params(function, &name)?),
        };
        if let (Some(subject), Some(params)) = (&self.subject, &params)
            && params.schema()["properties"].get(subject).is_none()
        {
            return Err(SchemaError::new_err(format!(
                "tool `{name}`: the subject `{subject}` is not one of its parameters"
            )));
        }
        let schema = match (&self.schema, &params) {
            (Some(schema), _) => schema.clone(),
            (None, params) => params.as_ref().map(Params::schema).unwrap_or_default(),
        };
        let mut spec = ToolSpec::new(name, description, schema);
        if self.read_only {
            spec = spec.read_only();
        }
        if self.edits {
            spec = spec.edits();
        }
        if let Some(kind) = &self.evidence {
            spec = spec.evidence(kind.clone());
        }
        Ok(Tool(Arc::new(Function {
            call: function.clone().unbind(),
            spec,
            params,
            subject: self.subject.clone(),
        })))
    }
}

/// The `contextvars` context of a turn.
pub(crate) type Context = Arc<Py<PyAny>>;

/// What a session's tools share with it.
#[derive(Default)]
pub(crate) struct Link {
    /// Set once the session has started; weak, because the session holds its tools.
    pub(crate) session: OnceLock<Weak<Session>>,
    /// The `contextvars` context of the last `run`. Weak, because a context can hold the session: the `Turn` owns it.
    context: Mutex<Weak<Py<PyAny>>>,
}

impl Link {
    /// Starts a turn with `run`. Its tools run in the caller's context for as long as the returned one is kept.
    pub(crate) fn start<T, E>(
        &self,
        py: Python<'_>,
        run: impl FnOnce() -> Result<T, E>,
    ) -> PyResult<Result<(T, Context), E>> {
        let context = py.import("contextvars")?.call_method0("copy_context")?;
        let context = Arc::new(context.unbind());
        // Locked until the turn has started, so that its first tool waits for the context. A turn that is refused
        // leaves the context of the running one.
        let mut current = self.context.lock().unwrap_or_else(PoisonError::into_inner);
        let started = run();
        if started.is_ok() {
            *current = Arc::downgrade(&context);
        }
        drop(current);
        Ok(started.map(|turn| (turn, context)))
    }

    fn context(&self, py: Python<'_>) -> Option<Py<PyAny>> {
        let context = self
            .context
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade();
        // Cloned after the lock: this may be the last owner, and dropping a context can run Python code.
        context.map(|c| c.clone_ref(py))
    }

    fn interrupt(&self) {
        if let Some(session) = self.session.get().and_then(Weak::upgrade) {
            session.interrupt();
        }
    }
}

struct Bridge {
    function: Arc<Function>,
    link: Arc<Link>,
    /// Last, so that it is dropped after the Python objects.
    _release: Release,
}

/// Lets go of the Python objects dropped just before it. PyO3 keeps a reference dropped by a thread that is not
/// attached until some thread attaches, and after the end of a session that may never happen.
struct Release;

impl Drop for Release {
    fn drop(&mut self) {
        // Not on an async thread: attaching can wait long for the GIL.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn_blocking(|| Python::try_attach(|_| ()));
        }
    }
}

impl sarathi::tools::Tool for Bridge {
    fn spec(&self) -> ToolSpec {
        self.function.spec.clone()
    }

    fn subject(&self, input: &Value) -> Option<String> {
        // What the function gets, which can be written differently from what the model sent (`2.0` for `2`).
        let read = self.function.params.as_ref().map(|p| p.read(input));
        let input = match &read {
            Some(Ok(read)) => read,
            _ => input,
        };
        let value = input.get(self.function.subject.as_ref()?)?;
        Some(
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned),
        )
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        // A running Python function cannot be stopped, so there is nothing to watch.
        _cx: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let input = match &self.function.params {
                Some(params) => params.read(input).map_err(|e| e.to_string())?.to_string(),
                None => input.to_string(),
            };
            let (function, link) = (Arc::clone(&self.function), Arc::clone(&self.link));
            let gone = || Err("the tool stopped without a result".to_owned());
            // Not on an async thread: the function may run for long.
            tokio::task::spawn_blocking(move || {
                Python::try_attach(|py| function.run(py, &input, &link)).unwrap_or_else(gone)
            })
            .await
            .unwrap_or_else(|_| gone())
        })
    }
}

impl Function {
    /// Calls the function with the JSON object `input` as keyword arguments, in a copy of the caller's context.
    fn run(&self, py: Python<'_>, input: &str, link: &Link) -> Result<String, String> {
        let call = || -> PyResult<Bound<'_, PyAny>> {
            let kwargs = from_json(py, input)?;
            let kwargs = kwargs.cast::<PyDict>()?;
            match link.context(py) {
                Some(context) => {
                    let own = context.bind(py).call_method0("copy")?;
                    own.call_method("run", (self.call.bind(py),), Some(kwargs))
                }
                None => self.call.bind(py).call((), Some(kwargs)),
            }
        };
        let value = call().map_err(|e| self.failed(py, &e, link))?;
        if let Ok(text) = value.cast::<PyString>() {
            return Ok(text.to_string_lossy().into_owned());
        }
        // Text that is not Unicode (a lone surrogate, as in some file names) is replaced, here as above.
        to_json(&value)
            .map(|text| text.to_string_lossy().into_owned())
            .map_err(|e| format!("the tool's result is not JSON: {}", e.value(py)))
    }

    /// What the model reads about an exception; the traceback goes to the `sarathi` logger.
    fn failed(&self, py: Python<'_>, error: &PyErr, link: &Link) -> String {
        if error.is_instance_of::<ToolError>(py) {
            return error.value(py).to_string();
        }
        if error.is_instance_of::<PyKeyboardInterrupt>(py)
            || error.is_instance_of::<PySystemExit>(py)
        {
            link.interrupt();
        }
        // The model still gets its answer if the author's logging fails.
        if let Err(logging) = self.log(py, error) {
            logging.write_unraisable(py, None);
        }
        let class = error.get_type(py);
        let class = class
            .name()
            .map_or_else(|_| "Error".into(), |n| n.to_string());
        let mut text = format!("{class}: {}", error.value(py));
        if let Some((end, _)) = text.char_indices().nth(MAX_ERROR) {
            text.truncate(end);
            text.push_str("...");
        }
        text
    }

    fn log(&self, py: Python<'_>, error: &PyErr) -> PyResult<()> {
        let logger = py
            .import("logging")?
            .call_method1("getLogger", ("sarathi",))?;
        let options = PyDict::new(py);
        options.set_item("exc_info", error.value(py))?;
        logger.call_method(
            "error",
            ("tool %s failed", self.spec.name.as_str()),
            Some(&options),
        )?;
        Ok(())
    }
}

/// The value of a JSON text.
pub(crate) fn from_json<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("json")?.call_method1("loads", (text,))
}

fn to_json<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyString>> {
    let py = value.py();
    let options = PyDict::new(py);
    options.set_item("ensure_ascii", false)?;
    options.set_item("allow_nan", false)?;
    let text = py
        .import("json")?
        .call_method("dumps", (value,), Some(&options))?;
    Ok(text.cast_into::<PyString>()?)
}

/// A Python value as a JSON value.
pub(crate) fn to_value(value: &Bound<'_, PyAny>) -> PyResult<Value> {
    let text: String = to_json(value)?.extract()?;
    serde_json::from_str(&text).map_err(|e| PyValueError::new_err(e.to_string()))
}
