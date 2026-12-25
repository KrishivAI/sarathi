// SPDX-License-Identifier: Apache-2.0
//! The permission callback: `Agent(permissions=...)`.

use std::sync::Arc;

use pyo3::exceptions::asyncio::CancelledError;
use pyo3::exceptions::{PyKeyboardInterrupt, PySystemExit, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyString;
use sarathi::protocol::{Decision, RawJson};
use sarathi::tools::{BoxFuture, StopSignal};
use sarathi_binding::Approver;

use crate::call::{self, Args, Callable, Job, Link, Release};
use crate::infer;
use crate::tool::from_json;

/// The callback as `permissions=` takes it.
pub(crate) fn callable(function: &Bound<'_, PyAny>) -> PyResult<Callable> {
    if !function.is_callable() {
        return Err(PyTypeError::new_err("`permissions` must be a function"));
    }
    let is_async = infer::is_async(function)?.ok_or_else(|| {
        PyTypeError::new_err("`permissions` must return its answer, not yield it")
    })?;
    Ok(Callable {
        function: function.clone().unbind(),
        is_async,
    })
}

/// The callback for one session.
pub(crate) struct Permit {
    pub(crate) callable: Arc<Callable>,
    pub(crate) link: Arc<Link>,
    /// Last, so that it is dropped after the Python objects.
    pub(crate) _release: Release,
}

impl Approver for Permit {
    fn decide<'a>(
        &'a self,
        tool: &'a str,
        input: &'a RawJson,
        stop: StopSignal,
    ) -> BoxFuture<'a, Decision> {
        let question = Question {
            callable: Arc::clone(&self.callable),
            link: Arc::clone(&self.link),
            tool: tool.to_owned(),
            input: input.as_str().to_owned(),
        };
        let answer = call::call(question, Arc::clone(&self.link), stop);
        Box::pin(async move {
            let gone = || deny("the permission callback did not answer");
            answer.await.unwrap_or_else(gone)
        })
    }
}

struct Question {
    callable: Arc<Callable>,
    link: Arc<Link>,
    tool: String,
    input: String,
}

impl Job for Question {
    type Out = Decision;

    fn callable(&self) -> &Callable {
        &self.callable
    }

    fn args<'py>(&self, py: Python<'py>) -> PyResult<Args<'py>> {
        let tool = PyString::new(py, &self.tool).into_any();
        Ok((vec![tool, from_json(py, &self.input)?], None))
    }

    fn done(&self, py: Python<'_>, result: PyResult<Bound<'_, PyAny>>) -> Decision {
        let error = match result.and_then(|answer| decision(&answer)) {
            Ok(decision) => return decision,
            Err(error) => error,
        };
        if error.is_instance_of::<CancelledError>(py) {
            return deny("the permission callback was cancelled");
        }
        if error.is_instance_of::<PyKeyboardInterrupt>(py)
            || error.is_instance_of::<PySystemExit>(py)
        {
            self.link.interrupt();
        }
        call::log(
            py,
            "the permission callback failed for tool %s",
            &self.tool,
            &error,
        );
        deny("the permission callback failed")
    }
}

fn decision(answer: &Bound<'_, PyAny>) -> PyResult<Decision> {
    let text = answer.cast::<PyString>().ok();
    match text.map(|t| t.to_string_lossy()).as_deref() {
        Some("allow") => Ok(Decision::AllowOnce),
        Some("always") => Ok(Decision::AllowAlways),
        Some("deny") => Ok(deny("the user denied it")),
        _ => Err(PyValueError::new_err(format!(
            "the permission callback answered {}, not \"allow\", \"always\" or \"deny\"",
            answer.repr()?
        ))),
    }
}

fn deny(reason: &str) -> Decision {
    Decision::Deny {
        reason: reason.into(),
    }
}
