// SPDX-License-Identifier: Apache-2.0
//! A tool's parameters, as a binding reads them from a function's signature.
//!
//! The same [`Params`] gives the JSON Schema the model sees and the check its arguments pass before the function is
//! called, so the two cannot disagree.

use serde_json::{Map, Value, json};

/// The type of a parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A string.
    Str,
    /// A whole number. `2.0` is refused: a function that asked for a whole number should not get a float.
    Int,
    /// Any number.
    Float,
    /// `true` or `false`.
    Bool,
    /// `null`.
    Null,
    /// A list of one type.
    List(Box<Kind>),
    /// An object whose values are of one type.
    Dict(Box<Kind>),
    /// Any of these.
    OneOf(Vec<Kind>),
    /// One of these values.
    Literal(Vec<Value>),
}

impl Kind {
    /// The JSON Schema of the type.
    pub fn schema(&self) -> Value {
        match self {
            Kind::Str => json!({"type": "string"}),
            Kind::Int => json!({"type": "integer"}),
            Kind::Float => json!({"type": "number"}),
            Kind::Bool => json!({"type": "boolean"}),
            Kind::Null => json!({"type": "null"}),
            Kind::List(item) => json!({"type": "array", "items": item.schema()}),
            Kind::Dict(value) => {
                json!({"type": "object", "additionalProperties": value.schema()})
            }
            Kind::OneOf(kinds) => {
                json!({"anyOf": kinds.iter().map(Kind::schema).collect::<Vec<_>>()})
            }
            Kind::Literal(values) => json!({"enum": values}),
        }
    }

    fn check(&self, value: &Value, at: &str) -> Result<(), String> {
        let fits = match self {
            Kind::Str => value.is_string(),
            Kind::Int => value.is_i64() || value.is_u64(),
            Kind::Float => value.is_number(),
            Kind::Bool => value.is_boolean(),
            Kind::Null => value.is_null(),
            Kind::Literal(values) => values.contains(value),
            Kind::OneOf(kinds) => kinds.iter().any(|k| k.check(value, at).is_ok()),
            Kind::List(item) => {
                if let Some(items) = value.as_array() {
                    for (n, v) in items.iter().enumerate() {
                        item.check(v, &format!("{at}[{n}]"))?;
                    }
                }
                value.is_array()
            }
            Kind::Dict(kind) => {
                if let Some(fields) = value.as_object() {
                    for (name, v) in fields {
                        kind.check(v, &format!("{at}.{name}"))?;
                    }
                }
                value.is_object()
            }
        };
        if fits {
            Ok(())
        } else {
            Err(format!("`{at}` must be {}", self.name()))
        }
    }

    fn name(&self) -> String {
        match self {
            Kind::Str => "a string".to_owned(),
            Kind::Int => "a whole number".to_owned(),
            Kind::Float => "a number".to_owned(),
            Kind::Bool => "true or false".to_owned(),
            Kind::Null => "null".to_owned(),
            Kind::List(_) => "a list".to_owned(),
            Kind::Dict(_) => "an object".to_owned(),
            Kind::OneOf(kinds) => join(kinds.iter().map(Kind::name)),
            Kind::Literal(values) => join(values.iter().map(Value::to_string)),
        }
    }
}

fn join(names: impl Iterator<Item = String>) -> String {
    names.collect::<Vec<_>>().join(" or ")
}

/// One parameter of a tool.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Its name.
    pub name: String,
    /// Its type.
    pub kind: Kind,
    /// What the model reads about it.
    pub description: Option<String>,
    /// Whether the model must give it.
    pub required: bool,
}

/// A tool's parameters, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params(pub Vec<Param>);

impl Params {
    /// The JSON Schema of the arguments: a closed object.
    pub fn schema(&self) -> Value {
        let mut properties = Map::new();
        for param in &self.0 {
            let mut schema = param.kind.schema();
            if let (Some(text), Some(fields)) = (&param.description, schema.as_object_mut()) {
                fields.insert("description".to_owned(), json!(text));
            }
            properties.insert(param.name.clone(), schema);
        }
        let required: Vec<_> = self
            .0
            .iter()
            .filter(|p| p.required)
            .map(|p| &p.name)
            .collect();
        json!({
            "type": "object", "properties": properties, "required": required,
            "additionalProperties": false,
        })
    }

    /// Checks the arguments a model gave.
    ///
    /// # Errors
    /// What is wrong, naming the argument, in words the model can act on.
    pub fn check(&self, input: &Value) -> Result<(), String> {
        let Some(given) = input.as_object() else {
            return Err("the arguments must be an object".to_owned());
        };
        if let Some(name) = given.keys().find(|n| self.0.iter().all(|p| p.name != **n)) {
            return Err(format!("there is no argument `{name}`"));
        }
        for param in &self.0 {
            match given.get(&param.name) {
                Some(value) => param.kind.check(value, &param.name)?,
                None if param.required => {
                    return Err(format!("the argument `{}` is missing", param.name));
                }
                None => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> Params {
        let param = |name: &str, kind, required| Param {
            name: name.to_owned(),
            kind,
            description: None,
            required,
        };
        Params(vec![
            Param {
                description: Some("The path.".to_owned()),
                ..param("path", Kind::Str, true)
            },
            param("lines", Kind::List(Box::new(Kind::Int)), false),
            param("rate", Kind::OneOf(vec![Kind::Float, Kind::Null]), false),
            param("how", Kind::Literal(vec![json!("a"), json!("b")]), false),
            param("tags", Kind::Dict(Box::new(Kind::Bool)), false),
        ])
    }

    #[test]
    fn the_schema_is_a_closed_object() {
        assert_eq!(
            params().schema(),
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "The path."},
                    "lines": {"type": "array", "items": {"type": "integer"}},
                    "rate": {"anyOf": [{"type": "number"}, {"type": "null"}]},
                    "how": {"enum": ["a", "b"]},
                    "tags": {"type": "object", "additionalProperties": {"type": "boolean"}},
                },
                "required": ["path"],
                "additionalProperties": false,
            })
        );
    }

    #[test]
    fn arguments_that_fit_pass() {
        for ok in [
            json!({"path": "p"}),
            json!({"path": "p", "lines": [1, -2], "rate": 1, "how": "b", "tags": {"x": true}}),
            json!({"path": "p", "rate": null, "lines": []}),
        ] {
            assert_eq!(params().check(&ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn a_wrong_argument_is_named() {
        for (bad, says) in [
            (json!([]), "the arguments must be an object"),
            (json!({}), "the argument `path` is missing"),
            (json!({"path": 1}), "`path` must be a string"),
            (json!({"path": "p", "x": 1}), "there is no argument `x`"),
            (
                json!({"path": "p", "lines": [1, 2.0]}),
                "`lines[1]` must be a whole number",
            ),
            (
                json!({"path": "p", "rate": "1"}),
                "`rate` must be a number or null",
            ),
            (
                json!({"path": "p", "how": "c"}),
                "`how` must be \"a\" or \"b\"",
            ),
            (
                json!({"path": "p", "tags": {"x": 1}}),
                "`tags.x` must be true or false",
            ),
        ] {
            assert_eq!(params().check(&bad), Err(says.to_owned()));
        }
    }
}
