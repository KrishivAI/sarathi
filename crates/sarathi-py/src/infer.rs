// SPDX-License-Identifier: Apache-2.0
//! A tool's description and parameters, read from a Python function.

use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};
use sarathi_binding::schema::{Kind, Param, Params};
use serde_json::{Value, json};

use crate::errors::SchemaError;

/// The first paragraph of the docstring, on one line.
pub(crate) fn description(function: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
    let doc = function
        .py()
        .import("inspect")?
        .call_method1("getdoc", (function,))?;
    let doc: Option<String> = doc.extract()?;
    let first = doc.as_deref().and_then(|d| d.trim().split("\n\n").next());
    let line = first.map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "));
    Ok(line.filter(|l| !l.is_empty()))
}

/// Whether a call of `function` gives a coroutine; `None` for generators, whose call does not give the result.
pub(crate) fn is_async(function: &Bound<'_, PyAny>) -> PyResult<Option<bool>> {
    let inspect = function.py().import("inspect")?;
    // An object with `async def __call__` is not a coroutine function itself.
    let method = function.get_type().getattr("__call__")?;
    let any = |test: &str| -> PyResult<bool> {
        Ok(inspect.call_method1(test, (function,))?.is_truthy()?
            || inspect.call_method1(test, (&method,))?.is_truthy()?)
    };
    if any("isgeneratorfunction")? || any("isasyncgenfunction")? {
        return Ok(None);
    }
    any("iscoroutinefunction").map(Some)
}

/// The parameters of `function`, from its signature and type hints.
pub(crate) fn params(function: &Bound<'_, PyAny>, tool: &str) -> PyResult<Params> {
    let py = function.py();
    let fail = |what: String| SchemaError::new_err(format!("tool `{tool}`: {what}"));
    let inspect = py.import("inspect")?;
    let signature = inspect
        .call_method1("signature", (function,))
        .map_err(|e| fail(format!("its signature cannot be read: {e}")))?;
    let options = PyDict::new(py);
    options.set_item("include_extras", true)?;
    let hints = py
        .import("typing")?
        .call_method("get_type_hints", (function,), Some(&options))
        .map_err(|e| fail(format!("its type hints cannot be read: {e}")))?;

    let class = inspect.getattr("Parameter")?;
    let empty = class.getattr("empty")?;
    let mut params = Vec::new();
    for parameter in signature
        .getattr("parameters")?
        .call_method0("values")?
        .try_iter()?
    {
        let parameter = parameter?;
        let name: String = parameter.getattr("name")?.extract()?;
        let kind = parameter.getattr("kind")?;
        for (refused, what) in [
            ("VAR_POSITIONAL", "`*` parameters are"),
            ("VAR_KEYWORD", "`**` parameters are"),
            ("POSITIONAL_ONLY", "a positional-only parameter is"),
        ] {
            if kind.eq(class.getattr(refused)?)? {
                return Err(fail(format!("parameter `{name}`: {what} not supported")));
            }
        }
        let hint = hints
            .get_item(&name)
            .map_err(|_| fail(format!("parameter `{name}` has no type hint")))?;
        let (hint, description) = annotated(&hint)?;
        let kind = kind_of(&hint)?.ok_or_else(|| {
            let shown = hint.repr().map(|r| r.to_string()).unwrap_or_default();
            fail(format!(
                "parameter `{name}`: the type {shown} is not supported; pass `schema=` to describe it yourself"
            ))
        })?;
        params.push(Param {
            name,
            kind,
            description,
            required: parameter.getattr("default")?.is(&empty),
        });
    }
    Params::new(params).map_err(|e| fail(e.to_string()))
}

/// The type inside `Annotated[T, ...]` and its first text, or the hint itself.
fn annotated<'py>(hint: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyAny>, Option<String>)> {
    let (origin, args) = parts(hint)?;
    if !origin.is(&hint.py().import("typing")?.getattr("Annotated")?) {
        return Ok((hint.clone(), None));
    }
    let text = args.iter().skip(1).find_map(|a| a.extract::<String>().ok());
    Ok((args.get_item(0)?, text))
}

fn parts<'py>(hint: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyTuple>)> {
    let typing = hint.py().import("typing")?;
    let args = typing.call_method1("get_args", (hint,))?;
    Ok((
        typing.call_method1("get_origin", (hint,))?,
        args.cast_into::<PyTuple>()?,
    ))
}

/// The kind of a type hint, or `None` if it is not supported.
fn kind_of(hint: &Bound<'_, PyAny>) -> PyResult<Option<Kind>> {
    let py = hint.py();
    let (hint, _) = annotated(hint)?;
    let simple = [
        (py.get_type::<PyString>(), Kind::Str),
        (py.get_type::<PyInt>(), Kind::Int),
        (py.get_type::<PyFloat>(), Kind::Float),
        (py.get_type::<PyBool>(), Kind::Bool),
        (py.None().bind(py).get_type(), Kind::Null),
    ];
    if hint.is_none() {
        return Ok(Some(Kind::Null));
    }
    if let Some((_, kind)) = simple.into_iter().find(|(class, _)| hint.is(class)) {
        return Ok(Some(kind));
    }

    let typing = py.import("typing")?;
    let (origin, args) = parts(&hint)?;
    if origin.is(py.get_type::<PyList>()) && args.len() == 1 {
        let item = kind_of(&args.get_item(0)?)?;
        return Ok(item.map(|k| Kind::List(Box::new(k))));
    }
    if origin.is(py.get_type::<PyDict>()) && args.len() == 2 {
        if !args.get_item(0)?.is(py.get_type::<PyString>()) {
            return Ok(None);
        }
        let value = kind_of(&args.get_item(1)?)?;
        return Ok(value.map(|k| Kind::Dict(Box::new(k))));
    }
    let union = py.import("types")?.getattr("UnionType")?;
    if origin.is(&typing.getattr("Union")?) || origin.is(&union) {
        let kinds: Option<Vec<_>> = args.iter().map(|a| kind_of(&a)).collect::<PyResult<_>>()?;
        return Ok(kinds.map(Kind::OneOf));
    }
    if origin.is(&typing.getattr("Literal")?) {
        let values: Option<Vec<_>> = args.iter().map(|a| literal(&a)).collect();
        return Ok(values.map(Kind::Literal));
    }
    Ok(None)
}

fn literal(value: &Bound<'_, PyAny>) -> Option<Value> {
    if value.is_none() {
        Some(Value::Null)
    } else if let Ok(flag) = value.cast_exact::<PyBool>() {
        Some(json!(flag.is_true()))
    } else if value.is_exact_instance_of::<PyInt>() {
        value.extract::<i64>().ok().map(|n| json!(n))
    } else if value.is_exact_instance_of::<PyString>() {
        value.extract::<String>().ok().map(Value::String)
    } else {
        None
    }
}
