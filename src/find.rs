//! Finds the Cargo target directories below a directory.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::prune;
use crate::units;

pub fn target_dirs(root: &Path, skip: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let root = root
        .canonicalize()
        .with_context(|| root.display().to_string())?;
    let mut skipped = Vec::new();
    for dir in skip {
        // One that is not there needs no skipping.
        skipped.extend(units::optional(dir.canonicalize())?);
    }

    let mut found = Vec::new();
    let mut unvisited = vec![root];
    while let Some(dir) = unvisited.pop() {
        if skipped.contains(&dir) {
            continue;
        }
        let entries = match units::entries(&dir) {
            Ok(entries) => entries,
            // Other users' directories, and those macOS keeps from background programs.
            Err(error) if error.kind() == ErrorKind::PermissionDenied => continue,
            Err(error) => return Err(error).with_context(|| dir.display().to_string()),
        };
        if entries
            .iter()
            .any(|entry| entry.file_name() == "CACHEDIR.TAG")
        {
            if !prune::profiles(&dir)?.is_empty() {
                found.push(dir);
            }
            continue;
        }
        unvisited.extend(
            entries
                .iter()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter(|entry| entry.file_name() != ".git" && entry.file_name() != "node_modules")
                .map(|entry| entry.path()),
        );
    }
    found.sort();
    Ok(found)
}
