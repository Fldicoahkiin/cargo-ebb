//! Decides which build units the next build can still use.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::units::{self, Unit};

/// What to remove from one profile directory.
pub struct Plan {
    pub units: Vec<Removal>,
    pub incremental: Vec<Removal>,
    pub kept_units: usize,
}

/// A directory that goes.
pub struct Removal {
    pub path: PathBuf,
    pub size: u64,
    /// Fingerprint file names, for a build unit.
    pub targets: Vec<String>,
}

impl Plan {
    pub fn new(profile: &Path, keep: usize) -> Result<Plan> {
        let units = units::scan(profile)?;
        let live = live(&units, keep);
        let (kept, superseded): (Vec<_>, Vec<_>) = units
            .into_iter()
            .enumerate()
            .partition(|(index, _)| live.contains(index));
        let kept: Vec<Unit> = kept.into_iter().map(|(_, unit)| unit).collect();
        let superseded: Vec<Unit> = superseded.into_iter().map(|(_, unit)| unit).collect();
        Ok(Plan {
            incremental: stale_incremental(profile, &kept, &superseded)?,
            kept_units: kept.len(),
            units: superseded.into_iter().map(removal).collect::<Result<_>>()?,
        })
    }

    pub fn size(&self) -> u64 {
        self.units.iter().map(|unit| unit.size).sum::<u64>()
            + self.incremental.iter().map(|cache| cache.size).sum::<u64>()
    }
}

fn removal(unit: Unit) -> Result<Removal> {
    Ok(Removal {
        size: units::size(&unit.path)?,
        path: unit.path,
        targets: unit.targets,
    })
}

/// The newest `keep` units of every configuration, and all units those were built against.
fn live(units: &[Unit], keep: usize) -> HashSet<usize> {
    let mut configs: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut by_hash: HashMap<u64, Vec<usize>> = HashMap::new();
    for (index, unit) in units.iter().enumerate() {
        configs.entry(&unit.config).or_default().push(index);
        for hash in &unit.hashes {
            by_hash.entry(*hash).or_default().push(index);
        }
    }

    let mut live = HashSet::new();
    for indexes in configs.values_mut() {
        indexes.sort_by_key(|&index| Reverse(units[index].finished));
        live.extend(indexes.iter().take(keep));
    }
    let mut unvisited: Vec<usize> = live.iter().copied().collect();
    while let Some(index) = unvisited.pop() {
        for dep in units[index]
            .deps
            .iter()
            .filter_map(|hash| by_hash.get(hash))
        {
            unvisited.extend(dep.iter().filter(|&&dep| live.insert(dep)));
        }
    }
    live
}

/// Incremental caches last written before any kept unit of their crate started compiling.
///
/// A cache is named `<crate>-<hash>`, and that hash appears nowhere in the units.
fn stale_incremental(profile: &Path, kept: &[Unit], superseded: &[Unit]) -> Result<Vec<Removal>> {
    let mut stale = Vec::new();
    for cache in units::subdirs(&profile.join("incremental"))? {
        let file_name = cache.file_name();
        let Some((krate, _)) = file_name.to_str().and_then(|name| name.rsplit_once('-')) else {
            continue;
        };
        let suffix = format!("_{krate}");
        let builds_crate = |unit: &&Unit| {
            unit.targets
                .iter()
                .any(|target| target.replace('-', "_").ends_with(&suffix))
        };
        let oldest_kept = kept
            .iter()
            .filter(builds_crate)
            .map(|unit| unit.started)
            .min();
        let mut written = cache.metadata()?.modified()?;
        for session in units::subdirs(&cache.path())? {
            written = written.max(fs::metadata(session.path())?.modified()?);
        }
        let is_stale = match oldest_kept {
            Some(started) => written < started,
            None => superseded.iter().any(|unit| builds_crate(&unit)),
        };
        if is_stale {
            stale.push(Removal {
                size: units::size(&cache.path())?,
                path: cache.path(),
                targets: Vec::new(),
            });
        }
    }
    Ok(stale)
}
