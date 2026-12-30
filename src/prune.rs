//! Finds the profile directories, locks them the way Cargo does, and removes what the plan says.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::plan::Plan;
use crate::units;

pub struct Options {
    pub keep: usize,
    pub apply: bool,
    pub wait: bool,
    pub lock: Option<PathBuf>,
    pub verbose: bool,
    /// Leave out profiles where nothing goes.
    pub quiet: bool,
}

/// Removes superseded units from every profile. Returns the bytes freed.
pub fn run(target_dir: &Path, options: &Options) -> Result<u64> {
    if !target_dir.join("CACHEDIR.TAG").is_file() {
        bail!("not a Cargo target directory: it has no CACHEDIR.TAG");
    }
    // The target directory itself may be a symlink the user made.
    let target_dir = &target_dir.canonicalize()?;
    let mut profiles = profiles(target_dir)?;
    profiles.retain(|profile| profile.join("build").is_dir());
    if profiles.is_empty() && !options.quiet {
        bail!(
            "no build units found; Cargo 1.100 or later writes them to <profile>/build/<package>/<hash>"
        );
    }

    let mut freed = 0;
    if !options.apply {
        for profile in &profiles {
            let plan = Plan::new(profile, options.keep)?;
            report(target_dir, profile, &plan, options);
            freed += plan.size();
        }
        return Ok(freed);
    }

    let Some(mut discard) = Discard::open(target_dir)? else {
        println!(
            "{}: another cargo ebb is working here, skipped",
            target_dir.display()
        );
        return Ok(0);
    };
    {
        let _outer = outer_lock(options)?;
        for profile in &profiles {
            // Looked at without the locks first, so that a profile with nothing to remove never
            // holds up a build.
            let plan = Plan::new(profile, options.keep)?;
            if plan.units.is_empty() && plan.incremental.is_empty() {
                report(target_dir, profile, &plan, options);
                continue;
            }
            let Some(_locks) = lock_unused(profile, options.wait)? else {
                continue;
            };
            let plan = Plan::new(profile, options.keep)?;
            for unit in &plan.units {
                discard.take(&unit.path)?;
            }
            for cache in &plan.incremental {
                discard.take(&cache.path)?;
            }
            report(target_dir, profile, &plan, options);
            freed += plan.size();
        }
    }
    discard.delete()?;
    Ok(freed)
}

/// Things moved out of Cargo's way under its locks, to be deleted once the locks are released.
pub struct Discard {
    dir: PathBuf,
    moved: usize,
    _lock: File,
}

impl Discard {
    /// `None` when another cargo ebb is working in `target_dir`.
    pub fn open(target_dir: &Path) -> Result<Option<Discard>> {
        let lock = open_target_lock(&target_dir.join(".cargo-ebb-lock"))?;
        if !acquire(&lock, false)? {
            return Ok(None);
        }
        let dir = target_dir.join(".cargo-ebb-removed");
        // What a run that was stopped had already moved.
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        Ok(Some(Discard {
            dir,
            moved: 0,
            _lock: lock,
        }))
    }

    pub fn take(&mut self, path: &Path) -> Result<()> {
        if self.moved == 0 {
            fs::create_dir(&self.dir)?;
        }
        fs::rename(path, self.dir.join(self.moved.to_string()))
            .with_context(|| format!("moving {}", path.display()))?;
        self.moved += 1;
        Ok(())
    }

    pub fn delete(self) -> Result<()> {
        if self.moved == 0 {
            return Ok(());
        }
        fs::remove_dir_all(&self.dir).context("deleting what was moved out of the profiles")
    }
}

pub fn outer_lock(options: &Options) -> Result<Option<File>> {
    let Some(path) = &options.lock else {
        return Ok(None);
    };
    let file = open_lock(path)?;
    acquire(&file, true)?;
    Ok(Some(file))
}

/// Cargo's locks on a profile that neither a build nor a running program needs. `None`, with a
/// line that says why, for one that is in use.
pub fn lock_unused(profile: &Path, wait: bool) -> Result<Option<Vec<File>>> {
    let Some(locks) = lock_profile(profile, wait)? else {
        println!("{}: a build is running, skipped", profile.display());
        return Ok(None);
    };
    if runs_from(profile)? {
        println!(
            "{}: a program is running from it, skipped",
            profile.display()
        );
        return Ok(None);
    }
    Ok(Some(locks))
}

/// Whether a program inside the build units is running. Cargo holds no lock while `cargo test`
/// runs the test programs it built there.
#[cfg(unix)]
fn runs_from(profile: &Path) -> Result<bool> {
    let output = Command::new("ps")
        .args(["-axww", "-o", "command="])
        .output()
        .context("could not run ps")?;
    if !output.status.success() {
        bail!(
            "ps failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let places = ["build", "deps"].map(|dir| format!("{}/", profile.join(dir).display()));
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|command| places.iter().any(|place| command.starts_with(place))))
}

/// Windows refuses to move a directory that holds a running program.
#[cfg(not(unix))]
fn runs_from(_profile: &Path) -> Result<bool> {
    Ok(false)
}

/// The `<target>/<profile>` and `<target>/<triple>/<profile>` directories.
pub fn profiles(target_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut profiles = Vec::new();
    for outer in units::subdirs(target_dir)? {
        let outer = outer.path();
        if is_profile(&outer) {
            profiles.push(outer);
            continue;
        }
        for inner in units::subdirs(&outer)? {
            if is_profile(&inner.path()) {
                profiles.push(inner.path());
            }
        }
    }
    profiles.sort();
    Ok(profiles)
}

fn is_profile(dir: &Path) -> bool {
    [".cargo-build-lock", ".cargo-lock"]
        .iter()
        .any(|lock| dir.join(lock).is_file())
}

/// Cargo holds these for as long as it compiles. `None` when it does and `wait` is off.
fn lock_profile(profile: &Path, wait: bool) -> Result<Option<Vec<File>>> {
    let mut locks = Vec::new();
    // The order Cargo takes them in.
    for name in [".cargo-build-lock", ".cargo-lock"] {
        let file = open_target_lock(&profile.join(name))?;
        if !acquire(&file, wait)? {
            return Ok(None);
        }
        locks.push(file);
    }
    Ok(Some(locks))
}

/// A lock file inside a target directory. A symlink there may lead anywhere, so it is an error.
fn open_target_lock(path: &Path) -> Result<File> {
    #[cfg_attr(not(unix), expect(unused_mut))]
    let mut options = lock_options();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed());
    }
    options
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

fn open_lock(path: &Path) -> Result<File> {
    lock_options()
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

fn lock_options() -> fs::OpenOptions {
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    options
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

fn report(target_dir: &Path, profile: &Path, plan: &Plan, options: &Options) {
    if options.quiet && plan.units.is_empty() && plan.incremental.is_empty() {
        return;
    }
    if options.verbose {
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
        "{}: {} {} units and {} incremental caches, {}; keeping {} units, {}",
        profile.display(),
        if options.apply {
            "removed"
        } else {
            "would remove"
        },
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

pub fn gigabytes(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / 1e9)
}
