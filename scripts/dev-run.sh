#!/usr/bin/env bash
# 本地命令启动 Auronex SSH 工作台（绕过本机 Tauri CLI dlopen 不兼容问题）。
#
# 用法（在仓库根目录执行）：
#   ./scripts/dev-run.sh              # 生产前端模式：构建 dist + 启动 release 二进制（最稳，推荐测试）
#   ./scripts/dev-run.sh --live       # 开发热更新模式：启动 Vite(1420) + debug 二进制（改前端刷新窗口即可）
#   ./scripts/dev-run.sh --clean      # 使用隔离 HOME（不读写真实主机/日志，测试用）
#   ./scripts/dev-run.sh --stop       # 停止本脚本启动的 Vite / 应用进程
#
# 说明：
#   - 本机 `pnpm tauri dev/build` 因 Node 与 @tauri-apps/cli 原生模块 Team ID 不匹配
#     会 dlopen 失败；本脚本直接运行 Rust 二进制 + 已构建的前端资源。
#   - `--live` 用 debug 二进制的 devUrl=http://localhost:1420，配合 Vite HMR。
#   - 构建产物与目标目录不受影响；退出用 Ctrl+C 或关闭应用窗口。

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

LIVE=0
CLEAN=0
STOP=0
for arg in "$@"; do
  case "$arg" in
    --live) LIVE=1 ;;
    --clean) CLEAN=1 ;;
    --stop) STOP=1 ;;
    -h|--help)
      sed -n '2,16p' "$0"
      exit 0
      ;;
    *) echo "未知参数: $arg（用 --help 查看）" >&2; exit 2 ;;
  esac
done

PID_FILE="$ROOT/.dev-run.pids"
VITE_PID_FILE="$ROOT/.dev-run-vite.pid"

stop_all() {
  if [ -f "$PID_FILE" ]; then
    while read -r pid; do
      [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
    done < "$PID_FILE"
    rm -f "$PID_FILE"
  fi
  if [ -f "$VITE_PID_FILE" ]; then
    pid="$(cat "$VITE_PID_FILE")"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
    rm -f "$VITE_PID_FILE"
  fi
  pkill -f "$ROOT/src-tauri/target/(debug|release)/auronex-remote-access-studio" 2>/dev/null || true
  echo "已停止本脚本启动的进程。"
}

if [ "$STOP" -eq 1 ]; then
  stop_all
  exit 0
fi

# 解析 pnpm（优先 PATH，其次本机 /tmp/dshbin）
if ! command -v pnpm >/dev/null 2>&1; then
  if [ -x /tmp/dshbin/pnpm ]; then
    PNPM=/tmp/dshbin/pnpm
  else
    echo "未找到 pnpm；请先安装或放到 PATH（本机可用 /tmp/dshbin/pnpm）" >&2
    exit 1
  fi
else
PNPM="$(command -v pnpm)"
fi
# 确保 pnpm 子进程能找到 node（本机 node 位于 /tmp/dshbin）。
if ! command -v node >/dev/null 2>&1 && [ -x /tmp/dshbin/node ]; then
  export PATH="/tmp/dshbin:$PATH"
fi

cleanup() {
  if [ -f "$PID_FILE" ]; then
    while read -r pid; do
      [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
    done < "$PID_FILE"
    rm -f "$PID_FILE"
  fi
  if [ "$LIVE" -eq 1 ] && [ -f "$VITE_PID_FILE" ]; then
    pid="$(cat "$VITE_PID_FILE")"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
    rm -f "$VITE_PID_FILE"
  fi
}
trap cleanup EXIT INT TERM

if [ "$CLEAN" -eq 1 ]; then
  HOME_DIR="$(mktemp -d /tmp/auronex-clean-home.XXXXXX)"
  echo "隔离 HOME: ${HOME_DIR}（不读写真实主机/日志）"
  # 保留 cargo/rustup 与 WebKit（WebView 本地存储）访问，仅隔离应用数据；Keychains 软链保留系统兼容（应用不使用系统钥匙串）。
  export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
  export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
  REAL_HOME="$HOME"
  export HOME="$HOME_DIR"
  mkdir -p "$HOME_DIR/Library"
  if [ -d "$REAL_HOME/Library/Keychains" ]; then
    ln -s "$REAL_HOME/Library/Keychains" "$HOME_DIR/Library/Keychains"
  fi
  if [ -d "$REAL_HOME/Library/WebKit" ]; then
    ln -s "$REAL_HOME/Library/WebKit" "$HOME_DIR/Library/WebKit"
  fi
fi

if [ "$LIVE" -eq 1 ]; then
  echo "[1/2] 启动 Vite 开发服务 http://localhost:1420/ ..."
  "$PNPM" dev > /tmp/auronex-vite-dev.log 2>&1 &
  echo $! > "$VITE_PID_FILE"
  for _ in $(seq 1 40); do
    if curl -s -o /dev/null http://localhost:1420/; then break; fi
    sleep 0.25
  done
  if ! curl -s -o /dev/null http://localhost:1420/; then
    echo "Vite 未就绪；查看 /tmp/auronex-vite-dev.log" >&2
    exit 1
  fi
  echo "[2/2] 编译并启动 debug 应用（连接 Vite，支持前端热更新）..."
  cargo build --locked --manifest-path src-tauri/Cargo.toml
  BIN="$ROOT/src-tauri/target/debug/auronex-remote-access-studio"
else
  echo "[1/2] 构建前端（tsc --noEmit + vite build）..."
  "$PNPM" build
  echo "[2/2] 编译并启动 release 应用（使用 dist/ 资源）..."
  cargo build --release --locked --manifest-path src-tauri/Cargo.toml --features custom-protocol
  BIN="$ROOT/src-tauri/target/release/auronex-remote-access-studio"
fi

"$BIN" &
APP_PID=$!
echo "$APP_PID" > "$PID_FILE"
echo "应用已启动（PID=${APP_PID}）。关闭窗口或按 Ctrl+C 退出。"
wait "${APP_PID}"
