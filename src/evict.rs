//! Clears whole profiles, the longest unused first, when the disk runs low.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

use crate::prune::{self, Discard, Options};
use crate::units;

/// What Cargo makes again. Finished programs, next to these, stay.
const INTERMEDIATE: [&str; 4] = ["build", "deps", ".fingerprint", "incremental"];

/// A profile compiled more recently than this is work in progress.
const RECENT: Duration = Duration::from_secs(60 * 60);

struct Profile {
    path: PathBuf,
    target_dir: PathBuf,
    compiled: SystemTime,
}

/// Returns the bytes freed, and whether every profile that had to go could be cleared.
///
/// `freed` is what this run removed before.
pub fn run(
    target_dirs: &[PathBuf],
    min_free: u64,
    mut freed: u64,
    options: &Options,
) -> Result<(u64, bool)> {
    let mut profiles = Vec::new();
    for target_dir in target_dirs {
        let target_dir = target_dir.canonicalize()?;
        for path in prune::profiles(&target_dir)? {
            if let Some(compiled) = last_compiled(&path)? {
                profiles.push(Profile {
                    path,
                    target_dir: target_dir.clone(),
                    compiled,
                });
            }
        }
    }
    profiles.sort_by_key(|profile| profile.compiled);

    let now = SystemTime::now();
    let before = freed;
    let mut all_cleared = true;
    for profile in profiles {
        let age = now.duration_since(profile.compiled).unwrap_or_default();
        if age < RECENT {
            break;
        }
        // A preview has freed nothing yet.
        let pending = if options.apply { 0 } else { freed };
        if free_space(&profile.path)? + pending >= min_free {
            continue;
        }
        match clear(&profile, options) {
            Ok(0) => {}
            Ok(size) => {
                freed += size;
                println!(
                    "{}: {} everything but the finished programs, {}; last compiled {} hours ago",
                    profile.path.display(),
                    if options.apply {
                        "removed"
                    } else {
                        "would remove"
                    },
                    prune::gigabytes(size),
                    age.as_secs() / 3600,
                );
            }
            Err(error) => {
                eprintln!("error: {}: {error:#}", profile.path.display());
                all_cleared = false;
            }
        }
    }
    Ok((freed - before, all_cleared))
}

pub fn free_space(path: &Path) -> Result<u64> {
    fs4::available_space(path).with_context(|| format!("free space at {}", path.display()))
}

fn clear(profile: &Profile, options: &Options) -> Result<u64> {
    if !options.apply {
        return size(&profile.path);
    }
    let Some(mut discard) = Discard::open(&profile.target_dir)? else {
        return Ok(0);
    };
    let size = {
        let _outer = prune::outer_lock(options)?;
        let Some(_locks) = prune::lock_unused(&profile.path, options.wait)? else {
            return Ok(0);
        };
        // A build may have come and gone since the profiles were listed.
        if last_compiled(&profile.path)? != Some(profile.compiled) {
            return Ok(0);
        }
        let size = size(&profile.path)?;
        for dir in intermediate(&profile.path)? {
            discard.take(&dir)?;
        }
        size
    };
    discard.delete()?;
    Ok(size)
}

fn size(profile: &Path) -> Result<u64> {
    intermediate(profile)?
        .iter()
        .map(|dir| units::size(dir))
        .sum()
}

fn intermediate(profile: &Path) -> Result<Vec<PathBuf>> {
    Ok(units::subdirs(profile)?
        .iter()
        .filter(|entry| INTERMEDIATE.iter().any(|name| entry.file_name() == *name))
        .map(|entry| entry.path())
        .collect())
}

/// When Cargo last compiled something here. `None` for a profile without build records.
fn last_compiled(profile: &Path) -> Result<Option<SystemTime>> {
    let mut records = Vec::new();
    for package in units::subdirs(&profile.join("build"))? {
        for unit in units::subdirs(&package.path())? {
            records.push(unit.path().join("fingerprint"));
        }
    }
    // The layout before Cargo 1.100.
    for unit in units::subdirs(&profile.join(".fingerprint"))? {
        records.push(unit.path());
    }

    let mut newest = None;
    for record in records {
        if let Some(meta) = units::optional(fs::metadata(record.join("invoked.timestamp")))? {
            newest = newest.max(Some(meta.modified()?));
        }
    }
    Ok(newest)
}
