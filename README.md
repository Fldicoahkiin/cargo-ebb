English · [简体中文](README.zh-CN.md)

# cargo-ebb

Keeps Cargo `target` directories from filling the disk while you keep building in them, and keeps compilers from filling the memory.

Whenever a dependency, feature or compiler flag changes, Cargo puts the new build in a new directory and leaves the old one where it is. In a project that is built all day, by you or by coding agents, those leftovers grow by tens of gigabytes. `cargo clean` removes them together with everything the next build needs, and cleaning by age finds nothing old enough.

`cargo ebb` reads the records Cargo keeps for each build unit. It keeps the two newest builds of every target in every configuration, and every dependency those were built against. The rest goes.

When the disk runs low all the same, it clears whole builds in every project it finds, starting with the one that was compiled longest ago.

On the 56 GB target directory of a 12-crate workspace it removed 35 GB.

## Install

```sh
cargo install --git https://github.com/Fldicoahkiin/cargo-ebb
```

It works on the directory layout Cargo 1.100 uses, `target/<profile>/build/<package>/<hash>/`. In the older layout it only clears whole profiles.

## Use

```sh
cargo ebb                    # print what would go, for the current project
cargo ebb --apply            # delete it
cargo ebb --apply ~/a/target ~/b/target
cargo ebb --apply --search ~/code                 # every target directory below ~/code
cargo ebb --apply --search ~/code --min-free 60   # only when less than 60 GB are free
```

| Option | |
|---|---|
| `--search <DIR>` | Work on every target directory found below this directory. Repeatable |
| `--skip <DIR>` | Leave this directory out of the search. Repeatable |
| `--min-free <GB>` | Do nothing while this much space is free. With less, drop superseded builds, then clear whole profiles, the longest unused first, until it is |
| `--keep <N>` | Builds to keep for each target and configuration. Default: 2 |
| `--apply` | Delete, instead of only printing what would go |
| `--wait` | Wait for a running build to finish, instead of skipping its profile |
| `--lock <FILE>` | Also hold an exclusive lock on this file while deleting |
| `-v`, `--verbose` | List every unit that goes |

A configuration is the combination of profile, features, target triple, `RUSTFLAGS`, and whether it was a build, a check or Clippy. A package in two checkouts that share a target directory counts as two.

Clearing a profile removes `build`, `deps`, `.fingerprint` and `incremental`. The finished programs in `target/debug` and `target/release` stay. A profile that compiled something within the last hour is never cleared.

## Cap concurrent compilers

Cargo limits the compilers of one build. Several builds at once each start as many as there are cores. `ebb-rustc`, installed along with `cargo-ebb`, limits all of them together. Put this in `~/.cargo/config.toml`:

```toml
[build]
rustc-wrapper = "ebb-rustc"
```

At most half as many compilers as there are cores then run at once, and the others wait their turn. Set `EBB_RUSTC_MAX` for another number. Turning it on compiles nothing again. A project that sets its own `rustc-wrapper`, such as sccache, is not limited.

Remove the setting before you uninstall `cargo-ebb`: Cargo cannot build without a wrapper it is told to use.

## Safety

- It takes the same locks Cargo takes, so it never deletes from a profile that is being compiled.
- Cargo releases those locks before `cargo test` starts the test programs. A profile with a program running from `build` or `deps` is skipped.
- To keep it out of a script of your own, let the script hold a lock file (`flock`) and pass the same file as `--lock`.
- A unit whose records it cannot read stays.
- It only works in a directory that has Cargo's `CACHEDIR.TAG`, and does not follow symlinks inside it.
- Files are deleted for good, not moved to the trash. Cargo builds again what it needs.

<a id="run-it-on-a-schedule"></a>
## Run it on a schedule

Two jobs cover a whole machine: one every hour that drops superseded builds, and one every five minutes that acts only when space is low.

```sh
cargo-ebb ebb --apply --search ~/code
cargo-ebb ebb --apply --search ~/code --min-free 60
```

On macOS, save this as `~/Library/LaunchAgents/cargo-ebb.plist` with your own paths, then run `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/cargo-ebb.plist`. The second job is a copy with another label, `--min-free` and an interval of 300.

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
		<string>--search</string>
		<string>/Users/you/code</string>
	</array>
	<key>StartInterval</key>
	<integer>3600</integer>
	<key>ProcessType</key>
	<string>Background</string>
</dict>
</plist>
```

On Linux, run the same commands from cron or systemd timers.

## License

MIT or Apache-2.0, at your option.
