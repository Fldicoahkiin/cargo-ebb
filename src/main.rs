//! `cargo ebb`: drops superseded build units from a Cargo target directory.

mod plan;
mod prune;
mod units;

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Parser;
use serde::Deserialize;

#[derive(Parser)]
#[command(name = "cargo", bin_name = "cargo")]
enum Cli {
    Ebb(Args),
}

/// Drop superseded build units from a Cargo target directory.
///
/// Prints what would go. Pass --apply to delete it.
#[derive(clap::Args)]
#[command(version)]
struct Args {
    /// Target directories [default: the one of the current project]
    target_dirs: Vec<PathBuf>,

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

fn main() -> Result<()> {
    let Cli::Ebb(args) = Cli::parse();
    let target_dirs = if args.target_dirs.is_empty() {
        vec![project_build_dir()?]
    } else {
        args.target_dirs
    };
    let options = prune::Options {
        keep: args.keep as usize,
        apply: args.apply,
        wait: args.wait,
        lock: args.lock,
        verbose: args.verbose,
    };
    for dir in &target_dirs {
        prune::run(dir, &options).with_context(|| dir.display().to_string())?;
    }
    Ok(())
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
