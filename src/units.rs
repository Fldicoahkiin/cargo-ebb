//! Reads the build units Cargo recorded under `<profile>/build/<package>/<hash>/`.

use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

/// One compiler or build script run, with the files it left.
pub struct Unit {
    pub path: PathBuf,
    /// Equal for units that are the same target built the same way.
    pub config: String,
    /// Fingerprint file names without extension, such as `lib-serde`.
    pub targets: Vec<String>,
    pub started: SystemTime,
    pub finished: SystemTime,
    pub hashes: Vec<u64>,
    /// Fingerprint hashes of the units this one was built against.
    pub deps: Vec<u64>,
    pub size: u64,
}

/// The parts of Cargo's fingerprint file that tell units apart.
#[derive(Deserialize)]
struct Fingerprint {
    target: u64,
    profile: u64,
    path: u64,
    features: String,
    compile_kind: Value,
    rustflags: Value,
    deps: Vec<(u64, String, bool, u64)>,
    local: Vec<Value>,
}

pub fn scan(profile: &Path) -> Result<Vec<Unit>> {
    let mut units = Vec::new();
    for package in subdirs(&profile.join("build"))? {
        for unit in subdirs(&package.path())? {
            units.extend(
                read(&unit.path()).with_context(|| format!("reading {}", unit.path().display()))?,
            );
        }
    }
    Ok(units)
}

/// `None` for a directory without a fingerprint this version of the tool understands. It stays.
fn read(path: &Path) -> Result<Option<Unit>> {
    let fingerprint_dir = path.join("fingerprint");
    let mut config = String::new();
    let mut targets = Vec::new();
    let mut finished = SystemTime::UNIX_EPOCH;
    let mut hashes = Vec::new();
    let mut deps = Vec::new();

    let mut files: Vec<PathBuf> = entries(&fingerprint_dir)?
        .iter()
        .map(DirEntry::path)
        .filter(|file| file.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();

    for file in files {
        let Some(name) = file.file_stem().and_then(|name| name.to_str()) else {
            return Ok(None);
        };
        let Ok(fingerprint) = serde_json::from_slice::<Fingerprint>(&fs::read(&file)?) else {
            return Ok(None);
        };
        // Clippy's output differs from `cargo check`'s, and only the dep-info tells which ran.
        let clippy = optional(fs::read(fingerprint_dir.join(format!("dep-{name}"))))?
            .is_some_and(|info| contains(&info, b"CLIPPY_ARGS"));
        // Local packages are watched through dep-info. The same package in two checkouts is two
        // configurations; two versions of a registry package are one.
        let checkout = fingerprint
            .local
            .iter()
            .any(|local| local.get("CheckDepInfo").is_some())
            .then_some(fingerprint.path);
        config += &format!(
            "{name} {} {} {} {} {} {clippy} {checkout:?}\n",
            fingerprint.target,
            fingerprint.profile,
            fingerprint.features,
            fingerprint.compile_kind,
            fingerprint.rustflags,
        );
        if let Some(hash) = optional(fs::read_to_string(file.with_extension("")))? {
            hashes.extend(parse_hash(&hash));
        }
        deps.extend(fingerprint.deps.iter().map(|dep| dep.3));
        finished = finished.max(fs::metadata(&file)?.modified()?);
        targets.push(name.to_owned());
    }
    if targets.is_empty() {
        return Ok(None);
    }

    let started = [fingerprint_dir, path.join("run")]
        .iter()
        .filter_map(|dir| fs::metadata(dir.join("invoked.timestamp")).ok())
        .filter_map(|meta| meta.modified().ok())
        .min()
        .unwrap_or(finished);
    let package = path.parent().and_then(Path::file_name).unwrap_or_default();
    Ok(Some(Unit {
        config: format!("{}\n{config}", package.display()),
        path: path.to_owned(),
        targets,
        started,
        finished,
        hashes,
        deps,
        size: size(path)?,
    }))
}

/// Cargo writes a fingerprint hash as the hex of its little-endian bytes.
fn parse_hash(hex: &str) -> Option<u64> {
    u64::from_str_radix(hex.trim(), 16)
        .ok()
        .map(u64::swap_bytes)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Disk space that deleting `dir` gives back.
pub fn size(dir: &Path) -> Result<u64> {
    let mut total = 0;
    for entry in entries(dir)? {
        let Some(meta) = optional(entry.metadata())? else {
            continue;
        };
        total += if meta.is_dir() {
            size(&entry.path())?
        } else {
            size_on_disk(&meta)
        };
    }
    Ok(total)
}

/// Final binaries are hard links into the units, so their space stays in use.
#[cfg(unix)]
fn size_on_disk(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() > 1 {
        0
    } else {
        meta.blocks() * 512
    }
}

#[cfg(not(unix))]
fn size_on_disk(meta: &fs::Metadata) -> u64 {
    meta.len()
}

/// Directories in `dir`. Nothing behind a symlink counts, whether `dir` is one or holds one:
/// what it points to may be outside the target directory.
pub fn subdirs(dir: &Path) -> io::Result<Vec<DirEntry>> {
    if optional(fs::symlink_metadata(dir))?.is_none_or(|meta| !meta.is_dir()) {
        return Ok(Vec::new());
    }
    Ok(entries(dir)?
        .into_iter()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .collect())
}

/// Empty when `dir` does not exist: a build may remove it during a preview.
pub fn entries(dir: &Path) -> io::Result<Vec<DirEntry>> {
    match optional(fs::read_dir(dir))? {
        Some(entries) => entries.collect(),
        None => Ok(Vec::new()),
    }
}

pub fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
