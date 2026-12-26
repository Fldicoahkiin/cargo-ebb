English · [简体中文](README.zh-CN.md)

# cargo-ebb

Keeps a Cargo `target` directory small while you keep building in it.

Whenever a dependency, feature or compiler flag changes, Cargo puts the new build in a new directory and leaves the old one where it is. In a project that is built all day, by you or by coding agents, those leftovers grow by tens of gigabytes. `cargo clean` removes them together with everything the next build needs, and cleaning by age finds nothing old enough.

`cargo ebb` reads the records Cargo keeps for each build unit. It keeps the two newest builds of every target in every configuration, and every dependency those were built against. The rest goes.

On the 56 GB target directory of a 12-crate workspace it removed 35 GB.

## Install

```sh
cargo install --git https://github.com/Fldicoahkiin/cargo-ebb
```

It works on the directory layout Cargo 1.100 uses, `target/<profile>/build/<package>/<hash>/`. It leaves profiles in the older layout alone.

## Use

```sh
cargo ebb                    # print what would go, for the current project
cargo ebb --apply            # delete it
cargo ebb --apply ~/a/target ~/b/target
```

| Option | |
|---|---|
| `--keep <N>` | Builds to keep for each target and configuration. Default: 2 |
| `--apply` | Delete, instead of only printing what would go |
| `--wait` | Wait for a running build to finish, instead of skipping its profile |
| `--lock <FILE>` | Also hold an exclusive lock on this file while deleting |
| `-v`, `--verbose` | List every unit that goes |

A configuration is the combination of profile, features, target triple, `RUSTFLAGS`, and whether it was a build, a check or Clippy. A package in two checkouts that share a target directory counts as two.

## Safety

- It takes the same locks Cargo takes, so it never deletes from a profile that is being compiled.
- Cargo releases those locks before `cargo test` and `cargo run` start your program. If a script runs both, let it hold a lock file (`flock`) and pass the same file as `--lock`.
- A unit whose records it cannot read stays.
- It only works in a directory that has Cargo's `CACHEDIR.TAG`, and does not follow symlinks inside it.
- Files are deleted for good, not moved to the trash. Cargo builds again what it needs.

<a id="run-it-every-hour-on-macos"></a>
## Run it every hour on macOS

Save this as `~/Library/LaunchAgents/cargo-ebb.plist` with your own paths, then run `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/cargo-ebb.plist`.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>cargo-ebb</string>
	<key>ProgramArguments</key>
	<array>
		<string>/Users/you/.cargo/bin/cargo-ebb</string>
		<string>ebb</string>
		<string>--apply</string>
		<string>/Users/you/project/target</string>
	</array>
	<key>StartInterval</key>
	<integer>3600</integer>
	<key>ProcessType</key>
	<string>Background</string>
</dict>
</plist>
```

On Linux, run the same command from cron or a systemd timer.

## License

MIT or Apache-2.0, at your option.
