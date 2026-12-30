//! `cargo ebb`: keeps Cargo target directories from filling the disk.

mod evict;
mod find;
mod plan;
mod prune;
mod units;

use std::path::PathBuf;
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};
use clap::Parser;
use serde::Deserialize;

#[derive(Parser)]
#[command(name = "cargo", bin_name = "cargo")]
enum Cli {
    Ebb(Args),
}

/// Drop superseded build units from Cargo target directories.
///
/// Prints what would go. Pass --apply to delete it.
#[derive(clap::Args)]
#[command(version)]
struct Args {
    /// Target directories [default: the one of the current project]
    target_dirs: Vec<PathBuf>,

    /// Also work on every Cargo target directory found below this directory
    #[arg(long, value_name = "DIR")]
    search: Vec<PathBuf>,

    /// Leave this directory out of the search
    #[arg(long, value_name = "DIR", requires = "search")]
    skip: Vec<PathBuf>,

    /// Do nothing while this many GB are free. With less, also clear whole profiles, the longest
    /// unused first, until they are
    #[arg(long, value_name = "GB")]
    min_free: Option<u64>,

    /// How many of the newest builds to keep for each target and configuration
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u32).range(1..))]
    keep: u32,

    /// Delete, instead of only printing what would go
    #[arg(long)]
    apply: bool,

    /// Wait for a running build to finish, instead of skipping its profile
    #[arg(long, requires = "apply")]
    wait: bool,

    /// Also hold an exclusive lock on this file while deleting, waiting for it if needed
    #[arg(long, value_name = "FILE", requires = "apply")]
    lock: Option<PathBuf>,

    /// List every unit that goes
    #[arg(short, long)]
    verbose: bool,
}

fn main() -> ExitCode {
    let Cli::Ebb(args) = Cli::parse();
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// `false` when a target directory failed. The others are still worked on.
fn run(args: Args) -> Result<bool> {
    let mut target_dirs = args.target_dirs;
    if target_dirs.is_empty() && args.search.is_empty() {
        target_dirs.push(project_build_dir()?);
    }
    let options = prune::Options {
        keep: args.keep as usize,
        apply: args.apply,
        wait: args.wait,
        lock: args.lock,
        verbose: args.verbose,
        quiet: !args.search.is_empty(),
    };
    let min_free = args.min_free.map(|gigabytes| gigabytes * 1_000_000_000);
    if let Some(min_free) = min_free {
        let mut low = false;
        for dir in target_dirs.iter().chain(&args.search) {
            low |= evict::free_space(dir)? < min_free;
        }
        if !low {
            return Ok(true);
        }
    }
    for root in &args.search {
        target_dirs.extend(find::target_dirs(root, &args.skip)?);
    }

    let mut all_worked = true;
    let mut freed = 0;
    for dir in &target_dirs {
        match prune::run(dir, &options) {
            Ok(size) => freed += size,
            Err(error) => {
                eprintln!("error: {}: {error:#}", dir.display());
                all_worked = false;
            }
        }
    }
    if let Some(min_free) = min_free {
        let (size, evicted_all) = evict::run(&target_dirs, min_free, freed, &options)?;
        freed += size;
        all_worked &= evicted_all;
    }
    println!(
        "{} target directories: {} {}",
        target_dirs.len(),
        if options.apply {
            "removed"
        } else {
            "would remove"
        },
        prune::gigabytes(freed)
    );
    if !options.apply {
        println!("nothing was deleted; pass --apply to delete");
    }
    Ok(all_worked)
}

/// The directory Cargo keeps build units in for the project in the current directory.
fn project_build_dir() -> Result<PathBuf> {
    #[derive(Deserialize)]
    struct Metadata {
        target_directory: PathBuf,
        build_directory: Option<PathBuf>,
    }

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .output()
        .context("could not run cargo metadata")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    Ok(metadata
        .build_directory
        .unwrap_or(metadata.target_directory))
}
