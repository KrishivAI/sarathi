// SPDX-License-Identifier: Apache-2.0
//! A tool's description and parameters, read from a Python function.

use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple, PyType};
use sarathi_binding::schema::{Kind, Param, Params};
use serde_json::{Value, json};

use crate::errors::SchemaError;
use crate::shape::Shape;
use crate::tool::to_value;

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

/// The parameters of `function`, from its signature and type hints, and how its keyword arguments are made.
pub(crate) fn params(function: &Bound<'_, PyAny>, tool: &str) -> PyResult<(Params, Shape)> {
    let mut reader = Reader {
        tool,
        open: Vec::new(),
    };
    let (params, shapes) = reader.signature(function, "")?;
    Ok((params, Shape::object(None, shapes)))
}

type Fields = (Vec<Param>, Vec<(String, Shape)>);
type Read = (Params, Vec<(String, Shape)>);

/// Reads the type hints of one tool.
struct Reader<'a, 'py> {
    tool: &'a str,
    /// The classes being read, to find one that contains itself.
    open: Vec<Bound<'py, PyAny>>,
}

impl<'py> Reader<'_, 'py> {
    fn fail(&self, what: &str) -> PyErr {
        SchemaError::new_err(format!("tool `{}`: {what}", self.tool))
    }

    fn hints(&self, of: &Bound<'py, PyAny>, at: &str) -> PyResult<Bound<'py, PyAny>> {
        let options = PyDict::new(of.py());
        options.set_item("include_extras", true)?;
        of.py()
            .import("typing")?
            .call_method("get_type_hints", (of,), Some(&options))
            .map_err(|e| self.fail(&format!("{}type hints cannot be read: {e}", whose(at))))
    }

    /// The parameters of a function, or of the class at `at`.
    fn signature(&mut self, of: &Bound<'py, PyAny>, at: &str) -> PyResult<Read> {
        let inspect = of.py().import("inspect")?;
        let signature = inspect
            .call_method1("signature", (of,))
            .map_err(|e| self.fail(&format!("{}signature cannot be read: {e}", whose(at))))?;
        let hints = self.hints(of, at)?;
        let class = inspect.getattr("Parameter")?;
        let empty = class.getattr("empty")?;
        let mut fields = Fields::default();
        for parameter in signature
            .getattr("parameters")?
            .call_method0("values")?
            .try_iter()?
        {
            let parameter = parameter?;
            let name: String = parameter.getattr("name")?.extract()?;
            let path = inside(at, &name);
            let kind = parameter.getattr("kind")?;
            for (refused, what) in [
                ("VAR_POSITIONAL", "`*` parameters are"),
                ("VAR_KEYWORD", "`**` parameters are"),
                ("POSITIONAL_ONLY", "a positional-only parameter is"),
            ] {
                if kind.eq(class.getattr(refused)?)? {
                    return Err(self.fail(&format!("parameter `{path}`: {what} not supported")));
                }
            }
            let hint = hints
                .get_item(&name)
                .map_err(|_| self.fail(&format!("parameter `{path}` has no type hint")))?;
            let required = parameter.getattr("default")?.is(&empty);
            self.field(&mut fields, name, &hint, &path, required)?;
        }
        self.closed(fields)
    }

    /// The keys of the `TypedDict` at `at`.
    fn keys(&mut self, class: &Bound<'py, PyAny>, at: &str) -> PyResult<Read> {
        let hints = self.hints(class, at)?.cast_into::<PyDict>()?;
        let required = class.getattr("__required_keys__")?;
        let mut fields = Fields::default();
        for (name, hint) in hints {
            let required = required.contains(&name)?;
            let name: String = name.extract()?;
            let path = inside(at, &name);
            self.field(&mut fields, name, &hint, &path, required)?;
        }
        self.closed(fields)
    }

    fn closed(&self, (params, shapes): Fields) -> PyResult<Read> {
        let params = Params::new(params).map_err(|e| self.fail(&e.to_string()))?;
        Ok((params, shapes))
    }

    fn field(
        &mut self,
        (params, shapes): &mut Fields,
        name: String,
        hint: &Bound<'py, PyAny>,
        path: &str,
        required: bool,
    ) -> PyResult<()> {
        let hint = bare(hint)?;
        let (kind, shape) = self.kind(&hint.of, path)?;
        shapes.push((name.clone(), shape));
        params.push(Param {
            name,
            kind,
            description: hint.text,
            required: hint.required.unwrap_or(required),
        });
        Ok(())
    }

    /// The kind of a type hint, and how its values are made.
    fn kind(&mut self, hint: &Bound<'py, PyAny>, at: &str) -> PyResult<(Kind, Shape)> {
        let py = hint.py();
        let hint = &bare(hint)?.of;
        if let Some(kind) = simple(hint) {
            return Ok((kind, Shape::Plain));
        }
        let typing = py.import("typing")?;
        let (origin, args) = parts(hint)?;
        if origin.is(py.get_type::<PyList>()) && args.len() == 1 {
            let (kind, shape) = self.kind(&args.get_item(0)?, at)?;
            return Ok((Kind::List(Box::new(kind)), Shape::list(shape)));
        }
        if origin.is(py.get_type::<PyDict>())
            && args.len() == 2
            && args.get_item(0)?.is(py.get_type::<PyString>())
        {
            let (kind, shape) = self.kind(&args.get_item(1)?, at)?;
            return Ok((Kind::Dict(Box::new(kind)), Shape::dict(shape)));
        }
        let union = py.import("types")?.getattr("UnionType")?;
        if origin.is(&typing.getattr("Union")?) || origin.is(&union) {
            let read = args.iter().map(|a| self.kind(&a, at));
            let read = read.collect::<PyResult<Vec<_>>>()?;
            let kinds = read.iter().map(|(kind, _)| kind.clone()).collect();
            return Ok((Kind::OneOf(kinds), Shape::one_of(read)));
        }
        if origin.is(&typing.getattr("Literal")?) {
            let values: Option<Vec<_>> = args.iter().map(|a| literal(&a)).collect();
            if let Some(values) = values {
                return Ok((Kind::Literal(values), Shape::Plain));
            }
        }
        if hint.is_instance_of::<PyType>()
            && let Some(read) = self.class(hint, at)?
        {
            return Ok(read);
        }
        let shown = hint.repr().map(|r| r.to_string()).unwrap_or_default();
        Err(self.fail(&format!(
            "parameter `{at}`: the type {shown} is not supported; pass `schema=` to describe it yourself"
        )))
    }

    /// The kind of a class, or `None` if it is not supported.
    fn class(&mut self, class: &Bound<'py, PyAny>, at: &str) -> PyResult<Option<(Kind, Shape)>> {
        let py = class.py();
        let datetime = py.import("datetime")?;
        for (name, kind) in [("date", Kind::Date), ("datetime", Kind::DateTime)] {
            if class.is(&datetime.getattr(name)?) {
                let shape = Shape::Parse {
                    class: class.clone().unbind(),
                    method: "fromisoformat",
                    json: false,
                };
                return Ok(Some((kind, shape)));
            }
        }
        if class
            .cast::<PyType>()?
            .is_subclass(&py.import("enum")?.getattr("Enum")?)?
        {
            let mut values = Vec::new();
            for member in class.try_iter()? {
                match literal(&member?.getattr("value")?) {
                    Some(value) => values.push(value),
                    None => return Ok(None),
                }
            }
            let shape = Shape::Call(class.clone().unbind());
            return Ok((!values.is_empty()).then_some((Kind::Literal(values), shape)));
        }
        // A Pydantic model, known by its methods so that Pydantic is not imported.
        if class.hasattr("model_json_schema")? && class.hasattr("model_validate_json")? {
            let schema = class
                .call_method0("model_json_schema")
                .and_then(|s| to_value(&s))
                .map_err(|e| {
                    self.fail(&format!("parameter `{at}`: its model gives no schema: {e}"))
                })?;
            let shape = Shape::Parse {
                class: class.clone().unbind(),
                method: "model_validate_json",
                json: true,
            };
            return Ok(Some((Kind::Given(schema), shape)));
        }

        let is_dict = class.hasattr("__required_keys__")?;
        let is_data = || {
            py.import("dataclasses")?
                .call_method1("is_dataclass", (class,))?
                .is_truthy()
        };
        if !is_dict && !is_data()? {
            return Ok(None);
        }
        if self.open.iter().any(|c| c.is(class)) {
            return Err(self.fail(&format!(
                "parameter `{at}`: a type that contains itself is not supported; pass `schema=` to describe it yourself"
            )));
        }
        self.open.push(class.clone());
        let (params, shapes) = if is_dict {
            self.keys(class, at)?
        } else {
            self.signature(class, at)?
        };
        self.open.pop();
        let make = (!is_dict).then(|| class.clone().unbind());
        Ok(Some((Kind::Object(params), Shape::object(make, shapes))))
    }
}

fn whose(at: &str) -> String {
    match at {
        "" => "its ".to_owned(),
        at => format!("parameter `{at}`: its "),
    }
}

fn inside(at: &str, name: &str) -> String {
    match at {
        "" => name.to_owned(),
        at => format!("{at}.{name}"),
    }
}

/// A type hint without what is wrapped around the type.
struct Bare<'py> {
    of: Bound<'py, PyAny>,
    /// The first text of `Annotated[T, ...]`.
    text: Option<String>,
    /// What `Required[T]` or `NotRequired[T]` says.
    required: Option<bool>,
}

fn bare<'py>(hint: &Bound<'py, PyAny>) -> PyResult<Bare<'py>> {
    let typing = hint.py().import("typing")?;
    let mut bare = Bare {
        of: hint.clone(),
        text: None,
        required: None,
    };
    loop {
        let (origin, args) = parts(&bare.of)?;
        // `ReadOnly` is new in 3.13.
        let is =
            |name: &str| Ok::<_, PyErr>(typing.getattr_opt(name)?.is_some_and(|w| origin.is(&w)));
        if is("Annotated")? {
            let text = args.iter().skip(1).find_map(|a| a.extract::<String>().ok());
            bare.text = bare.text.or(text);
        } else if is("Required")? {
            bare.required = Some(true);
        } else if is("NotRequired")? {
            bare.required = Some(false);
        } else if !is("ReadOnly")? {
            return Ok(bare);
        }
        bare.of = args.get_item(0)?;
    }
}

fn parts<'py>(hint: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyTuple>)> {
    let typing = hint.py().import("typing")?;
    let args = typing.call_method1("get_args", (hint,))?;
    Ok((
        typing.call_method1("get_origin", (hint,))?,
        args.cast_into::<PyTuple>()?,
    ))
}

/// The kind of a type that JSON has too.
fn simple(hint: &Bound<'_, PyAny>) -> Option<Kind> {
    let py = hint.py();
    if hint.is_none() || hint.is(py.None().bind(py).get_type()) {
        return Some(Kind::Null);
    }
    let types = [
        (py.get_type::<PyString>(), Kind::Str),
        (py.get_type::<PyInt>(), Kind::Int),
        (py.get_type::<PyFloat>(), Kind::Float),
        (py.get_type::<PyBool>(), Kind::Bool),
    ];
    let found = types.into_iter().find(|(class, _)| hint.is(class));
    found.map(|(_, kind)| kind)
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
