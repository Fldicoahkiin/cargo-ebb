//! Builds a small workspace with the real Cargo, prunes it, and builds again.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

/// A library `leaf`, and the binaries `app` and `tool` that link it.
struct Workspace(TempDir);

impl Workspace {
    fn new() -> Workspace {
        let workspace = Workspace(tempfile::tempdir().unwrap());
        workspace.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"leaf\", \"app\", \"tool\"]\nresolver = \"3\"\n",
        );
        workspace.write(
            "leaf/src/lib.rs",
            "pub fn version() -> &'static str { env!(\"CARGO_PKG_VERSION\") }\n",
        );
        for name in ["app", "tool"] {
            workspace.write(
                &format!("{name}/Cargo.toml"),
                &format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nleaf = {{ path = \"../leaf\" }}\n"),
            );
            workspace.write(
                &format!("{name}/src/main.rs"),
                "fn main() { println!(\"{}\", leaf::version()) }\n",
            );
        }
        workspace.set_leaf_version(1);
        workspace
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Every version of `leaf` gives it, and all that link it, new unit directories.
    fn set_leaf_version(&self, major: u32) {
        self.write(
            "leaf/Cargo.toml",
            &format!("[package]\nname = \"leaf\"\nversion = \"{major}.0.0\"\nedition = \"2024\"\n"),
        );
    }

    fn cargo(&self, args: &[&str]) -> String {
        let output = Command::new(env!("CARGO"))
            .args(args)
            .arg("--offline")
            .current_dir(self.0.path())
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("RUSTFLAGS")
            .env("CARGO_INCREMENTAL", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{stderr}");
        stderr + &String::from_utf8(output.stdout).unwrap()
    }

    fn build_versions(&self, majors: std::ops::RangeInclusive<u32>) {
        for major in majors {
            self.set_leaf_version(major);
            self.cargo(&["build", "-p", "app"]);
        }
    }

    fn ebb(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cargo-ebb"))
            .arg("ebb")
            .args(args)
            .current_dir(self.0.path())
            .env("CARGO", env!("CARGO"))
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .unwrap()
    }

    fn prune(&self, args: &[&str]) -> String {
        let output = self.ebb(args);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn debug(&self) -> PathBuf {
        self.0.path().join("target/debug")
    }

    fn units(&self, package: &str) -> usize {
        count(&self.debug().join("build").join(package), "")
    }

    fn incremental(&self, krate: &str) -> usize {
        count(&self.debug().join("incremental"), &format!("{krate}-"))
    }
}

fn count(dir: &Path, prefix: &str) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_str()
                .unwrap()
                .starts_with(prefix)
        })
        .count()
}

#[test]
fn preview_deletes_nothing() {
    let workspace = Workspace::new();
    workspace.build_versions(1..=3);

    let printed = workspace.prune(&["--keep", "1"]);

    assert!(printed.contains("would remove 4 units"), "{printed}");
    assert_eq!(workspace.units("leaf"), 3);
}

#[test]
fn current_build_stays_fresh() {
    let workspace = Workspace::new();
    workspace.build_versions(1..=4);

    workspace.prune(&["--keep", "2", "--apply"]);

    assert_eq!((workspace.units("leaf"), workspace.units("app")), (2, 2));
    let built = workspace.cargo(&["build", "-p", "app"]);
    assert!(!built.contains("Compiling"), "{built}");
}

#[test]
fn removed_build_can_be_made_again() {
    let workspace = Workspace::new();
    workspace.build_versions(1..=3);
    workspace.prune(&["--keep", "1", "--apply"]);

    workspace.set_leaf_version(1);
    let ran = workspace.cargo(&["run", "-p", "app"]);

    assert!(ran.contains("1.0.0"), "{ran}");
}

#[test]
fn a_dependency_of_a_kept_unit_is_kept() {
    let workspace = Workspace::new();
    workspace.cargo(&["build", "-p", "tool"]);
    workspace.build_versions(2..=4);

    workspace.prune(&["--keep", "1", "--apply"]);

    // The newest one, and the one `tool` was linked against.
    assert_eq!((workspace.units("leaf"), workspace.units("tool")), (2, 1));
}

#[test]
fn check_and_build_are_kept_apart() {
    let workspace = Workspace::new();
    workspace.cargo(&["build", "-p", "app"]);
    workspace.cargo(&["check", "-p", "app"]);

    workspace.prune(&["--keep", "1", "--apply"]);

    let built = workspace.cargo(&["build", "-p", "app"]);
    assert!(!built.contains("Compiling"), "{built}");
}

#[test]
fn incremental_caches_go_with_their_units() {
    let workspace = Workspace::new();
    workspace.build_versions(1..=4);
    assert_eq!(workspace.incremental("leaf"), 4);

    workspace.prune(&["--keep", "2", "--apply"]);

    assert_eq!(
        (workspace.incremental("leaf"), workspace.incremental("app")),
        (2, 2)
    );
}

#[test]
fn a_profile_being_built_is_skipped() {
    let workspace = Workspace::new();
    workspace.build_versions(1..=3);
    let lock = File::open(workspace.debug().join(".cargo-build-lock")).unwrap();
    lock.lock().unwrap();

    let printed = workspace.prune(&["--keep", "1", "--apply"]);

    assert!(printed.contains("a build is running"), "{printed}");
    assert_eq!(workspace.units("leaf"), 3);
}

#[test]
fn a_directory_cargo_did_not_make_is_refused() {
    let workspace = Workspace::new();

    let output = workspace.ebb(&["leaf", "--apply"]);

    assert!(!output.status.success());
    assert!(workspace.0.path().join("leaf/src/lib.rs").exists());
}

#[cfg(unix)]
#[test]
fn nothing_behind_a_symlink_is_deleted() {
    let workspace = Workspace::new();
    workspace.build_versions(1..=3);
    let elsewhere = workspace.0.path().join("elsewhere");
    for name in ["build", "incremental"] {
        let linked = workspace.debug().join(name);
        fs::create_dir_all(&elsewhere).unwrap();
        fs::rename(&linked, elsewhere.join(name)).unwrap();
        std::os::unix::fs::symlink(elsewhere.join(name), &linked).unwrap();
    }

    workspace.ebb(&["--keep", "1", "--apply"]);

    assert_eq!(
        (workspace.units("leaf"), workspace.incremental("leaf")),
        (3, 3)
    );
}
