[English](README.md) · 简体中文

# cargo-ebb

清理 Cargo 的 `target` 目录，不让它们占满硬盘，也限制同时运行的编译器数量，不让它们占满内存。适合每天都在编译的电脑。

依赖、feature 或编译参数一变，Cargo 就把新的编译结果放进新目录，旧的留在原处。整天在编译的项目，尤其是有 coding agent 一起编译的，旧结果会堆到几十 GB。`cargo clean` 会把下次编译要用的也一起删掉，按时间清理又找不到足够旧的文件。

`cargo ebb` 读取 Cargo 给每份编译结果留下的记录。每个目标的每种配置保留最新两份，这两份编译时用到的依赖也保留，其余删除。

空间仍然不够时，它会在找到的所有项目里清掉整套编译结果，从最久没有编译的开始。

有一个 12 个 crate 的 workspace，target 目录有 56 GB，它清掉了 35 GB。

## 安装

```sh
cargo install --git https://github.com/Fldicoahkiin/cargo-ebb
```

它支持 Cargo 1.100 使用的目录布局 `target/<profile>/build/<package>/<hash>/`，旧布局的 profile 只能整套清理。

## 使用

```sh
cargo ebb                    # 列出当前项目可以清理多少，不删除
cargo ebb --apply            # 删除
cargo ebb --apply ~/a/target ~/b/target
cargo ebb --apply --search ~/code                 # ~/code 下面的所有 target 目录
cargo ebb --apply --search ~/code --min-free 60   # 可用空间不到 60 GB 时才清理
```

| 选项 | |
|---|---|
| `--search <DIR>` | 处理这个目录下面找到的所有 target 目录，可以写多次 |
| `--skip <DIR>` | 查找时跳过这个目录，可以写多次 |
| `--min-free <GB>` | 可用空间足够时什么都不做；不够时先删旧的编译结果，再从最久没有编译的 profile 开始整套清理，直到够为止 |
| `--keep <N>` | 每个目标的每种配置保留几份，默认 2 |
| `--apply` | 执行删除 |
| `--wait` | 有编译在进行时等它结束；不加则跳过这个 profile |
| `--lock <FILE>` | 删除期间同时独占这个锁文件 |
| `-v`、`--verbose` | 列出要删除的每一份 |

配置指 profile、feature、目标平台、`RUSTFLAGS` 的组合，build、check 和 Clippy 也分开算。同一个包在两个检出目录里共用一个 target 时，算两种配置。

整套清理会删除 `build`、`deps`、`.fingerprint` 和 `incremental`，`target/debug` 和 `target/release` 里编译好的程序会保留。一小时内编译过的 profile 不会被整套清理。

## 限制同时运行的编译器

Cargo 只限制一次编译内部的编译器数量。几个项目同时编译时，每个都会按 CPU 核数启动编译器。`ebb-rustc` 和 `cargo-ebb` 一起安装，可以把它们合在一起限制。在 `~/.cargo/config.toml` 里写：

```toml
[build]
rustc-wrapper = "ebb-rustc"
```

之后全机最多同时运行核数一半的编译器，其余的排队。要用别的数量，设置环境变量 `EBB_RUSTC_MAX`。加上这项设置不会引起重新编译。项目自己设置了 `rustc-wrapper`（例如 sccache）时不受限制。

卸载 `cargo-ebb` 之前要先删掉这项设置，否则 Cargo 找不到它，无法编译。

## 安全

- 删除前会拿 Cargo 编译时用的同一组锁，正在编译的 profile 不会被删。
- `cargo test` 在启动测试程序之前就放开了这些锁。如果有程序正从 `build` 或 `deps` 里运行，这个 profile 会跳过。
- 要避开自己的脚本，可以让脚本持有一个锁文件（`flock`），再把同一个文件传给 `--lock`。
- 读不懂记录的编译结果会保留。
- 只处理带有 Cargo 的 `CACHEDIR.TAG` 的目录，不会进入里面的软链接。
- 文件直接删除，不进废纸篓。需要时 Cargo 会重新编译。

## 定时运行

两个任务可以照看整台电脑：一个每小时删旧的编译结果，另一个每五分钟检查一次，空间不够时才动手。

```sh
cargo-ebb ebb --apply --search ~/code
cargo-ebb ebb --apply --search ~/code --min-free 60
```

macOS 上的配置文件见[英文说明](README.md#run-it-on-a-schedule)。Linux 上用 cron 或 systemd timer 运行同样的命令。

## 许可证

MIT 或 Apache-2.0，任选其一。
