//! Finds the profile directories, locks them the way Cargo does, and removes what the plan says.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::plan::Plan;
use crate::units;

pub struct Options {
    pub keep: usize,
    pub apply: bool,
    pub wait: bool,
    pub lock: Option<PathBuf>,
    pub verbose: bool,
}

pub fn run(target_dir: &Path, options: &Options) -> Result<()> {
    if !target_dir.join("CACHEDIR.TAG").is_file() {
        bail!("not a Cargo target directory: it has no CACHEDIR.TAG");
    }
    // The target directory itself may be a symlink the user made.
    let target_dir = &target_dir.canonicalize()?;
    let profiles = profiles(target_dir)?;
    if profiles.is_empty() {
        bail!(
            "no build units found; Cargo 1.100 or later writes them to <profile>/build/<package>/<hash>"
        );
    }
    if options.apply {
        apply(target_dir, &profiles, options)
    } else {
        for profile in &profiles {
            let plan = Plan::new(profile, options.keep)?;
            report(target_dir, profile, &plan, "would remove", options.verbose);
        }
        println!("nothing was deleted; pass --apply to delete");
        Ok(())
    }
}

/// Moves everything out of Cargo's way under the locks, then deletes it with the locks released.
fn apply(target_dir: &Path, profiles: &[PathBuf], options: &Options) -> Result<()> {
    let own_lock = open_lock(&target_dir.join(".cargo-ebb-lock"))?;
    if !acquire(&own_lock, false)? {
        bail!("another cargo ebb is working here");
    }
    let removed = target_dir.join(".cargo-ebb-removed");
    if removed.exists() {
        fs::remove_dir_all(&removed)?;
    }
    fs::create_dir(&removed)?;

    let mut moved = 0;
    {
        let _outer = match &options.lock {
            Some(path) => {
                let file = open_lock(path)?;
                acquire(&file, true)?;
                Some(file)
            }
            None => None,
        };
        for profile in profiles {
            let Some(_locks) = lock_profile(profile, options.wait)? else {
                println!("{}: a build is running, skipped", name(target_dir, profile));
                continue;
            };
            let plan = Plan::new(profile, options.keep)?;
            let units = plan.units.iter().map(|unit| &unit.path);
            let incremental = plan.incremental.iter().map(|cache| &cache.path);
            for path in units.chain(incremental) {
                fs::rename(path, removed.join(moved.to_string()))
                    .with_context(|| format!("moving {}", path.display()))?;
                moved += 1;
            }
            report(target_dir, profile, &plan, "removed", options.verbose);
        }
    }
    fs::remove_dir_all(&removed).context("deleting what was moved out of the profiles")
}

/// `<target>/<profile>` and `<target>/<triple>/<profile>` directories that hold build units.
fn profiles(target_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut profiles = Vec::new();
    for outer in units::subdirs(target_dir)? {
        let outer = outer.path();
        if is_profile(&outer)? {
            profiles.push(outer);
            continue;
        }
        for inner in units::subdirs(&outer)? {
            if is_profile(&inner.path())? {
                profiles.push(inner.path());
            }
        }
    }
    profiles.sort();
    Ok(profiles)
}

fn is_profile(dir: &Path) -> Result<bool> {
    if !dir.join(".cargo-build-lock").is_file() {
        return Ok(false);
    }
    for package in units::subdirs(&dir.join("build"))? {
        for unit in units::subdirs(&package.path())? {
            if unit.path().join("fingerprint").is_dir() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Cargo holds these for as long as it compiles. `None` when it does and `wait` is off.
fn lock_profile(profile: &Path, wait: bool) -> Result<Option<Vec<File>>> {
    let mut locks = Vec::new();
    // The order Cargo takes them in.
    for name in [".cargo-build-lock", ".cargo-lock"] {
        let file = open_lock(&profile.join(name))?;
        if !acquire(&file, wait)? {
            return Ok(None);
        }
        locks.push(file);
    }
    Ok(Some(locks))
}

fn open_lock(path: &Path) -> Result<File> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

fn acquire(file: &File, wait: bool) -> Result<bool> {
    if wait {
        file.lock()?;
        return Ok(true);
    }
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn report(target_dir: &Path, profile: &Path, plan: &Plan, verb: &str, verbose: bool) {
    if verbose {
        for unit in &plan.units {
            println!(
                "{} {} {}",
                gigabytes(unit.size),
                name(target_dir, &unit.path),
                unit.targets.join(" ")
            );
        }
        for cache in &plan.incremental {
            println!(
                "{} {}",
                gigabytes(cache.size),
                name(target_dir, &cache.path)
            );
        }
    }
    println!(
        "{}: {verb} {} units and {} incremental caches, {}; keeping {} units, {}",
        name(target_dir, profile),
        plan.units.len(),
        plan.incremental.len(),
        gigabytes(plan.size()),
        plan.kept_units,
        gigabytes(plan.kept_size),
    );
}

fn name(target_dir: &Path, path: &Path) -> String {
    path.strip_prefix(target_dir)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / 1e9)
}
