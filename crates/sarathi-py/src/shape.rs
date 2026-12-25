// SPDX-License-Identifier: Apache-2.0
//! The Python values a function asked for, made from the JSON a model gave.

use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use sarathi_binding::rules::cut;
use sarathi_binding::schema::Kind;
use serde_json::Value;

use crate::errors::ToolError;
use crate::tool::from_json;

/// How a value is made. Its JSON has passed the check of the [`Kind`] it was read with.
pub(crate) enum Shape {
    /// As `json.loads` gives it.
    Plain,
    /// `class(value)`, for an `Enum`.
    Call(Py<PyAny>),
    /// `class.method(text)`: `fromisoformat` takes the string, `model_validate_json` the JSON.
    Parse {
        class: Py<PyAny>,
        method: &'static str,
        json: bool,
    },
    List(Box<Shape>),
    Dict(Box<Shape>),
    /// The first that fits and can be made.
    OneOf(Vec<(Kind, Shape)>),
    /// `class(**fields)`, or a `dict` without a class.
    Object {
        class: Option<Py<PyAny>>,
        fields: Vec<(String, Shape)>,
    },
}

impl Shape {
    pub(crate) fn list(item: Self) -> Self {
        match item {
            Shape::Plain => Shape::Plain,
            item => Shape::List(Box::new(item)),
        }
    }

    pub(crate) fn dict(value: Self) -> Self {
        match value {
            Shape::Plain => Shape::Plain,
            value => Shape::Dict(Box::new(value)),
        }
    }

    pub(crate) fn one_of(shapes: Vec<(Kind, Self)>) -> Self {
        if shapes.iter().all(|(_, s)| s.is_plain()) {
            return Shape::Plain;
        }
        Shape::OneOf(shapes)
    }

    pub(crate) fn object(class: Option<Py<PyAny>>, fields: Vec<(String, Self)>) -> Self {
        if class.is_none() && fields.iter().all(|(_, s)| s.is_plain()) {
            return Shape::Plain;
        }
        Shape::Object { class, fields }
    }

    fn is_plain(&self) -> bool {
        matches!(self, Shape::Plain)
    }

    /// The value for `value`, which the model reads about as `at`.
    ///
    /// # Errors
    /// `ToolError` with what the model should read when the class refuses the value.
    pub(crate) fn make<'py>(
        &self,
        py: Python<'py>,
        value: &Value,
        at: &str,
    ) -> PyResult<Bound<'py, PyAny>> {
        let inside = |name: &str| match at {
            "" => name.to_owned(),
            at => format!("{at}.{name}"),
        };
        match (self, value) {
            (Shape::Call(class), _) => class
                .bind(py)
                .call1((from_json(py, &value.to_string())?,))
                .map_err(|e| refused(py, e, at)),
            (
                Shape::Parse {
                    class,
                    method,
                    json,
                },
                _,
            ) => {
                let text = match value {
                    Value::String(text) if !json => text.clone(),
                    value => value.to_string(),
                };
                class
                    .bind(py)
                    .call_method1(*method, (text,))
                    .map_err(|e| refused(py, e, at))
            }
            (Shape::List(item), Value::Array(items)) => {
                let list = PyList::empty(py);
                for (n, value) in items.iter().enumerate() {
                    list.append(item.make(py, value, &format!("{at}[{n}]"))?)?;
                }
                Ok(list.into_any())
            }
            (Shape::Dict(shape), Value::Object(given)) => {
                let dict = PyDict::new(py);
                for (name, value) in given {
                    dict.set_item(name, shape.make(py, value, &inside(name))?)?;
                }
                Ok(dict.into_any())
            }
            (Shape::OneOf(shapes), _) => {
                let mut first = None;
                // Read again: the value has the form of the first type, whose class may refuse it.
                for (kind, shape) in shapes {
                    let Some(value) = kind.reads(value) else {
                        continue;
                    };
                    match shape.make(py, &value, at) {
                        Err(e) if e.is_instance_of::<ToolError>(py) => {
                            first.get_or_insert(e);
                        }
                        made => return made,
                    }
                }
                Err(first.unwrap_or_else(|| ToolError::new_err(format!("`{at}` does not fit"))))
            }
            (Shape::Object { class, fields }, Value::Object(given)) => {
                let dict = PyDict::new(py);
                for (name, value) in given {
                    let shape = fields.iter().find(|(n, _)| n == name).map(|(_, s)| s);
                    let made = shape
                        .unwrap_or(&Shape::Plain)
                        .make(py, value, &inside(name))?;
                    dict.set_item(name, made)?;
                }
                match class {
                    Some(class) => class
                        .bind(py)
                        .call((), Some(&dict))
                        .map_err(|e| refused(py, e, at)),
                    None => Ok(dict.into_any()),
                }
            }
            // The check has refused a list or object shape with other JSON.
            _ => from_json(py, &value.to_string()),
        }
    }
}

/// What the model reads when a class refuses a value; an exit or Ctrl-C stays what it is.
fn refused(py: Python<'_>, error: PyErr, at: &str) -> PyErr {
    if !error.is_instance_of::<PyException>(py) {
        return error;
    }
    let text = cut(error.value(py).to_string());
    ToolError::new_err(format!("`{at}`: {text}"))
}
