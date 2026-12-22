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
    /// A string holding a date. The check only sees that it is a string: the language's own parser reads it.
    Date,
    /// A string holding a date and time, read by the language's own parser too.
    DateTime,
    /// A closed object with these fields.
    Object(Params),
    /// A type that brings its own JSON Schema and checks its own values, such as a Pydantic model.
    Given(Value),
}

impl Kind {
    /// The JSON Schema of the type. Definitions a given schema refers to go to `defs`.
    fn schema(&self, defs: &mut Map<String, Value>) -> Value {
        match self {
            Kind::Str => json!({"type": "string"}),
            Kind::Int => json!({"type": "integer"}),
            Kind::Float => json!({"type": "number"}),
            Kind::Bool => json!({"type": "boolean"}),
            Kind::Null => json!({"type": "null"}),
            Kind::List(item) => json!({"type": "array", "items": item.schema(defs)}),
            Kind::Dict(value) => {
                json!({"type": "object", "additionalProperties": value.schema(defs)})
            }
            Kind::OneOf(kinds) => {
                json!({"anyOf": kinds.iter().map(|k| k.schema(defs)).collect::<Vec<_>>()})
            }
            Kind::Literal(values) => json!({"enum": values}),
            Kind::Date => json!({"type": "string", "format": "date"}),
            Kind::DateTime => json!({"type": "string", "format": "date-time"}),
            Kind::Object(fields) => fields.object(defs),
            Kind::Given(schema) => hoist(schema.clone(), defs),
        }
    }

    fn check(&self, value: &Value, at: &str) -> Result<(), String> {
        let fits = match self {
            Kind::Str | Kind::Date | Kind::DateTime => value.is_string(),
            Kind::Given(_) => true,
            Kind::Int => value.is_i64() || value.is_u64(),
            Kind::Float => value.is_number(),
            Kind::Bool => value.is_boolean(),
            Kind::Null => value.is_null(),
            Kind::Literal(values) => values.contains(value),
            Kind::OneOf(kinds) => {
                let fits = kinds.iter().any(|k| k.check(value, at).is_ok());
                // With one candidate for a list or an object, what is wrong inside it says more than "or".
                let mut near = kinds.iter().filter(|k| k.holds(value));
                if let (false, Some(kind), None) = (fits, near.next(), near.next()) {
                    kind.check(value, at)?;
                }
                fits
            }
            Kind::Object(fields) => {
                if let Some(given) = value.as_object() {
                    fields.check_fields(given, Some(at))?;
                }
                value.is_object()
            }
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

    /// Whether `value` passes the check of this type.
    pub fn fits(&self, value: &Value) -> bool {
        self.check(value, "").is_ok()
    }

    /// Whether this is a list or object type and `value` a list or an object to match.
    fn holds(&self, value: &Value) -> bool {
        match self {
            Kind::List(_) => value.is_array(),
            Kind::Dict(_) | Kind::Object(_) => value.is_object(),
            _ => false,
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
            Kind::Dict(_) | Kind::Object(_) => "an object".to_owned(),
            Kind::Date => "a date such as 2026-01-31".to_owned(),
            Kind::DateTime => "a date and time such as 2026-01-31T09:30:00Z".to_owned(),
            Kind::Given(_) => "a value that fits its schema".to_owned(),
            Kind::OneOf(kinds) => join(kinds.iter().map(Kind::name)),
            Kind::Literal(values) => join(values.iter().map(Value::to_string)),
        }
    }
}

/// Moves the `$defs` of `schema` to `defs`, where its references point once it is part of a larger schema.
///
/// Each schema's definitions get a number, so two types of the same name stay apart.
fn hoist(mut schema: Value, defs: &mut Map<String, Value>) -> Value {
    let own = schema.as_object_mut().and_then(|s| s.remove("$defs"));
    if let Some(Value::Object(own)) = own {
        let prefix = format!("{}_", defs.len());
        refer(&mut schema, &prefix);
        for (name, mut def) in own {
            refer(&mut def, &prefix);
            defs.insert(format!("{prefix}{name}"), def);
        }
    }
    schema
}

/// Puts `prefix` before the name in every reference to a definition: a `$ref`, or an entry of a discriminator's mapping.
fn refer(schema: &mut Value, prefix: &str) {
    match schema {
        Value::Object(fields) => fields.iter_mut().for_each(|(_, v)| refer(v, prefix)),
        Value::Array(items) => items.iter_mut().for_each(|v| refer(v, prefix)),
        Value::String(to) => {
            if let Some(name) = to.strip_prefix("#/$defs/") {
                *to = format!("#/$defs/{prefix}{name}");
            }
        }
        _ => {}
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
        let mut defs = Map::new();
        let mut schema = self.object(&mut defs);
        if let (false, Some(fields)) = (defs.is_empty(), schema.as_object_mut()) {
            fields.insert("$defs".to_owned(), Value::Object(defs));
        }
        schema
    }

    fn object(&self, defs: &mut Map<String, Value>) -> Value {
        let mut properties = Map::new();
        for param in &self.0 {
            let mut schema = param.kind.schema(defs);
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
        self.check_fields(given, None)
    }

    /// Checks the fields of the object `at`, or the arguments themselves.
    fn check_fields(&self, given: &Map<String, Value>, at: Option<&str>) -> Result<(), String> {
        if let Some(name) = given.keys().find(|n| self.0.iter().all(|p| p.name != **n)) {
            return Err(match at {
                Some(at) => format!("`{at}` has no field `{name}`"),
                None => format!("there is no argument `{name}`"),
            });
        }
        for param in &self.0 {
            match given.get(&param.name) {
                Some(value) => match at {
                    Some(at) => param.kind.check(value, &format!("{at}.{}", param.name))?,
                    None => param.kind.check(value, &param.name)?,
                },
                None if param.required => {
                    return Err(match at {
                        Some(at) => format!("`{at}.{}` is missing", param.name),
                        None => format!("the argument `{}` is missing", param.name),
                    });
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

    fn one(kind: Kind) -> Params {
        Params(vec![Param {
            name: "p".to_owned(),
            kind,
            description: None,
            required: true,
        }])
    }

    #[test]
    fn an_object_is_checked_field_by_field() {
        let point = Kind::Object(params());
        let maybe = Kind::OneOf(vec![point.clone(), Kind::Null]);
        for kind in [point, maybe] {
            let p = one(kind);
            assert_eq!(p.check(&json!({"p": {"path": "x", "lines": [1]}})), Ok(()));
            for (bad, says) in [
                (json!({}), "`p.path` is missing"),
                (json!({"path": 1}), "`p.path` must be a string"),
                (json!({"path": "x", "z": 1}), "`p` has no field `z`"),
                (
                    json!({"path": "x", "lines": [true]}),
                    "`p.lines[0]` must be a whole number",
                ),
            ] {
                assert_eq!(p.check(&json!({"p": bad})), Err(says.to_owned()));
            }
        }
    }

    #[test]
    fn dates_are_strings_with_a_format() {
        let p = one(Kind::OneOf(vec![Kind::Date, Kind::DateTime]));
        assert_eq!(
            p.schema()["properties"]["p"],
            json!({"anyOf": [
                {"type": "string", "format": "date"}, {"type": "string", "format": "date-time"},
            ]})
        );
        assert_eq!(
            p.check(&json!({"p": 3})),
            Err("`p` must be a date such as 2026-01-31 or a date and time such as 2026-01-31T09:30:00Z".to_owned())
        );
    }

    #[test]
    fn definitions_of_given_schemas_move_to_the_root_and_stay_apart() {
        let given = |kind: &str| {
            Kind::Given(json!({
                "type": "object",
                "properties": {"a": {"$ref": "#/$defs/A"}},
                "$defs": {"A": {"type": kind}, "B": {"items": [{"$ref": "#/$defs/A"}]}},
            }))
        };
        let inner = one(Kind::List(Box::new(given("integer"))));
        let p = one(Kind::OneOf(vec![given("string"), Kind::Object(inner)]));
        let schema = p.schema();
        assert_eq!(
            schema["$defs"],
            json!({
                "0_A": {"type": "string"}, "0_B": {"items": [{"$ref": "#/$defs/0_A"}]},
                "2_A": {"type": "integer"}, "2_B": {"items": [{"$ref": "#/$defs/2_A"}]},
            })
        );
        let any = &schema["properties"]["p"]["anyOf"];
        assert_eq!(any[0]["properties"]["a"]["$ref"], "#/$defs/0_A");
        let list = &any[1]["properties"]["p"];
        assert_eq!(list["items"]["properties"]["a"]["$ref"], "#/$defs/2_A");
        assert!(list["items"].get("$defs").is_none());
    }
}
