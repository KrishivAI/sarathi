// SPDX-License-Identifier: Apache-2.0
//! Bounded reads that stay inside a root, and the walk the directory loaders share.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use crate::{LoadError, Loaded, MAX_FILE_BYTES, Problem};

/// Reads `path`, which must resolve to a regular file under `root` (already canonical).
pub(crate) fn read_inside(root: &Path, path: &Path) -> Result<String, LoadError> {
    let real = fs::canonicalize(path)?;
    // The type check comes before the open: opening a FIFO blocks. `real` is canonical, so a link there now was put
    // there since, and the check does not follow it.
    let checked = fs::symlink_metadata(&real)?;
    if !real.starts_with(root) || !checked.is_file() {
        return Err(LoadError::OutsideRoot);
    }
    let mut text = String::new();
    open_checked(&real, &checked)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(LoadError::TooLarge);
    }
    Ok(text)
}

/// Opens `path` and refuses what was swapped in after `checked` was taken: a link anywhere, and on Unix any other
/// file.
fn open_checked(path: &Path, checked: &fs::Metadata) -> Result<fs::File, LoadError> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // A FIFO swapped in must not make the open wait for a writer. No effect on a regular file.
        options.custom_flags(libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_FLAG_OPEN_REPARSE_POINT: open a link itself, not its target.
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(LoadError::OutsideRoot);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (opened.dev(), opened.ino()) != (checked.dev(), checked.ino()) {
            return Err(LoadError::OutsideRoot);
        }
    }
    #[cfg(not(unix))]
    let _ = checked;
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
    use super::*;

    #[test]
    fn a_file_swapped_after_the_check_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let checked = fs::symlink_metadata(&a).unwrap();
        assert!(open_checked(&a, &checked).is_ok());
        assert!(matches!(
            open_checked(&b, &checked),
            Err(LoadError::OutsideRoot)
        ));
    }

    #[test]
    fn a_fifo_swapped_in_is_refused_without_waiting() {
        let tmp = tempfile::tempdir().unwrap();
        let (file, fifo) = (tmp.path().join("a"), tmp.path().join("fifo"));
        fs::write(&file, "a").unwrap();
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.unwrap().success());
        let checked = fs::symlink_metadata(&file).unwrap();
        assert!(matches!(
            open_checked(&fifo, &checked),
            Err(LoadError::OutsideRoot)
        ));
    }
}
