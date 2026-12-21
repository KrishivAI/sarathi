// SPDX-License-Identifier: Apache-2.0
//! Subagent definitions: a Markdown file whose frontmatter names the agent and whose body is its system prompt.

use std::path::PathBuf;

use crate::frontmatter::{self, Document, Value, split_outside, trim_blank_lines};
use crate::fsread::load_dirs;
use crate::{LoadError, Loaded};

/// One subagent definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDef {
    /// The name it is delegated to by.
    pub name: String,
    /// When to delegate to it.
    pub description: String,
    /// The system prompt.
    pub prompt: String,
    /// The `tools` field. `None` (the key is absent) means the parent's tools; `Some` is a limit, and an empty one
    /// means no tools.
    pub tools: Option<Vec<String>>,
    /// The `disallowedTools` field.
    pub disallowed_tools: Vec<String>,
    /// The `model` field, as written; the host maps it.
    pub model: Option<String>,
}

fn tool_list(doc: &Document<'_>, field: &'static str) -> Result<Option<Vec<String>>, LoadError> {
    Ok(match doc.get(field) {
        None => None,
        Some(Value::List(items)) => Some(items.clone()),
        Some(Value::Scalar(s)) => Some(
            split_outside(s, |c| c == ',')
                .ok_or(LoadError::Field {
                    field,
                    reason: "a quote or a parenthesis is not closed",
                })?
                .into_iter()
                .map(str::to_owned)
                .collect(),
        ),
        // Reading an unknown shape as "absent" would widen the agent's tools.
        Some(_) => {
            return Err(LoadError::Field {
                field,
                reason: "must be a comma-separated string or a list",
            });
        }
    })
}

/// Parses one definition. Fields other than those of [`AgentDef`] are ignored.
///
/// # Errors
/// When the frontmatter is unreadable or a field breaks the format.
pub fn parse_agent(text: &str) -> Result<AgentDef, LoadError> {
    let doc = frontmatter::parse(text)?;
    let name = doc.required("name")?;
    if name.chars().count() > 256 || name.starts_with('-') || name.contains(':') {
        return Err(LoadError::Field {
            field: "name",
            reason: "at most 256 characters, no `:`, no leading `-`",
        });
    }
    Ok(AgentDef {
        name: name.to_owned(),
        description: doc.required("description")?.to_owned(),
        prompt: trim_blank_lines(doc.body).to_owned(),
        tools: tool_list(&doc, "tools")?,
        disallowed_tools: tool_list(&doc, "disallowedTools")?.unwrap_or_default(),
        model: doc.scalar("model")?.map(str::to_owned),
    })
}

/// Loads `<root>/*.md` for each root, earlier roots taking precedence.
pub fn load_agents(roots: &[PathBuf]) -> Loaded<AgentDef> {
    load_dirs(
        roots,
        |entry| {
            entry
                .extension()
                .is_some_and(|e| e == "md")
                .then(|| entry.to_owned())
        },
        |_, text| parse_agent(text),
        |agent| &agent.name,
    )
}
