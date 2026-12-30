//! Runs the wrapper in front of a stand-in compiler, and in front of the real one.

use std::path::Path;
use std::process::{Command, Stdio};

const WRAPPER: &str = env!("CARGO_BIN_EXE_ebb-rustc");

#[cfg(unix)]
fn compiler(script: &str, dir: &Path) -> Command {
    let mut command = Command::new(WRAPPER);
    command
        .args(["/bin/sh", "-c", script, "--out-dir", "."])
        .current_dir(dir)
        .env("EBB_RUSTC_MAX", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    command
}

#[cfg(unix)]
#[test]
fn a_compiler_waits_for_a_free_slot() {
    use std::io::{BufRead, BufReader};

    let dir = tempfile::tempdir().unwrap();
    // Runs until its input closes, and leaves a mark while it does.
    let mut first = compiler(
        "touch busy; echo started; read line; mv busy done",
        dir.path(),
    )
    .spawn()
    .unwrap();
    let mut started = String::new();
    BufReader::new(first.stdout.take().unwrap())
        .read_line(&mut started)
        .unwrap();
    let second = compiler("ls", dir.path()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));

    drop(first.stdin.take());
    first.wait().unwrap();
    let seen = second.wait_with_output().unwrap().stdout;

    assert_eq!(String::from_utf8(seen).unwrap(), "done\n");
}

#[test]
fn adding_the_wrapper_builds_nothing_again() {
    let dir = tempfile::tempdir().unwrap();
    let cargo = |wrapper: &str, args: &[&str]| {
        let output = Command::new(env!("CARGO"))
            .args(args)
            .current_dir(dir.path())
            .env_remove("CARGO_TARGET_DIR")
            .env("RUSTC_WRAPPER", wrapper)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    cargo("", &["init", "--name", "app", "--vcs", "none"]);
    let without = cargo("", &["build"]);

    let with = cargo(WRAPPER, &["build"]);

    assert!(without.contains("Compiling"), "{without}");
    assert!(!with.contains("Compiling"), "{with}");
}

#[test]
fn a_failed_compile_fails_the_build() {
    let status = Command::new(WRAPPER)
        .args([
            "rustc",
            "--crate-name",
            "missing",
            "--out-dir",
            ".",
            "missing.rs",
        ])
        .stderr(Stdio::null())
        .status()
        .unwrap();

    assert!(!status.success());
}
