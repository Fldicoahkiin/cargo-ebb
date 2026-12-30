//! `ebb-rustc`: a `rustc-wrapper` that caps how many compilers run at once on the whole machine.
//!
//! Each compiler holds an exclusive lock on one of a fixed number of files, for as long as it runs.

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::thread::{available_parallelism, sleep};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(100);

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(rustc) = args.next() else {
        eprintln!("ebb-rustc is run by Cargo: set `build.rustc-wrapper` to its path");
        return ExitCode::FAILURE;
    };
    let args: Vec<OsString> = args.collect();

    // Cargo also runs rustc to ask for its version and settings, which takes no time.
    let compiles = args.iter().any(|arg| arg == "--out-dir");
    let slot = if compiles { wait_for_slot() } else { None };

    let mut command = Command::new(&rustc);
    command.args(&args);
    let error = run(command, slot);
    eprintln!(
        "ebb-rustc: could not run {}: {error}",
        Path::new(&rustc).display()
    );
    ExitCode::FAILURE
}

/// `None` when the lock files cannot be used: compiling without a cap beats not compiling.
fn wait_for_slot() -> Option<File> {
    let slots = open_slots().ok()?;
    loop {
        for slot in &slots {
            match slot.try_lock() {
                Ok(()) => return slot.try_clone().ok(),
                Err(fs::TryLockError::WouldBlock) => {}
                Err(fs::TryLockError::Error(_)) => return None,
            }
        }
        sleep(POLL);
    }
}

/// The files are next to this program, so that every caller finds the same ones whatever its
/// environment.
fn open_slots() -> std::io::Result<Vec<File>> {
    let dir = std::env::current_exe()?.with_extension("slots");
    (0..cap())
        .map(|index| {
            let path = dir.join(index.to_string());
            // Reading is enough to lock, and all a sandboxed caller may do here.
            File::open(&path).or_else(|_| {
                fs::create_dir_all(&dir)?;
                File::options()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(&path)
            })
        })
        .collect()
}

fn cap() -> usize {
    std::env::var("EBB_RUSTC_MAX")
        .ok()
        .and_then(|max| max.parse().ok())
        .filter(|&max| max > 0)
        .unwrap_or_else(|| available_parallelism().map_or(1, |cores| cores.get().div_ceil(2)))
}

/// Becomes the compiler, which then holds the lock until it exits. Returns only on failure.
#[cfg(unix)]
fn run(mut command: Command, slot: Option<File>) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    if let Some(slot) = &slot
        && let Err(error) = rustix::io::fcntl_setfd(slot, rustix::io::FdFlags::empty())
    {
        return error.into();
    }
    command.exec()
}

#[cfg(not(unix))]
fn run(mut command: Command, _slot: Option<File>) -> std::io::Error {
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    }
}
