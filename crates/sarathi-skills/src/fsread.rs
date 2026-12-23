// SPDX-License-Identifier: Apache-2.0
//! Bounded reads that stay inside a root, and the walk the directory loaders share.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};

use crate::{LoadError, Loaded, MAX_FILE_BYTES, Problem};

/// Reads `path`, which must resolve to a regular file under `root` (already canonical).
pub(crate) fn read_inside(root: &Path, path: &Path) -> Result<String, LoadError> {
    let real = fs::canonicalize(path)?;
    let Ok(relative) = real.strip_prefix(root) else {
        return Err(LoadError::OutsideRoot);
    };
    let mut text = String::new();
    open_inside(root, relative)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(LoadError::TooLarge);
    }
    Ok(text)
}

/// Opens a regular file at `relative` without leaving `root`, whatever was swapped in since `relative` was resolved:
/// `cap-std` checks every component as it opens it.
fn open_inside(root: &Path, relative: &Path) -> Result<cap_std::fs::File, LoadError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt as _;
        // A FIFO must not make the open wait for a writer. No effect on a regular file.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = Dir::open_ambient_dir(root, ambient_authority())?.open_with(relative, &options)?;
    if !file.metadata()?.is_file() {
        return Err(LoadError::OutsideRoot);
    }
    Ok(file)
}

/// Loads one definition per directory entry `pick` selects, over `roots` in order (the first definition of a name
/// wins). A root that does not exist holds nothing.
pub(crate) fn load_dirs<T>(
    roots: &[PathBuf],
    pick: impl Fn(&Path) -> Option<PathBuf>,
    parse: impl Fn(&Path, &str) -> Result<T, LoadError>,
    name: impl Fn(&T) -> &str,
) -> Loaded<T> {
    let mut items: Vec<T> = Vec::new();
    let mut problems = Vec::new();
    for root in roots {
        let (root, entries) = match list(root) {
            Ok(listed) => listed,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                problems.push(Problem {
                    path: root.clone(),
                    error: e.into(),
                });
                continue;
            }
        };
        for path in entries.iter().filter_map(|entry| pick(entry)) {
            let parsed = read_inside(&root, &path).and_then(|text| parse(&path, &text));
            match parsed {
                Ok(item) if items.iter().any(|i| name(i) == name(&item)) => {
                    let error = LoadError::Duplicate(name(&item).to_owned());
                    problems.push(Problem { path, error });
                }
                Ok(item) => items.push(item),
                Err(error) => problems.push(Problem { path, error }),
            }
        }
    }
    items.sort_by(|a, b| name(a).cmp(name(b)));
    Loaded { items, problems }
}

/// The canonical root and its entries in name order.
fn list(root: &Path) -> std::io::Result<(PathBuf, Vec<PathBuf>)> {
    let root = fs::canonicalize(root)?;
    let mut entries = fs::read_dir(&root)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort();
    Ok((root, entries))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// A canonical root holding `dir/a`, next to an `outside` directory that also holds an `a`.
    #[expect(clippy::unwrap_used, reason = "test helper")]
    fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(tmp.path()).unwrap();
        let (root, outside) = (base.join("root"), base.join("outside"));
        fs::create_dir_all(root.join("dir")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(root.join("dir/a"), "a").unwrap();
        fs::write(outside.join("a"), "secret").unwrap();
        (tmp, root, outside)
    }

    #[test]
    fn a_link_swapped_in_for_the_file_is_not_followed_out() {
        let (_tmp, root, outside) = tree();
        assert!(open_inside(&root, Path::new("dir/a")).is_ok());
        fs::remove_file(root.join("dir/a")).unwrap();
        symlink(outside.join("a"), root.join("dir/a")).unwrap();
        assert!(open_inside(&root, Path::new("dir/a")).is_err());
    }

    #[test]
    fn a_link_swapped_in_for_a_parent_directory_is_not_followed_out() {
        let (_tmp, root, outside) = tree();
        fs::rename(root.join("dir"), root.join("moved")).unwrap();
        symlink(&outside, root.join("dir")).unwrap();
        assert!(open_inside(&root, Path::new("dir/a")).is_err());
    }

    #[test]
    fn a_fifo_is_refused_without_waiting() {
        let (_tmp, root, _) = tree();
        let made = std::process::Command::new("mkfifo")
            .arg(root.join("fifo"))
            .status();
        assert!(made.unwrap().success());
        assert!(matches!(
            open_inside(&root, Path::new("fifo")),
            Err(LoadError::OutsideRoot)
        ));
    }
}
