// SPDX-License-Identifier: Apache-2.0
//! `AGENTS.md`: plain Markdown instructions, one file per directory.

use std::fs;
use std::path::{Path, PathBuf};

use crate::LoadError;
use crate::fsread::read_inside;

/// One `AGENTS.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instructions {
    /// The file, under the canonical root.
    pub path: PathBuf,
    /// Its text.
    pub text: String,
}

/// The `AGENTS.md` files from `root` down to `dir`, outermost first, so that the nearest file is read last and wins.
///
/// # Errors
/// When `dir` is not inside `root`, or a file that is there cannot be read. Unlike the directory loaders this does not
/// skip a bad file: running without a project's instructions is not a safe default.
pub fn load_instructions(root: &Path, dir: &Path) -> Result<Vec<Instructions>, LoadError> {
    let root = fs::canonicalize(root)?;
    let dir = fs::canonicalize(dir)?;
    let below = dir
        .strip_prefix(&root)
        .map_err(|_| LoadError::OutsideRoot)?;
    let mut at = root.clone();
    let mut out = Vec::new();
    for part in std::iter::once(None).chain(below.components().map(Some)) {
        if let Some(part) = part {
            at.push(part);
        }
        let path = at.join("AGENTS.md");
        match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
            Ok(_) => {
                let text = read_inside(&root, &path)?;
                out.push(Instructions { path, text });
            }
        }
    }
    Ok(out)
}
