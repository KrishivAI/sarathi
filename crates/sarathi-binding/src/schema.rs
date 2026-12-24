// SPDX-License-Identifier: Apache-2.0
//! A tool's parameters, as a binding reads them from a function's signature.
//!
//! The same [`Params`] gives the JSON Schema the model sees and reads the arguments before the function is called, so
//! the two cannot disagree. One limit: a whole number beyond 64 bits fits the schema and is refused.

use std::collections::HashSet;

use serde_json::{Map, Value, json};

/// The type of a parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A string.
    Str,
    /// A whole number of at most 64 bits. `2.0` is one, as in JSON Schema, and is read as `2`.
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
    /// Any of these. A value is read as the first one it fits.
    OneOf(Vec<Kind>),
    /// One of these values. Numbers are compared by value: `1.0` is `1`, and is read as the one listed.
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
            // `anyOf` and `enum` may not be empty: a type without values is the schema nothing fits.
            Kind::OneOf(kinds) if kinds.is_empty() => json!({"not": {}}),
            Kind::Literal(values) if values.is_empty() => json!({"not": {}}),
            Kind::OneOf(kinds) => {
                json!({"anyOf": kinds.iter().map(Kind::schema).collect::<Vec<_>>()})
            }
            Kind::Literal(values) => json!({"enum": values}),
        }
    }

    /// `value` as this type, or what is wrong with it.
    fn read(&self, value: &Value, at: &str) -> Result<Value, ArgumentError> {
        let read = match self {
            Kind::Str => value.is_string().then(|| value.clone()),
            Kind::Int => whole(value),
            Kind::Float => value.is_number().then(|| value.clone()),
            Kind::Bool => value.is_boolean().then(|| value.clone()),
            Kind::Null => value.is_null().then(|| value.clone()),
            Kind::Literal(values) => values.iter().find(|v| same(v, value)).cloned(),
            Kind::OneOf(kinds) => kinds.iter().find_map(|k| k.read(value, at).ok()),
            Kind::List(item) => match value.as_array() {
                Some(items) => {
                    let items = items.iter().enumerate();
                    let items = items.map(|(n, v)| item.read(v, &format!("{at}[{n}]")));
                    Some(Value::Array(items.collect::<Result<_, _>>()?))
                }
                None => None,
            },
            Kind::Dict(kind) => match value.as_object() {
                Some(fields) => {
                    let fields = fields.iter().map(|(name, v)| {
                        let v = kind.read(v, &format!("{at}.{name}"))?;
                        Ok((name.clone(), v))
                    });
                    Some(Value::Object(fields.collect::<Result<_, _>>()?))
                }
                None => None,
            },
        };
        read.ok_or_else(|| ArgumentError(format!("`{at}` must be {}", self.name())))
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
    let names: Vec<_> = names.collect();
    if names.is_empty() {
        return "left out: its type has no values".to_owned();
    }
    names.join(" or ")
}

/// The whole number `value` is, without a fraction part in its form. `None` if it is no whole number of 64 bits.
fn whole(value: &Value) -> Option<Value> {
    if value.is_i64() || value.is_u64() {
        return Some(value.clone());
    }
    let float = value.as_f64().filter(|f| f.fract() == 0.0)?;
    // With a precision a float prints its exact value. Without one, the digits after the shortest that name it are 0.
    let digits = format!("{float:.0}");
    let signed = digits.parse::<i64>().map(Value::from);
    signed
        .or_else(|_| digits.parse::<u64>().map(Value::from))
        .ok()
}

/// Whether two values are equal in JSON Schema's sense: `1` and `1.0` are.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => match (whole(a), whole(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        },
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            let equal = |(name, v): (&String, &Value)| b.get(name).is_some_and(|w| same(v, w));
            a.len() == b.len() && a.iter().all(equal)
        }
        _ => a == b,
    }
}

/// The arguments of a call do not fit the tool's parameters. The text names the argument, in words the model can act
/// on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ArgumentError(String);

/// Two parameters of a tool have this name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("two parameters are named `{0}`")]
pub struct DuplicateParam(String);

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

/// A tool's parameters, in order, each with a name of its own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params(Vec<Param>);

impl Params {
    /// The parameters of a tool.
    ///
    /// # Errors
    /// [`DuplicateParam`].
    pub fn new(params: Vec<Param>) -> Result<Self, DuplicateParam> {
        let mut names = HashSet::new();
        if let Some(twice) = params.iter().find(|p| !names.insert(p.name.as_str())) {
            return Err(DuplicateParam(twice.name.clone()));
        }
        Ok(Self(params))
    }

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

    /// Reads the arguments a model gave: what the function gets, with each number in the form its type has.
    ///
    /// # Errors
    /// [`ArgumentError`].
    pub fn read(&self, input: &Value) -> Result<Value, ArgumentError> {
        let Some(given) = input.as_object() else {
            return Err(ArgumentError("the arguments must be an object".to_owned()));
        };
        if let Some(name) = given.keys().find(|n| self.0.iter().all(|p| p.name != **n)) {
            return Err(ArgumentError(format!("there is no argument `{name}`")));
        }
        let mut read = Map::new();
        for param in &self.0 {
            if let Some(value) = given.get(&param.name) {
                read.insert(param.name.clone(), param.kind.read(value, &param.name)?);
            } else if param.required {
                let missing = format!("the argument `{}` is missing", param.name);
                return Err(ArgumentError(missing));
            }
        }
        Ok(Value::Object(read))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(name: &str, kind: Kind, required: bool) -> Param {
        Param {
            name: name.to_owned(),
            kind,
            description: None,
            required,
        }
    }

    fn params() -> Params {
        Params::new(vec![
            Param {
                description: Some("The path.".to_owned()),
                ..param("path", Kind::Str, true)
            },
            param("lines", Kind::List(Box::new(Kind::Int)), false),
            param("rate", Kind::OneOf(vec![Kind::Float, Kind::Null]), false),
            param("how", Kind::Literal(vec![json!("a"), json!("b")]), false),
            param("tags", Kind::Dict(Box::new(Kind::Bool)), false),
        ])
        .unwrap()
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
            assert_eq!(params().read(&ok), Ok(ok));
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
                json!({"path": "p", "lines": [1, 2.5]}),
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
            assert_eq!(params().read(&bad), Err(ArgumentError(says.to_owned())));
        }
    }

    #[test]
    fn a_whole_number_is_read_in_any_form() {
        let read = |v: Value| Kind::Int.read(&v, "n").ok().map(|v| v.to_string());
        for (given, is) in [
            (json!(2.0), "2"),
            (json!(-3.0), "-3"),
            (json!(-0.0), "0"),
            (json!(1e19), "10000000000000000000"),
            (json!(2f64.powi(60)), "1152921504606846976"),
            (json!(-(2f64.powi(63))), "-9223372036854775808"),
            (json!(2f64.powi(63)), "9223372036854775808"),
            (json!(u64::MAX), "18446744073709551615"),
        ] {
            assert_eq!(read(given).as_deref(), Some(is));
        }
        for no in [
            json!(0.5),
            json!(2f64.powi(64)),
            json!(1e20),
            json!("1"),
            json!(true),
        ] {
            assert_eq!(read(no), None);
        }
        let lines = params().read(&json!({"path": "p", "lines": [1.0]}));
        assert_eq!(lines.unwrap().to_string(), r#"{"lines":[1],"path":"p"}"#);
    }

    #[test]
    fn a_literal_is_compared_by_value_and_read_as_listed() {
        let listed = Kind::Literal(vec![json!(1), json!({"a": [2.0]}), json!(0.5)]);
        let read = |v: Value| listed.read(&v, "x").ok().map(|v| v.to_string());
        assert_eq!(read(json!(1.0)).as_deref(), Some("1"));
        assert_eq!(read(json!({"a": [2]})).as_deref(), Some(r#"{"a":[2.0]}"#));
        assert_eq!(read(json!(0.5)).as_deref(), Some("0.5"));
        let large = Kind::Literal(vec![json!(1_u64 << 60)]);
        assert!(large.read(&json!(2f64.powi(60)), "x").is_ok());
        assert!(
            large
                .read(&json!(1_152_921_504_606_847_000_u64), "x")
                .is_err()
        );
        for no in [
            json!(true),
            json!("1"),
            json!({"a": [2, 2]}),
            json!({}),
            json!(1.5),
        ] {
            assert_eq!(read(no), None);
        }
    }

    #[test]
    fn a_type_without_values_fits_nothing() {
        for none in [Kind::OneOf(vec![]), Kind::Literal(vec![])] {
            assert_eq!(none.schema(), json!({"not": {}}));
            let error = none.read(&json!(null), "x").unwrap_err();
            assert_eq!(
                error.to_string(),
                "`x` must be left out: its type has no values"
            );
        }
    }

    #[test]
    fn two_parameters_of_one_name_are_refused() {
        let twice = vec![param("a", Kind::Str, true), param("a", Kind::Int, false)];
        assert_eq!(Params::new(twice), Err(DuplicateParam("a".to_owned())));
    }
}
