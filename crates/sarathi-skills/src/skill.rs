// SPDX-License-Identifier: Apache-2.0
//! `SKILL.md`, following the Agent Skills specification.

use std::io::ErrorKind::{NotADirectory, NotFound};
use std::path::{Path, PathBuf};

use crate::frontmatter::{self, Value, split_outside, trim_blank_lines};
use crate::fsread::load_dirs;
use crate::{LoadError, Loaded};

/// One skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// The skill's name, which is also its directory's name.
    pub name: String,
    /// What it does and when to use it: the part a model sees before it opens the skill.
    pub description: String,
    /// The Markdown after the frontmatter.
    pub body: String,
    /// The `license` field.
    pub license: Option<String>,
    /// The `compatibility` field: what the environment must provide.
    pub compatibility: Option<String>,
    /// The `metadata` map, in file order.
    pub metadata: Vec<(String, String)>,
    /// The `allowed-tools` field. It is the author's request, not a grant: a host decides under its own rules.
    pub allowed_tools: Vec<String>,
    /// The skill's directory, for the files its body refers to. Empty for [`parse_skill`].
    pub dir: PathBuf,
}

fn field(field: &'static str, reason: &'static str) -> LoadError {
    LoadError::Field { field, reason }
}

fn check_name(name: &str) -> Result<(), LoadError> {
    let chars_ok = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if name.len() > 64 || !chars_ok {
        return Err(field("name", "1 to 64 of a-z, 0-9 and `-`"));
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        return Err(field("name", "no leading, trailing or double `-`"));
    }
    Ok(())
}

/// Parses the text of a `SKILL.md`.
///
/// # Errors
/// When the frontmatter is unreadable or a field breaks the specification.
pub fn parse_skill(text: &str) -> Result<Skill, LoadError> {
    let doc = frontmatter::parse(text)?;
    let name = doc.required("name")?;
    check_name(name)?;
    let description = doc.required("description")?;
    if description.chars().count() > 1024 {
        return Err(field("description", "at most 1024 characters"));
    }
    let compatibility = doc.scalar("compatibility")?;
    if compatibility.is_some_and(|c| c.chars().count() > 500) {
        return Err(field("compatibility", "at most 500 characters"));
    }
    let metadata = match doc.get("metadata") {
        None => Vec::new(),
        Some(Value::Map(pairs)) => pairs.clone(),
        Some(Value::Scalar(s)) if s.is_empty() => Vec::new(),
        Some(_) => return Err(field("metadata", "must map strings to strings")),
    };
    let allowed_tools = match doc.get("allowed-tools") {
        None => Vec::new(),
        Some(Value::List(items)) => items.clone(),
        Some(Value::Scalar(s)) => split_outside(s, char::is_whitespace)
            .ok_or_else(|| field("allowed-tools", "a quote or a parenthesis is not closed"))?
            .into_iter()
            .map(str::to_owned)
            .collect(),
        Some(_) => return Err(field("allowed-tools", "must be a string or a list")),
    };
    Ok(Skill {
        name: name.to_owned(),
        description: description.to_owned(),
        body: trim_blank_lines(doc.body).to_owned(),
        license: doc.scalar("license")?.map(str::to_owned),
        compatibility: compatibility.map(str::to_owned),
        metadata,
        allowed_tools,
        dir: PathBuf::new(),
    })
}

/// Loads `<root>/<name>/SKILL.md` for each root, earlier roots taking precedence. A directory without a `SKILL.md` is
/// not a skill.
pub fn load_skills(roots: &[PathBuf]) -> Loaded<Skill> {
    load_dirs(
        roots,
        |entry| {
            let file = entry.join("SKILL.md");
            // Only "not there" means not a skill. Any other error reaches the read, which reports it.
            match file.symlink_metadata() {
                Err(e) if matches!(e.kind(), NotFound | NotADirectory) => None,
                _ => Some(file),
            }
        },
        |file, text| {
            let mut skill = parse_skill(text)?;
            let dir = file.parent().unwrap_or(Path::new(""));
            if dir.file_name().and_then(|n| n.to_str()) != Some(skill.name.as_str()) {
                return Err(field("name", "must match the directory name"));
            }
            skill.dir = dir.to_owned();
            Ok(skill)
        },
        |skill| &skill.name,
    )
}
