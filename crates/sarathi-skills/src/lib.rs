// SPDX-License-Identifier: Apache-2.0
//! `SKILL.md`, `AGENTS.md` and Markdown subagent definition loaders (layer S3).
//!
//! Formats only: this crate reads files into plain values. It runs nothing and calls no model; what a skill's text or
//! an agent's tool list means is the host's decision, under the host's permission rules.
//!
//! * [`load_skills`]: the [Agent Skills](https://agentskills.io/specification) layout, `<root>/<name>/SKILL.md`.
//! * [`load_agents`]: subagent definitions, `<root>/<file>.md`.
//! * [`load_instructions`]: the `AGENTS.md` files from a project root down to a working directory.
//!
//! Results are sorted, so that the text built from them can sit in a session's fixed prefix. Files are size-bounded and
//! a path that resolves outside its root (a symlink) is refused. One bad file is reported in [`Loaded::problems`] and
//! does not stop the others.

mod agent;
mod frontmatter;
mod fsread;
mod instructions;
mod skill;

pub use agent::{AgentDef, load_agents, parse_agent};
pub use instructions::{Instructions, load_instructions};
pub use skill::{Skill, load_skills, parse_skill};

use std::path::PathBuf;

/// The largest file any loader reads, in bytes.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;

/// Why a file was not loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The file or directory could not be read.
    #[error("cannot read: {0}")]
    Io(#[from] std::io::Error),
    /// The file is larger than [`MAX_FILE_BYTES`].
    #[error("larger than {MAX_FILE_BYTES} bytes")]
    TooLarge,
    /// The path is not a regular file inside its root.
    #[error("not a regular file inside the root")]
    OutsideRoot,
    /// The file does not begin with a `---` block, or the block is never closed.
    #[error("no `---` frontmatter block")]
    NoFrontmatter,
    /// A frontmatter line is in a form this loader does not read.
    #[error("frontmatter line {line}: {reason}")]
    Frontmatter {
        /// Line number in the file, from 1.
        line: usize,
        /// What is wrong.
        reason: &'static str,
    },
    /// A field is missing or breaks its format's rule.
    #[error("field `{field}`: {reason}")]
    Field {
        /// The frontmatter key.
        field: &'static str,
        /// The rule it breaks.
        reason: &'static str,
    },
    /// Another file already defines this name; the earlier one is kept.
    #[error("the name `{0}` is already defined")]
    Duplicate(String),
}

/// One file or directory that was skipped, and why.
#[derive(Debug)]
pub struct Problem {
    /// The path that was skipped.
    pub path: PathBuf,
    /// Why.
    pub error: LoadError,
}

/// What a directory load found.
#[derive(Debug)]
pub struct Loaded<T> {
    /// The definitions, sorted by name.
    pub items: Vec<T>,
    /// What was skipped.
    pub problems: Vec<Problem>,
}
