[English](README.md) · 简体中文

# cargo-ebb

清理 Cargo 的 `target` 目录，适合每天都在编译的项目。

依赖、feature 或编译参数一变，Cargo 就把新的编译结果放进新目录，旧的留在原处。整天在编译的项目，尤其是有 coding agent 一起编译的，旧结果会堆到几十 GB。`cargo clean` 会把下次编译要用的也一起删掉，按时间清理又找不到足够旧的文件。

`cargo ebb` 读取 Cargo 给每份编译结果留下的记录。每个目标的每种配置保留最新两份，这两份编译时用到的依赖也保留，其余删除。

有一个 12 个 crate 的 workspace，target 目录有 56 GB，它清掉了 35 GB。

## 安装

```sh
cargo install --git https://github.com/Fldicoahkiin/cargo-ebb
```

它支持 Cargo 1.100 使用的目录布局 `target/<profile>/build/<package>/<hash>/`，不会动旧布局的 profile。

## 使用

```sh
cargo ebb                    # 列出当前项目可以清理多少，不删除
cargo ebb --apply            # 删除
cargo ebb --apply ~/a/target ~/b/target
```

| 选项 | |
|---|---|
| `--keep <N>` | 每个目标的每种配置保留几份，默认 2 |
| `--apply` | 执行删除 |
| `--wait` | 有编译在进行时等它结束；不加则跳过这个 profile |
| `--lock <FILE>` | 删除期间同时独占这个锁文件 |
| `-v`、`--verbose` | 列出要删除的每一份 |

配置指 profile、feature、目标平台、`RUSTFLAGS` 的组合，build、check 和 Clippy 也分开算。同一个包在两个检出目录里共用一个 target 时，算两种配置。

## 安全

- 删除前会拿 Cargo 编译时用的同一组锁，正在编译的 profile 不会被删。
- `cargo test` 和 `cargo run` 在启动程序之前就放开了这些锁。如果有脚本在跑它们，可以让脚本持有一个锁文件（`flock`），再把同一个文件传给 `--lock`。
- 读不懂记录的编译结果会保留。
- 只处理带有 Cargo 的 `CACHEDIR.TAG` 的目录，不会进入里面的软链接。
- 文件直接删除，不进废纸篓。需要时 Cargo 会重新编译。

## 在 macOS 上每小时运行

把[英文说明里的 plist](README.md#run-it-every-hour-on-macos) 存为 `~/Library/LaunchAgents/cargo-ebb.plist`，换成自己的路径，再运行：

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/cargo-ebb.plist
```

在 Linux 上用 cron 或 systemd timer 运行同一条命令。

## 许可证

MIT 或 Apache-2.0，任选其一。
