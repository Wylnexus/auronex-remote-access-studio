# 命令行启动本地运行（用于测试）

本机 `pnpm tauri dev` 因 Node 与 `@tauri-apps/cli` 原生模块 Team ID 不匹配无法 dlopen，因此提供直接启动 Rust 二进制的脚本，无需打包 DMG 即可测试。

脚本：[`scripts/dev-run.sh`](scripts/dev-run.sh)（已提交，main = `3cba77c`）。

## 用法

在仓库根目录执行：

```bash
cd ~/Desktop/AI/auronex-remote-access-studio

# 推荐：构建最新前端 + 启动 release 二进制（最稳，与打包包同源）
./scripts/dev-run.sh

# 隔离 HOME（不读写真实的主机配置/日志/备份；WebKit 目录软链保留，便于测试工作区状态）
./scripts/dev-run.sh --clean

# 热更新模式：启动 Vite(1420) + debug 二进制；改 src/ 后刷新窗口即可生效
./scripts/dev-run.sh --live

# 热更新 + 隔离 HOME
./scripts/dev-run.sh --live --clean

# 停止脚本启动的 Vite / 应用进程
./scripts/dev-run.sh --stop
```

退出：关闭应用窗口，或按 `Ctrl+C`；脚本退出时会自动清理其启动的进程。

## 等价手写命令（不想用脚本时）

```bash
cd ~/Desktop/AI/auronex-remote-access-studio
export PATH="/tmp/dshbin:$PATH"   # 本机 node/pnpm 路径

# 生产前端模式（dist + release 二进制）
pnpm build
cargo build --release --locked --manifest-path src-tauri/Cargo.toml --features custom-protocol
./src-tauri/target/release/auronex-remote-access-studio

# 热更新模式：先开一个终端跑 pnpm dev，再开一个终端跑 debug 二进制
pnpm dev
cargo build --locked --manifest-path src-tauri/Cargo.toml
./src-tauri/target/debug/auronex-remote-access-studio
```

> 说明：debug 二进制内嵌 `devUrl=http://localhost:1420`，配合 Vite 开发服务；release 二进制带 `custom-protocol`，直接使用 `dist/` 中已构建的前端。首次运行 `cargo build` 会编译 Rust 依赖。

## 实测结果

| 模式 | 结果 |
| --- | --- |
| `./scripts/dev-run.sh --live --clean` | Vite 1420 就绪 + debug 二进制启动，窗口 1200×800 出现，日志 `app result=started error_code=ok` |
| `./scripts/dev-run.sh --clean` | 前端构建通过 + release 二进制启动，窗口出现，日志 `app result=started error_code=ok` |
| `./scripts/dev-run.sh --stop` | 停止应用与 Vite 进程，无残留 |

脚本处理了本机环境细节：`node`/`pnpm` 在 `/tmp/dshbin`、`RUSTUP_HOME`/`CARGO_HOME` 在隔离 HOME 下保持指向真实目录、隔离 HOME 下软链 `Library/WebKit`（工作区状态）；`Library/Keychains` 软链仅保留系统兼容，应用不使用系统钥匙串（C24/C26）。
