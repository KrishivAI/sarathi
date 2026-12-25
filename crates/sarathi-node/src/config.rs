// SPDX-License-Identifier: Apache-2.0
//! An agent's options, as the TypeScript half sends them.

use std::path::PathBuf;

use sarathi::tools::ToolSpec;
use sarathi_binding::rules::{self, MAX_TOKENS};
use sarathi_binding::{Model, ModelError, Provider, SessionConfig};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::errors::Fault;
use crate::tool::Definition;

/// No `Debug`: it holds the API key.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    model: ModelOptions,
    #[serde(default)]
    system: String,
    store: Option<PathBuf>,
    mode: Option<String>,
    max_steps: Option<u32>,
    #[serde(default)]
    tools: Vec<ToolOptions>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum ModelOptions {
    Anthropic(Hosted),
    OpenAi(Hosted),
    Scripted { replies: Vec<Value> },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hosted {
    name: String,
    #[serde(default)]
    api_key: String,
    max_tokens: Option<u32>,
    base_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ToolOptions {
    name: String,
    description: String,
    input: Map<String, Value>,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    edits: bool,
    evidence: Option<String>,
    subject: Option<String>,
}

/// Reads and checks the options.
pub(crate) fn read(json: &str) -> Result<(SessionConfig, Vec<Definition>), Fault> {
    let options: Options = serde_json::from_str(json).map_err(Fault::new)?;
    let names: Vec<_> = options.tools.iter().map(|t| t.name.as_str()).collect();
    rules::distinct(&names).map_err(Fault::new)?;
    let config = SessionConfig {
        model: options.model.build().map_err(Fault::new)?,
        system: options.system,
        store: options.store,
        mode: rules::mode(options.mode.as_deref().unwrap_or("default")).map_err(Fault::new)?,
        max_steps: options.max_steps,
    };
    let tools = options.tools.into_iter().map(ToolOptions::build);
    Ok((config, tools.collect::<Result<_, _>>()?))
}

impl ModelOptions {
    fn build(self) -> Result<Model, ModelError> {
        let (provider, hosted) = match self {
            Self::Anthropic(hosted) => (Provider::Anthropic, hosted),
            Self::OpenAi(hosted) => (Provider::OpenAi, hosted),
            Self::Scripted { replies } => return Model::scripted(replies),
        };
        let max_tokens = hosted.max_tokens.unwrap_or(MAX_TOKENS);
        let (name, key) = (&hosted.name, hosted.api_key);
        Model::hosted(provider, name, key, max_tokens, hosted.base_url)
    }
}

impl ToolOptions {
    fn build(self) -> Result<Definition, Fault> {
        rules::tool_name(&self.name).map_err(Fault::new)?;
        let name = &self.name;
        if self.read_only && self.edits {
            return Err(Fault::new(format!(
                "tool `{name}`: a tool is `readOnly` or it `edits`, not both"
            )));
        }
        // A schema can name its fields in other ways too (`$ref`); then the subject is taken as it is.
        if let (Some(subject), Some(Value::Object(fields))) =
            (&self.subject, self.input.get("properties"))
            && !fields.contains_key(subject)
        {
            return Err(Fault::new(format!(
                "tool `{name}`: the subject `{subject}` is not one of its parameters"
            )));
        }
        let mut spec = ToolSpec::new(self.name, self.description, Value::Object(self.input));
        if self.read_only {
            spec = spec.read_only();
        }
        if self.edits {
            spec = spec.edits();
        }
        if let Some(kind) = self.evidence {
            spec = spec.evidence(kind);
        }
        Ok(Definition {
            spec,
            subject: self.subject,
        })
    }
}

#[cfg(test)]
mod tests {
    use sarathi::tools::Mode;
    use serde_json::json;

    use super::*;

    fn options(more: Value) -> Result<(SessionConfig, Vec<Definition>), Fault> {
        let mut options = json!({"model": {"kind": "scripted", "replies": []}});
        let Value::Object(more) = more else {
            unreachable!()
        };
        options.as_object_mut().unwrap().extend(more);
        read(&options.to_string())
    }

    fn refused(more: Value) -> String {
        options(more).err().unwrap().json()
    }

    #[test]
    fn options_have_defaults() {
        let (config, tools) = options(json!({})).unwrap();
        assert_eq!((config.mode, config.system.as_str()), (Mode::Default, ""));
        assert!(tools.is_empty() && config.store.is_none());
    }

    #[test]
    fn a_tool_keeps_its_options() {
        let input = json!({"type": "object", "properties": {"path": {"type": "string"}}});
        let tool = json!({"name": "read", "description": "d", "input": input, "readOnly": true,
            "evidence": "file", "subject": "path"});
        let (_, tools) = options(json!({"tools": [tool]})).unwrap();
        let spec = ToolSpec::new("read", "d", input);
        assert_eq!(tools[0].spec, spec.read_only().evidence("file"));
        assert_eq!(tools[0].subject.as_deref(), Some("path"));
    }

    #[test]
    fn wrong_options_are_refused() {
        let tool = |more: Value| {
            let mut tool = json!({"name": "t", "description": "d", "input": {"properties": {}}});
            tool.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            tool
        };
        let one = |more| refused(json!({"tools": [tool(more)]}));
        assert!(one(json!({"readOnly": true, "edits": true})).contains("not both"));
        assert!(one(json!({"subject": "x"})).contains("not one of its parameters"));
        assert!(one(json!({"name": "a b"})).contains("cannot be a tool's name"));
        assert!(one(json!({"extra": 1})).contains("unknown field"));
        let twice = refused(json!({"tools": [tool(json!({})), tool(json!({}))]}));
        assert!(twice.contains("two tools are named"));
        assert!(refused(json!({"mode": "Plan"})).contains("is not one of"));
    }

    #[test]
    fn an_error_does_not_show_the_key() {
        let model = |more: Value| {
            let mut model = json!({"kind": "openai", "name": "m", "apiKey": "sk-secret"});
            model
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            json!({"model": model})
        };
        assert!(options(model(json!({}))).is_ok());
        for wrong in [
            json!({"maxTokens": -1}),
            json!({"name": ""}),
            json!({"name": 1}),
        ] {
            assert!(!refused(model(wrong)).contains("secret"));
        }
    }
}
