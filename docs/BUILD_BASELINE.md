# 构建与包体基线报告（阶段 1）

- 版本：1.2（阶段 1 收尾实测 + 阶段 2 模块门禁 + 阶段 3/4 domain/security 单测计数更新）
- 日期：2026-12-17
- 说明：只记录**实际执行**的命令与结果。macOS（本机）已完成 release 构建、DMG 打包、包体门禁与启动冒烟实测；Windows/Linux 构建仍未执行。Rust/打包/测试结果经 @verifier 于 2026-12-17 18:54–19:32 CST 复验（commit `8ab3c94`，cargo/rustc 1.100.1，macOS aarch64），全部测试计数以该复验报告为准。

## 1. 环境实测

| 项目 | 实测结果 |
| --- | --- |
| 项目根目录 | `/Users/wangyanglang_vendor/Desktop/AI/auronex-remote-access-studio` |
| `rustc` / `cargo` | **1.100.1（本机已安装，实测可用；verifier 复验使用同版本）** |
| 系统 `node` / `pnpm` | 未安装系统级（使用 Harness 自带 Node v24.22.3 / pnpm 11.28.5） |
| Tauri CLI | 因 Harness Node 代码签名限制无法直接运行；经 argv 修正 driver 成功执行 `bundle --bundles dmg` |
| Python | 3.9.6（系统）+ 3.12（Harness 自带，含 Pillow） |
| macOS 图标工具 | `iconutil`、`sips` 可用；已生成有效 icns/ico/png 图标 |

## 2. 已执行且通过的命令（实际结果）

| 命令 | 结果 |
| --- | --- |
| `pnpm install`（Harness Node/pnpm，生成真实 `pnpm-lock.yaml`） | 成功，43 个包安装，锁文件 33 KB → 后随依赖调整更新 |
| `pnpm install --frozen-lockfile` | 成功（Already up to date），锁文件一致 |
| `pnpm build`（`tsc --noEmit && vite build`） | 成功；产物 `dist/index.html`(0.67 kB)、`dist/assets/index-*.css`(~12.5 kB)、`dist/assets/index-*.js`(~380 kB，含 xterm.js/终端查找/输出防护/SFTP 页面) |
| `pnpm test`（Vitest） | 成功：1 个测试文件，3 个测试全部通过 |
| `python3 -m unittest discover -s scripts/tests -v` | 成功：9 个包体门禁单测全部通过 |
| `cargo build --release --features custom-protocol` | 成功；release 二进制 9,972,768 bytes |
| `tauri bundle --bundles dmg`（经 argv 修正 driver） | 成功：生成 `.app` 产物与 DMG；create-dmg AppleScript 超时，已回退 `hdiutil convert UDZO` 兜底 |
| `hdiutil verify`（对最终 DMG） | 通过：CRC VALID |
| `python3 scripts/check_package_size.py "src-tauri/target/release/bundle/dmg/Auronex Remote Access Studio_0.1.0_aarch64.dmg"`（阶段 1 历史产物） | PASS：2,922,745 bytes ≤ 50,000,000（十进制 MB 口径，SIZE_EXIT=0） |
| `shasum -a 256`（阶段 1 历史 DMG） | `ad0325870f3b4ed218a072940620d1035e4487b6c9260f6eca48f1529131f028`；2026-12-21 重建产物哈希见本节末尾 |
| 挂载启动冒烟测试（挂载 DMG 启动 `.app`） | 通过：进程拉起后正常终止 |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check` | 通过（退出码 0） |
| `cargo test --manifest-path src-tauri/Cargo.toml`（阶段 3 收尾时基线，历史记录） | 通过（退出码 0）：**105 通过 / 0 失败 / 1 ignored**（storage 36 = database 7 + error 5 + migrations 6 + repositories 7 + backup 8 + storage/tests 3；domain 25 = group 8 + host_config 6 + ssh_config 11；credential_store 25 + 1 ignored；telemetry 18 = redaction 13 + local_log 5；app_version 1） |
| `cargo test --manifest-path src-tauri/Cargo.toml`（阶段 4 策略层最新实测，2026-12-19，含 verifier5 加固） | 通过（退出码 0）：**166 通过 / 0 失败 / 1 ignored**（security 23 = algorithm_policy 7 + host_key 16；domain 63 = group 8 + host_config 6 + ssh_config 11 + session 17 + auth_policy 13 + keepalive 8；storage 36；credential_store 26 含 1 ignored；telemetry 18；app_version 1） |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check`（阶段 4 策略层最新实测，2026-12-19） | 通过（退出码 0） |
| `cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings`（阶段 4 策略层最新实测，2026-12-19） | 通过（退出码 0），无警告 |
| `cargo test --manifest-path src-tauri/Cargo.toml`（阶段 3 UI 接线层后，2026-12-21 实测） | 通过（退出码 0）：195 通过 / 0 失败 / 1 ignored（较 166 基线新增 29：host_repository 18（+11）、migrations 7（+1）、backup 11（+3）、host_service 11（+11）、host_commands 契约 3（+3）） |
| `cargo test --manifest-path src-tauri/Cargo.toml`（阶段 4 真实传输层后，2026-12-21 实测） | 通过（退出码 0）：**218 通过 / 0 失败 / 1 ignored**（新增 23：ssh/config 5、ssh/host_key 3、ssh/handler 4、ssh/manager 6（含真实 russh 服务端集成测试）、ssh_commands 5）；阶段 7-8 后 **243 通过 / 0 失败 / 1 ignored**（+25：sftp 11、sftp_queue 10、sftp_commands 4）；传输 worker 后 **257 通过 / 0 失败 / 1 ignored**（+12：transfer 10 + worker 2） |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check` / `cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings`（2026-12-21，含传输层） | 均通过（退出码 0，无警告） |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm test`（Vitest，2026-12-22，含终端查找） | 通过：7 个测试文件 / **87 项测试**全部通过（security_config 4、hostList 4、terminalTabs 16、terminalInput 15、findEngine 22、findUI 11、outputGuard 15） |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm test`（Vitest，2026-12-21，含终端页） | 通过：4 个测试文件 / **39 项测试**全部通过（security_config 4、hostList 4、terminalTabs 16、terminalInput 15） |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm build`（2026-12-21，含 xterm.js 终端页） | 成功；产物 `dist/index-*.js` 360.35 kB（gzip 92.49 kB，含 xterm.js） |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check` / `cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings`（2026-12-21） | 均通过（退出码 0，无警告） |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm test`（Vitest，2026-12-21） | 通过：2 个测试文件 / **7 项测试**全部通过（security_config 3、hostList 4） |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm build`（tsc --noEmit + vite build，2026-12-21） | 成功；产物 `dist/index.html`(0.67 kB)、`dist/assets/index-*.css`(0.78 kB)、`dist/assets/index-*.js`(7.01 kB，含主机列表页) |
| `cargo build --release --features custom-protocol --manifest-path src-tauri/Cargo.toml`（2026-12-21 含主机列表页） | 成功 |
| `PATH="/tmp/dshbin2:/tmp/dshbin:$PATH" /tmp/dshbin2/node /tmp/dshbin2/tauri-driver.cjs bundle --bundles dmg`（2026-12-21） | 成功（先 `hdiutil detach /dev/disk4 -force` 清理被占用镜像后重建） |
| `python3 scripts/check_package_size.py "src-tauri/target/release/bundle/dmg/Auronex Remote Access Studio_0.1.0_aarch64.dmg"`（2026-12-21 重建后） | PASS：**3,666,027 bytes** ≤ 50,000,000（GATE_EXIT=0） |
| `hdiutil verify`（重建后 DMG） | CRC VALID（VERIFY_EXIT=0） |
| `shasum -a 256`（重建后 DMG） | `b8574de4d00cfef85c3a4a5208922bd3af5f359d6490d789738c55d276ca78a3` |

> **2026-12-19 加固记录**：独立复验员 verifier5 对阶段 4 策略层给出 PASS-WITH-ISSUES（门禁全部真实通过，158/0/1；硬规则 A–D 在模块层成立）。已据其意见修复：`ConnectionSession` 手写 Debug 不输出排队输入字节；`replace_trusted` 增加 `expected_old` CAS 防陈旧确认覆盖；`verify` 同时比对算法与指纹、指纹形状与算法白名单校验；keepalive 仅在发送后满一个间隔才计未应答；认证退避改为基于 `Instant` 的时钟化校验（`register_failure(now)` 拒绝过早失败）；输入队列容量改名为 `CANDIDATE_INPUT_QUEUE_CAPACITY` 并标注候选；Q-12 文档注明默认 5 次下实际等待 1/2/4/8s（30s 为公式上限）；历史行求和勘误与 Cargo.toml 引用修正。新增 8 项单测，全量 **166 通过 / 0 失败 / 1 ignored**，fmt/clippy 通过（2026-12-19 实测）。
>
> Rust 构建/打包/门禁命令为阶段 1 收尾实测，@verifier 复验于 2026-12-17 18:54–19:32 CST（commit `8ab3c94`）。本机 Harness 的 Node 因代码签名 Team ID 限制无法加载第三方原生 addon（rolldown/lightningcss 的 native binding）；已加入 WASM 回退依赖并禁用 CSS 压缩，使构建在本环境真实通过。CI 使用普通 Node 时自动走原生 binding，无需 WASM 回退。

## 2.1 首次全绿 CI 实测（2026-12-22，run 50957457645，commit `b471be8`）

GitHub Actions 托管 runner 上真实执行，全部 job 结论 success：

| Job | Runner | 结果 |
| --- | --- | --- |
| Static checks (all platforms) | ubuntu-latest | success（fmt / clippy -D warnings / tsc+vite build / vitest 39 项 / 包体门禁 9 项） |
| Build macos-latest (aarch64-apple-darwin) | macos-latest | success |
| Build macos-15-intel (x86_64-apple-darwin) | macos-15-intel | success |
| Build windows-latest (x86_64-pc-windows-msvc) | windows-latest | success |
| Build ubuntu-latest (x86_64-unknown-linux-gnu, deb) | ubuntu-latest | success |
| Build ubuntu-latest (x86_64-unknown-linux-gnu, rpm) | ubuntu-latest | success |

五种安装包实测（CI 日志中的门禁输出与 SHA-256，均 ≤ 50,000,000 bytes）：

| 产物 | 大小 (bytes) | SHA-256 | 门禁 |
| --- | --- | --- | --- |
| `Auronex Remote Access Studio_0.1.0_aarch64.dmg` | 5,588,670 | `20029001f3c8a1571336ab2ddd07e4dc61b6aac072e3df0ab2a326a543c69c43` | PASS |
| `Auronex Remote Access Studio_0.1.0_x64.dmg` | 5,997,398 | `b32d9d9a5320d63c14d538ffafad817ad2ab26e05e1f86a9b1605acd1bc1a26d` | PASS |
| `Auronex Remote Access Studio_0.1.0_x64_en-US.msi` | 6,156,288 | `6a46325627c455b0ccc105c5085deceec78cc00fcb215beafc738e80e5a81ab7` | PASS |
| `Auronex Remote Access Studio_0.1.0_amd64.deb` | 7,321,802 | `ce30fd0af433b64e86e8f8b7723602e97a93d505e72b7fb01c2c854d1c1640ee` | PASS |
| `Auronex Remote Access Studio-0.1.0-1.x86_64.rpm` | 7,328,934 | `1f0437e488283e0ff4fe672aa49c2cb0a2cf1d21796c1b79e3482f8363933d7d` | PASS |

五个构建产物均已通过 `actions/upload-artifact@v4` 上传为 CI artifacts（run 50957457645，5 个 artifact）。

首次 CI 过程中发现并修复的 CI 配置问题（均已提交）：
1. static job 缺 Linux 系统依赖（glib-sys 等）→ 增加 apt 安装步骤；
2. 产物名含空格，未加引号的 `$(find ...)` 拆词导致门禁脚本报 `unsupported package type` → 改 `-print0` + `read -d ''`；
3. Windows 编译失败：`AgentClient::connect_env` 仅 Unix 可用 → 增加平台分支（Unix `SSH_AUTH_SOCK`；Windows OpenSSH named pipe + Pageant 回退）；
4. `upload-artifact` 路径写错（`bundle/*.dmg` 应为 `bundle/**/*.dmg`）导致产物静默未上传 → 修正路径并设 `if-no-files-found: error`；
5. Intel DMG 原在 arm64 runner 交叉编译 → 改用 `macos-15-intel` 原生 runner；新增 `workflow_dispatch`；
6. CI 工具链固定 `dtolnay/rust-toolchain@1.100.1`。

## 3. 未执行的命令（原因）

| 命令 | 原因 |
| --- | --- |
| ~~Windows/Linux 目标构建与 MSI/DEB/RPM~~ | 已由 CI 执行（2026-12-22，见 §2.1）；本机仍无对应平台工具链 |
| ~~MSI / DEB / RPM 实际包体测量~~ | 已由 CI 实测（见 §2.1） |
| DMG 签名/公证、发布哈希归档 | 属阶段 10；当前 DMG 为本机未签名产物 |
| credential_store 的 Keychain 交互测试（1 项 `#[ignore]`） | 需真实 Keychain 授权交互；门禁以 Mock 适配器测试覆盖（25 项通过），该 ignored 测试未跑 |
| Windows/Linux 安装/启动/WebView 冒烟 | CI 仅完成构建与包体门禁；安装/启动冒烟仍无对应平台环境 |
| 发布产物校验全流程（签名、校验值归档） | 属阶段 10；DMG 哈希已实测，MSI/DEB/RPM 无产物 |

## 4. 包体门禁机制（已实现并单测）

- 脚本：`scripts/check_package_size.py`
- 单位：默认十进制 MB（50,000,000 bytes），可通过 `--unit MiB` 切换；**口径仍待确认（Q-07 / ADR-011）**，脚本参数化避免默默假设。
- 行为：逐文件测量最终交付包字节数；任一超限返回退出码 1；不支持的包类型返回 2；四种格式（DMG/MSI/DEB/RPM）均已单测覆盖，含超限阻断模拟。
- CI：`.github/workflows/ci.yml` 在 5 个目标构建后对每个实际产物调用该脚本，并对最终产物计算 SHA-256。
- 实测：阶段 1 产物 2,922,745 bytes、2026-12-21 重建产物 3,666,027 bytes 均通过该门禁（见 §2）；MSI/DEB/RPM 尚无真实产物可测。

## 5. 前端产物体积（实际）

- `dist` 产物现值：`index.html` 0.67 kB、CSS ~12.5 kB、JS ~380 kB（gzip ~98 kB，含 xterm.js、终端查找、输出防护与 SFTP 页面；随功能迭代增长，以 CI 实测为准）。
- 前端产物体积小不代表安装包满足 50 MB 门禁；**DMG 已实测并通过门禁（阶段 1 产物 2,922,745 bytes；2026-12-21 含主机列表页的重建产物 3,666,027 bytes，见 §2，本机未签名）**。MSI/DEB/RPM 未测量。

## 6. 三平台覆盖记录

| 平台 | 构建 | 单测 | 安装包 | 状态 |
| --- | --- | --- | --- | --- |
| macOS | CI 已执行（2026-12-22 run 50957457645，GitHub 托管 runner：aarch64 `macos-latest`、x86_64 `macos-15-intel`） | CI 已执行（static job：fmt/clippy/tsc/vitest/包体门禁单测全部通过；cargo test 本机 218 通过 / 0 失败 / 1 ignored） | DMG aarch64 **5,588,670 bytes**、DMG x64 **5,997,398 bytes**，门禁 PASS，产物已上传（未签名） | 部分（构建/单测/包体通过；签名公证属阶段 10） |
| Windows | CI 已执行（2026-12-22 run 50957457645，`windows-latest`，x86_64-pc-windows-msvc） | 未单独执行（CI static 在 Linux 跑；Windows 侧仅构建） | MSI **6,156,288 bytes**，门禁 PASS，产物已上传 | 部分（构建/包体通过；安装/启动冒烟未做） |
| Linux | CI 已执行（2026-12-22 run 50957457645，`ubuntu-latest`，x86_64-unknown-linux-gnu） | 未单独执行（CI static 在 Linux 跑） | DEB **7,321,802 bytes**、RPM **7,328,934 bytes**，门禁 PASS，产物已上传 | 部分（构建/包体通过；安装/启动冒烟未做） |

> 不得把本机（macOS）单平台通过等同于三平台全部通过（AGENTS §7）。

## 7. 阶段 1 完成条件对照

| 条件 | 状态 |
| --- | --- |
| Rust + Tauri 工程初始化（配置/骨架就位） | **编译已验证**（release 构建成功，二进制 9,972,768 bytes） |
| 三平台构建流水线（CI 配置） | 配置就位；本机 macOS 构建已实测；CI 实际运行仍未验证，Windows/Linux 未执行 |
| 命令 allowlist、CSP、生产关调试、最小权限 | 已配置并由 3 项前端安全单测验证 |
| 四种包体积测量与 50 MB 失败门禁 | 脚本 + 9 项单测通过；**DMG 已实测并通过门禁（阶段 1 产物 2,922,745 bytes；2026-12-21 重建产物 3,666,027 bytes）**；MSI/DEB/RPM 未测 |
| 三平台能构建和启动 | **macOS 已构建并挂载启动冒烟通过**；Windows/Linux 未执行 |
| 四种安装包都能测量 | 脚本支持；DMG 已实测；MSI/DEB/RPM 未测 |
| 超限模拟测试会阻断 | 单测已实际验证通过 |

**结论**：阶段 1 的 macOS 部分已完成（真实 DMG 测量 + 包体门禁通过 + 挂载启动冒烟通过）；Windows/Linux 构建与对应包体测量仍未执行，按 ROADMAP 阶段准入规则，阶段 1 **不能标记为整体完成**，须在三平台环境补齐后关闭。

## 8. 阶段 9 实测记录（2026-12-23，macOS aarch64，cargo/rustc 1.100.1）

> 只记录本次实际执行的命令与结果。提交/CI 结果以推送后的 GitHub Actions 记录为准；真实 GUI 交互与 Windows/Linux 平台运行未执行，见 §8.3。

### 8.1 已执行且通过

| 命令 | 结果 |
| --- | --- |
| `cargo test --manifest-path src-tauri/Cargo.toml` | 退出码 0；**419 passed / 0 failed / 1 ignored**（ignored 为既有 Keychain 真实交互测试；含两轮复验整改新增测试） |
| `cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings` | 退出码 0（无警告） |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check` | 退出码 0 |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm test` | 退出码 0；**12 文件 / 340 tests passed / 0 failed** |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm build` | 退出码 0；`dist/index.html` 0.69 kB、CSS **35.35 kB**（gzip 8.39 kB）、JS **445.63 kB**（gzip 118.34 kB）（`9b4fde2` 时为 441.52 kB；复验整改后增长） |
| `git diff --check` | 退出码 0（无空白错误） |
| GitHub Actions CI（[run 51251525357](https://github.com/Wylnexus/auronex-remote-access-studio/actions/runs/51251525357)，commit `9b4fde2`） | **completed / success**：`Static checks (all platforms)` + 5 个构建 job（macOS aarch64/x86_64、Windows MSVC、Linux DEB/RPM）全部 success；四种安装包体积门禁在 CI 内 PASS（具体字节数本阶段未重新逐项记录；此前 run 50957457645 基线见 §2.1） |
| GitHub Actions CI（[run 51262693700](https://github.com/Wylnexus/auronex-remote-access-studio/actions/runs/51262693700)，commit `67f9fa3`，第一轮复验整改后） | **completed / success**：`Static checks` + 5 个构建 job 全部 success；包体门禁在 CI 内 PASS。此前 `7383467` 的 run 51256971304 因 `macos-latest` runner 基础设施取消（无步骤执行）记为 failure，重跑后的 `67f9fa3` 全绿；最终 R1–R9 整改提交的 CI run 在推送后由 Lead 确认并记录于最终汇报 |
| `curl -sS -o /tmp/gh_release.json -w "HTTP %{http_code}" --max-time 15 https://api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest` | HTTP **403**（响应为 GitHub 未认证 API 限流：`API rate limit exceeded for <共享出口 IP>`）；`.../repos/Wylnexus/auronex-remote-access-studio` HTTP 200。**仅证明 API 可达与限流分支的真实响应**；因共享出口 IP 被限流，未验证线上 200/404 响应体，更新检查的 200/404 路径由 mock 单测覆盖 |

测试构成（阶段 9 新增 162 项 Rust 单测，基线 257 → 419；前端新增 253 项，基线 87 → 340）：

- Rust 新增/扩展（158 项初始 + 1 项第一轮整改 + 3 项第二轮整改）：`commands::app_commands` 30（含损坏库备份拒绝/文件级恢复/失败挂回/部分删除 4 项）、`telemetry::log_store` 25、`platform::preflight` 19、`storage::recovery` 21（含部分删除/不可读目录 2 项）、`telemetry::exit_marker` 15、`storage::database` +6（总 13）、`adapters::sftp::inflight` 12、`security::url_policy` 12、`storage::error` +3（总 8）、`sftp_commands` +5（总 9）、`platform::browser` 4、`ssh_commands` +4（总 9）、`telemetry::startup` 2、`app::runtime` 2、`sftp::transfer` +2（总 6）、`host_commands` +0（总 3）。
- 前端新增：`updateCheck.test.ts` 158、`helpContent.test.ts` 30、`stage9Ui.test.ts` 27（含完整性文案、帮助页检查入口与整改契约 3 项）、`theme.test.ts` 19、`clipboardPolicy.test.ts` 14、`security_config.test.ts` 9（原 4 项扩展）。

### 8.2 阶段 9 需求/实现对应（详见 REQUIREMENTS_TRACEABILITY）

- RT-09-01~06：`stores/clipboardPolicy.ts`、`stores/theme.ts`、`pages/terminal/terminalPage.ts` 复制分支、`styles.css`（主题变量/焦点/减少动效/高对比/窄屏）、`pages/help/helpContent.ts`。
- RT-11-14~20、RT-11-23：`telemetry/{exit_marker,log_store,startup}.rs`、`storage/recovery.rs`、`adapters/sftp/inflight.rs`、`app/runtime.rs`、`commands/app_commands.rs`、`pages/recovery/{recoveryPanel,logViewer}.ts`、`pages/help/helpPage.ts`、`lib.rs`（启动恢复 + `RunEvent::Exit` 清除 marker）。
- RT-12-01~12、RT-13-01~09：`services/updateCheck.ts`、`security/url_policy.rs`、`platform/{preflight,browser}.rs`、`commands/app_commands.rs`、`pages/help/`、`main.ts` 环境阻断页；候选值见 `OPEN_QUESTIONS` Q-01/Q-06/Q-13/Q-19 与 ADR-006/ADR-008。
- 未新增依赖：`Cargo.toml`/`Cargo.lock`/`package.json`/`pnpm-lock.yaml` 未变；更新检查使用系统 WebView fetch + CSP 单源放行（ADR-008）。
- 后续修复：`7383467` 仅加固 `main.ts` 主题初始化（localStorage/matchMedia 不可用时静默降级，不阻止应用启动）；其 CI run 以最终推送记录为准。

### 8.3 未执行/未验证（不得视为已通过）

| 项 | 原因/状态 |
| --- | --- |
| 真实 GUI：崩溃/强杀后异常退出提示、DB 损坏恢复、备份恢复、未完成 SFTP 中断提示、日志查看/清除 | 需在 Tauri 窗口内人工操作；本阶段以单元测试 + 源码契约测试 + 独立复验覆盖，GUI 人工演练未执行 |
| 真实 WebView 网络：检查更新（200/404/限流/超时/TLS 失败/重定向）、CSP `connect-src` 行为、系统浏览器打开 | 无内嵌浏览器自动化环境；更新逻辑用 mock fetch 覆盖；curl 仅探到 403 限流；未在 GUI 中实测 |
| 真实剪贴板复制/粘贴（含大选择确认、行尾空白） | 策略单测 + 源码契约；未在真实 WebView 手工验证 |
| Windows/Linux 平台预检与启动冒烟 | 仅 macOS 实机；Windows/Linux 分支 `#[cfg]` 隔离编译 + 纯解析单测；CI 三平台构建在推送后确认 |
| 三平台屏幕阅读器/高对比度/缩放人工验收 | 属 TEST_PLAN 人工验收项，未执行 |
| DMG/MSI/DEB/RPM 卸载与数据保留实测 | 阶段 10 安装包测试；当前只验证应用内删除数据命令与文档说明 |
| 签名/公证、SBOM、正式发布页 | 阶段 10；本阶段未发布 GitHub Release，因此线上 404 分支与"真实发布元数据"未实测；Q-06 官方源仍为候选 |

### 8.4 已知限制与风险

1. **应用自身许可证未确定（Q-18）**：仓库无根 `LICENSE`/`THIRD-PARTY-NOTICES.md`；关于页如实显示"待确认"并引用 `docs/LICENSE_AUDIT.md`，未臆造许可证。正式发布前必须补齐。
2. **更新源为候选（Q-06）**：当前使用项目 GitHub Releases API；未认证请求受共享出口 IP 限流（本机实测 403）。若确认自有域名/发布站，需改 `updateCheck.ts` 常量、`security/url_policy.rs` 白名单、两处 CSP、`app_info` 与 ADR-008/测试。
3. **xterm 6 行尾空白裁剪**：`terminal.getSelection()` 内部按 `trimRight=true` 裁剪每行行尾空白；应用层 `classifyCopy` 不做二次 trim/合并。已在帮助页"终端复制、粘贴与剪贴板"如实披露；仅含空白的选区读取为空时会提示未复制并消费按键（不再误发 ^C）。如需严格保留行尾空白，需改为基于 `terminal.buffer.active` 单元格的自定义选区提取（涉及 wrapped/word/line/block 选择模式，风险较高，未在阶段 9 实施）。
4. **Q-01 最低版本、Q-13 日志上限、Q-19 更新响应上限均为候选值**：已集中为常量/文档，确认后改常量一行并更新测试边界。
5. **Q-04/Q-10/Q-11/Q-12 等既有候选值未变**；RT-11-06/07/08（未保存变更/保存失败阻止退出、窗口几何原子写入）仍为未实现（阶段 2 行），不在本阶段范围，未宣称完成。
6. **日志总量候选 8 MiB、单文件 1 MiB、保留 3 个轮转**：低磁盘清理以"写失败后清理最旧轮转重试一次"实现（未引入磁盘剩余空间 API/依赖）；极端情况下写入仍失败则丢弃该条日志，符合"日志失败不阻塞 SSH/SFTP"。

### 8.5 独立 verifier 复验与整改（2026-12-23）

独立 verifier 复验 `9b4fde2`（并在 `7383467` 上重跑门禁）结论：**PASS-WITH-ISSUES**——无高危；3 项中危、若干低危/文档偏差。已整改：

| 编号 | 问题 | 整改 |
| --- | --- | --- |
| M1 | 头部/schema 完好但数据页损坏的库仍可 `open`，不会进入恢复面板；备份创建/正常模式无完整性检查入口 | `create_backup_for_state` 创建前执行 `db.integrity_check()`，失败拒绝并提示；`restore_backup_from_dir` 恢复前执行完整性检查，失败时命令层切换到"释放句柄 → 保留原文件为 pre-restore → 文件级恢复"；`restore_recovery_database` 仅在可用/完整路径走事务恢复；帮助页"数据与卸载"新增只读"检查本地数据库"按钮（`recovery_inspect_db` 正常模式分支可达）；`describeDbIntegrity` 文案覆盖 ok/corrupt/unreadable/missing |
| M2 | 正常退出时未清空 SFTP journal，下次启动把正常退出的未完成任务归因为"上次异常退出" | 恢复面板文案按 `abnormalExit` 区分：异常退出 / 数据库不可用 / 仅上次退出时未完成传输；传输区使用"异常退出时 / 上次退出时"，intro 不再统一说"未正常结束"；上传中断补充远端 `.auronex-part` 残留提示；未完成传输仍保留并标 interrupted（不自动清理/续传） |
| M3 | 删除本地数据非原子，中途失败可能已清空数据库却只报"删除失败" | `delete_app_data` 改为"尽力而为、逐类继续、数据库最后删"（先删 `-shm`/`-wal`/`-journal`，侧车失败则保留主库；日志/备份/传输记录失败不阻断数据库删除），返回 `DeleteReport { deleted, incomplete }`；`DeleteDataResult` 增加 `incomplete`，前端 `describeDeleteResult` 如实显示"部分删除：已删除 …；其余项未能删除"；数据库主文件仍在时 `reopen_at` 挂回原库（主机保留），已删则重建空库 |
| L1 | `reloadAll` 死代码/help↔hosts 导航状态 | 删除不可达的 `currentView === "help"` 分支与 `currentView` 变量；数据变更/恢复后明确回到主机列表；导航按钮增加 `aria-current="page"`（`.app-nav button[aria-current="page"]` 样式生效） |
| L2 | SFTP 页面未 dispose、终端 ResizeObserver 未断开（阶段 5/7-8 遗留） | `main.ts` 保存 `sftpPage` 并在切换/返回时 `dispose()`；`TerminalRuntime` 保存 `resizeObserver` 并在 `disposeRuntime` 断开 |
| L3 | 上传中断远端 `.auronex-part` 未提示 | 恢复面板对上传任务追加"远端可能残留 .auronex-part 临时文件"提示；帮助页同步说明 |
| L4 | 外部链接启动失败日志写成 `result=opened` | 改为 `("external_link","failed",code)`，测试同步；成功仍为 `("external_link","opened","ok")` |
| L5 | marker 写入失败时丢失上次异常退出提示 | `lib.rs` 在 `detect_and_mark` 失败时回退 `exit_marker::read_marker`，旧 marker 存在则仍提示异常退出 |
| L6 | 正常模式事务恢复却承诺 pre-restore 副本 | `RESTORE_CONFIRM_TEXT` 与帮助页/帮助内容改为：数据库不可用或完整性检查失败时保留 pre-restore 副本；可用且完整时事务恢复（失败回滚、不替换文件） |
| L7 | 帮助文案对空白保留的承诺超过 xterm 限制；纯空白选区可能误发 ^C | 帮助页/帮助内容披露 xterm 行尾空白裁剪限制；`terminalPage` 在 `hasSelection()` 但读取为空时提示"所选内容为空或仅含空白，未复制"并消费按键，不再发送 ^C |
| L8 | `Database::open` 在只读校验前切 WAL，边界情况下改写非 WAL 损坏库字节 | `prepare_connection` 先 `check_compatible`（只读）通过后才设置 `journal_mode=WAL`，再执行迁移；纯垃圾/损坏 schema 文件不会在 WAL 切换阶段被改写（数据页损坏且 schema 可读的极端非 WAL 文件仍属边界，应用自建库恒为 WAL） |
| L9 | 恢复/删除未处理 `-journal` 旁路文件 | `restore_recovery_database` / `restore` 侧车保留、`delete_app_data`、临时库清理与回滚统一处理 `-wal`/`-shm`/`-journal` |
| L10 | RT-13 文档证据夸大、RT-13-04/08 说明不准确 | 见 REQUIREMENTS_TRACEABILITY 更新：RT-13-04/08/09 改为"已实现-未验证"并如实注明仅前端阻断、无后端纵深防御、无自动化断言、setup 失败无前端说明页；新增 `aria-current` 与帮助页检查入口；`build_state` 失败仍由 Tauri setup 返回 Err 阻止启动 |
| L11 | BUILD_BASELINE 模块明细算错 | 已更正为 158+1 项明细（见 §8.1）；`host_commands` 无新增测试、`transfer` +2 已列出 |
| L12 | `aria-current` 未接线、`sftp_upload/download` 无 DB 守卫、`local_log.rs` 残留 TODO、备份同秒覆盖等 | 已接线 `aria-current`；`sftp_upload`/`sftp_download` 增加 `require_db` 守卫（恢复模式不写 journal）；`local_log.rs` TODO 更新为阶段 9 落点说明；同秒备份同名覆盖未改（低概率、无数据丢失风险，留待后续以毫秒/序号命名） |

第一轮整改后门禁（2026-12-23）：`cargo test` 416 passed / 0 failed / 1 ignored；`cargo fmt --check` 0；`cargo clippy --all-targets -- -D warnings` 0；`pnpm test` 339 passed / 12 文件；`pnpm build` 通过（JS 445.46 kB / gzip 118.31 kB，CSS 35.35 kB）；`git diff --check` 0。

### 8.6 第二轮复验整改（R1–R9，2026-12-23）

第二次独立复验结论：**PASS-WITH-ISSUES（不阻断阶段 9）**——M1/M2/M3 与 L1–L12 主体成立；剩余 1 项中危残余 R1（部分删除/恢复提示在页面切换时被丢弃，文档"UI 如实显示"与实现不符）及低危 R2–R9。已整改：

| 编号 | 问题 | 整改 |
| --- | --- | --- |
| R1 | `onDataChanged → reloadAll → showHostList` 替换页面，删除/恢复结果提示只存在数毫秒，用户看不到"部分删除" | 帮助页删除/备份恢复成功、恢复面板 `notifyRecovered` 均调用跨页面保留的 `showToast(message, kind, 9000)`（部分删除用 `error` 样式），toast 挂在 `document.body` 不随页面替换消失；`stage9Ui` 增加契约断言（R1） |
| R2 | 日志/备份目录本身不可读（`read_dir` 失败）被静默当作无文件，`incomplete` 漏报 | `delete_app_data` 区分 `NotFound`（视为无文件）与其它错误（`incomplete=true`）；`entries` 单项错误也置 `incomplete`；新增 `delete_app_data_reports_partial_when_directory_is_unreadable`（chmod 000 目录，日志保留、DB 仍删除、`incomplete=true`） |
| R3 | M1 新恢复路径无自动化测试；回滚失败且原库缺失时可能新建空库并标可用；切换窗口状态不一致 | 新增测试：`corrupt_but_openable_db_refuses_backup_and_recovers_via_preserved_original`（数据页损坏可打开库→检查 corrupt→备份被拒→有效备份走文件级恢复→原字节保留在 `*.pre-restore-*`→新库完整）与 `failed_file_level_restore_reattaches_original_corrupt_db_and_reports_error`（无效备份→不触碰原库/不产生副本→原库挂回可用）；进入文件级恢复前先 `mark_db_available(false, database_integrity_failed)`；Err 分支仅当 `db_path` 存在才 `reopen_at`，否则保持占位库并标记不可用（`restore_switch_failed`）；`reopen_placeholder` 失败恢复原可用标记 |
| R4 | `RecoveryError::message()` 缺 `database_integrity_failed` 映射 | 补充"数据库完整性检查未通过，操作已取消（原文件保留）" |
| R5 | 恢复 modal 文案、帮助页日志入口说明、app.ts 注释、RT-11-11/RT-11-16 证据、BUILD_BASELINE 体积混用 | 已同步：`RESTORE_CONFIRM_TEXT` 含"完整性检查失败时同样保留 pre-restore 副本"；帮助页日志入口说明含"恢复提示"；`app.ts` 注释改为"上次退出时（异常退出或正常退出时仍在队列/传输中）"；RT-11-11/RT-11-16 更新；BUILD_BASELINE 构建体积统一为最终值并注明 `9b4fde2` 历史值 |
| R6 | 重复点击导航不 dispose 旧 HelpPage，旧异步回调可能写新页面 | `showHelp()` 创建新页面前先 `helpPage?.dispose(); helpPage = null`；`showHostList`/`disposePageViews` 已有释放；SFTP 页面同样释放 |
| R7 | `aria-current` 标记不精确（阻断页标 hosts、恢复页保留旧标记） | 环境阻断页、数据库不可用占位页调用 `setNavCurrent(null)`；主机/帮助页分别标 `hosts`/`help` |
| R8 | 侧车删除顺序：`-shm` 失败后仍可能删除 `-wal` 再保留主库 | 任一侧车删除失败即 `break` 并保留主库，避免主库与侧车不一致 |
| R9 | 新 UI 分支缺自动化断言 | `stage9Ui` 新增"复验整改契约"测试：toast 调用、`aria-current`、`sftpPage.dispose`、移除 `currentView`、`hasSelection()` 空白选区保护、`resizeObserver?.disconnect()`；R2/R3 新增 Rust 行为测试 |

第二轮整改后门禁（2026-12-23，工作区）：`cargo test` **419 passed / 0 failed / 1 ignored**（+3：恢复模式损坏库 2 项 + 不可读目录 1 项）；`cargo fmt --check` 0；`cargo clippy --all-targets -- -D warnings` 0；`pnpm test` **340 passed / 12 文件**（+1 契约测试）；`pnpm build` 通过（JS 445.63 kB / gzip 118.34 kB，CSS 35.35 kB）；`git diff --check` 0。

## 9. 阶段 10 实测记录（2026-12-24，发布供应链与候选版本）

> 最终候选提交 **`66b77d1`**（C4）；CI run **[51524101291](https://github.com/Wylnexus/auronex-remote-access-studio/actions/runs/51524101291)**（attempt 1，**completed / success**）。阶段 10 首个候选为 C1 `642eac2`（run 51488136584，attempt 3；已被 C4 取代，历史见 §9.2 注）；C2 `67c116c`/C3 `3b9422b` 分别为归档与复验整改提交。候选产物/元数据另见 `docs/RELEASE_CANDIDATE_0.1.0.md` 与 `release/0.1.0/candidate/`。

### 9.1 本机实测（macOS aarch64，cargo/rustc 1.100.1，Python 3.9.6，Node 24.22.3 / pnpm 11.28.5）

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo test --manifest-path src-tauri/Cargo.toml` | 0 | **420 passed / 0 failed / 1 ignored**（+1：`third_party_notices` 嵌入测试；ignored 为既有 Keychain 交互） |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check` | 0 | 通过 |
| `cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings` | 0 | 无 warning |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm test` | 0 | **13 文件 / 358 passed / 0 failed**（C4 后；含 hostForm 16 项 + 帮助主题/契约；C1 时为 12 文件/341） |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm build` | 0 | index 0.69 kB、CSS 35.87 kB（gzip 8.43 kB）、JS 456.29 kB（gzip 121.57 kB）（C4 后；C1 时为 446.92 kB） |
| `python3 scripts/generate_sbom.py --check` | 0 | PASS：637 组件（cargo 536/npm 101），与缓存/锁文件同步 |
| `python3 scripts/check_licenses.py` | 0 | PASS：allowed 582 / review 55 / blocked 0 / unknown 0，审计与 SBOM 一致 |
| `python3 scripts/generate_notices.py --check` | 0 | PASS：`THIRD-PARTY-NOTICES.md` 1,233,708 bytes 与缓存同步 |
| `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s scripts/tests` | 0 | **Ran 256 tests, OK**（复验整改后；包体门禁 9 + 许可证/SBOM 79 + 发布元数据 91 + 测试报告 77；C1 时为 237） |
| `PYTHONDONTWRITEBYTECODE=1 python3 scripts/run_test_report.py --pnpm /tmp/dshbin/pnpm --output /tmp/c4-test-report.json` | 0 | rust-unit 420/0/1（`cargo test --locked`）、frontend-unit 358/0/0、scripts-unit 256/0/0；summary passed 1034 / failed 0 / ignored 1 / total 1035；`allPassed=true`、`failedCases=0`（C1 时为 998/1/999） |
| `git diff --check` | 0 | 无空白错误 |

### 9.2 CI 与候选包（最终候选：C4 `66b77d1`，run 51524101291，attempt 1）

- `Static checks (all platforms)`：success（fmt/clippy `--locked`/pnpm build、许可证/SBOM/通知漂移门禁、`run_test_report.py`、上传 `test-report`）。
- 构建：macOS aarch64 DMG、macOS x86_64 DMG、Windows x86_64 MSI、Linux x86_64 DEB/RPM 全部 success；`Release candidate bundle (unsigned)` success；**本次 attempt 1 一次全绿**（C1 历史 run 51488136584 曾因 arm64 runner 排队取消 2 次，attempt 3 成功；C2 run 51497742951 同样 attempt 3；C3 run 51511263659 attempt 1）。
- 候选包 artifact `release-candidate-0.1.0`：35,734,029 bytes（zip，SHA-256 `6c05dcd629447712818e754eafff6d4bcb8598dc587e248ea3cd20333d4c1022`），解压 12 个文件（5 安装包 + 5 支撑 + `release-metadata.json` + `SHA256SUMS`）。

| 产物 | 平台/架构 | 字节数 | SHA-256 | 门禁 | 签名 |
| --- | --- | --- | --- | --- | --- |
| `Auronex Remote Access Studio_0.1.0_aarch64.dmg` | macOS aarch64 | 6,270,420 | `deaf22f2731d0df3b15b2397b4e7ac629ea75552ea50143b6cbffa560cf7e04d` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_x64.dmg` | macOS x86_64 | 6,694,033 | `966470a1cc662e9400bcad04cdba7cc189a57b487012cb73aa3868982b512140` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_x64_en-US.msi` | Windows x86_64 | 6,868,992 | `33b0ccba6bb42b13c72314d2e58cfc398f98b3087d801563aafdf7076c19ea49` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_amd64.deb` | Linux x86_64 | 8,023,622 | `19d69c962d9d0f1622f7923330001085689379d5f8ac6e04a589679cc2bf21c8` | pass | unsigned-candidate |
| `Auronex Remote Access Studio-0.1.0-1.x86_64.rpm` | Linux x86_64 | 8,029,639 | `207e18336906d9c3904f553e84e43185436e22645f74d802695e0e06f11bbb1e` | pass | unsigned-candidate |

- 5 包合计 35,886,706 bytes；最大 RPM 8,029,639 bytes（限额 50,000,000 的 16.1%）。
- 支撑文件：`sbom.cdx.json` 703,422（`bbcc9205…`）、`license-audit.json` 32,832（`20542321…`）、`THIRD-PARTY-NOTICES.md` 1,233,708（`c2addc94…`）、`release-notes.md` 7,209（`01a65507…`）、`test-report.json` 1,407（`2bf5f78c…`）；完整见 `release/0.1.0/candidate/SHA256SUMS`。
- 本机下载候选包复验：`verify_release.py --allow-unsigned --expected-commit 66b77d1ef89ce9487cbfda95192e91627b42da4f --expected-run-id 51524101291 --expected-run-attempt 1` → **exit 0（21 checks PASS）**；严格模式（无 flag）→ exit 1（4 项 FAIL：未签名/`candidate!=false`/未批准/blockers 非空，符合候选预期）。
- **macOS aarch64 DMG 实机冒烟（C4 重新构建后复测）**：`hdiutil attach` 成功；应用二进制为 Mach-O arm64，版本 0.1.0，bundle id `studio.auronex.remote-access`；隔离 `HOME` 启动后 `logs/auronex.log` 记录 `category=app result=started error_code=ok` 并创建 DB/`backups/`/`runtime.marker`；`osascript … quit` 正常退出后日志记录 `category=app result=exit error_code=ok` 且 marker 被清除。未安装到 `/Applications`、未做核心功能回归/卸载。
- **历史 C1 候选（已被 C4 取代）**：`642eac2`，run 51488136584 attempt 3；5 包大小 6,268,663 / 6,692,052 / 6,868,992 / 8,023,198 / 8,028,712 bytes；支撑文件 `sbom cb004d27…`、`audit 992bf6c3…`、`test-report 1ef294d0…`；C1 原始脚本 `--allow-unsigned` PASS 18 checks、严格模式 FAIL 3 项；加固脚本（C3）对 C1 候选 PASS 21 checks、严格 FAIL 4 项。C1 不含主机 CRUD UI，仅供历史追溯；当前候选记录见 `docs/RELEASE_CANDIDATE_0.1.0.md`。

### 9.3 未执行/未验证（不得视为已通过）

| 项 | 状态/原因 |
| --- | --- |
| 签名/公证（macOS）/代码签名（Windows） | **未执行**：Q-16 未配置证书/CI Secrets；候选包 `unsigned-candidate`、`publishReady=false`；`verify_release.py` 严格模式阻断；ADR-010 记录目标流程 |
| 应用自身许可证与根 `LICENSE` | **未完成**（Q-18）：关于页/通知如实标注"待确认"；阻断正式发布 |
| 三平台安装包级安装/启动/回归/卸载 | 未执行：仅 macOS aarch64 DMG 挂载 + 启动/正常退出冒烟；Windows/Linux 与 macOS x64 的安装/启动/卸载未做 |
| 真实 GUI 人工验收（崩溃恢复/DB 损坏/更新检查真实网络/剪贴板/系统浏览器/屏幕阅读器/窗口内容） | 未执行 |
| 真实失败套件的 `failedCases` 提取 | 仅格式样例单测覆盖；CI 全绿时为空 |
| 55 项复核许可的消费侧选择与法律确认（Q-05）；SBOM 格式/归档确认（Q-15） | 待负责人/法律确认；候选政策已落脚本与审计 |
| 上一稳定版/回退说明、正式发布页与归档（保留至版本停止维护） | 阶段 11；Q-20 待确认 |
| 逐字节可复现构建 | 未验证；锁文件/工具链已固定，SBOM/审计/通知确定性生成并有 `--check` |

### 9.4 已知限制

1. **69 个组件（Rust 42 + npm 27）无上游 LICENSE 文本**：均为上游发布包未随附 LICENSE/COPYING/NOTICE 文件（npm 主要为 `@rolldown/binding-*`、`@tauri-apps/cli-*` 平台二进制包；Rust 为 `ndk*`/`winapi-*`/部分 `objc2` 等）；通知 §4 与审计如实列出缺口、不编造文本；许可证声明取自 Cargo.toml/package.json/crates.io/npm registry。若法律要求补齐全文，需人工核对上游源码仓库。
2. **SBOM 未生成依赖图**：`components` 完整（637）、`metadata.component` + 属性说明；未输出 `dependencies` 关系图（已在 SBOM `auronex:dependenciesNote` 与 ADR-009 说明）。
3. **Rust scope 口径**：Cargo.lock 不区分 runtime/build，Rust 536 个统一标 `runtime`（含编译期依赖）；npm 101 个按 importer 依赖图分 runtime 3 / build 98。
4. **签名状态为声明值**：脚本不调用 `codesign`/`notarytool`/`signtool`，不伪造签名结果；`signed-notarized` 仅可在真实签名后由流程显式传入并复核。
5. **CI aarch64 runner 不稳定**：`macos-latest` arm64 托管 runner 曾多次排队 15 分钟后被取消；本候选经重跑成功。若持续不可用，可评估改为在 Intel runner 交叉编译（需验证产物/体积/启动）或使用受控 runner，属后续 CI 改进。
6. **候选包二进制不入库**：仓库仅归档元数据/哈希/测试报告（`release/0.1.0/candidate/`）；安装包以 CI artifact 与 `SHA256SUMS` 为准，长期归档策略属阶段 11。

### 9.5 独立 verifier 复验与整改（2026-12-24，C3）

独立 verifier 复验 `642eac2`（候选）与 `67c116c`（归档提交）结论：**PASS-WITH-ISSUES（无高危；候选可作为未签名内部候选验收；不阻断阶段 10 候选）**；正式发布仍按声明被 Q-16/Q-18/人工验收阻断。独立复验结果：artifact zip SHA-256 与 GitHub digest 一致；`SHA256SUMS` 10/10 吻合；archive 三文件与 artifact 逐字节一致；`docs/BUILD_BASELINE.md` §9 的 5 包大小/SHA-256 全部吻合；`--allow-unsigned` PASS、strict 按预期 FAIL；候选包内无 `/Users/`、无秘密；DMG 挂载 + 隔离 HOME 启动/退出冒烟由 verifier 本机复现成功；HEAD `67c116c` 的 run 51497742951 经核验 attempt 3 全绿。已整改：

| 编号 | 问题（verifier） | 整改 |
| --- | --- | --- |
| V1（中） | `verify_release.py` 严格模式可被手改 `release-metadata.json` 绕过（metadata/SHA256SUMS 互不包含；脚本不调用 codesign/spctl/notarytool/signtool）；文档把严格模式当正式发布门禁 | 文档明确边界（ADR-010、RELEASE_CHECKLIST、本文件 §9.4）：阶段 10 严格模式仅为**字段/一致性门禁**，不构成签名真实性证明；正式发布前必须真实签名/公证、阶段 11 增加真实签名校验，并由受控签名流程/受保护归档/签名绑定 metadata 与审批记录。候选实际 strict FAIL 4 项，符合预期。 |
| V2（中） | 跨文件绑定不足：`source.commit` 仅非空；不校验 test-report/SBOM/审计的 version/commit；runId/runAttempt 任意；`approvedAt` 非必填；`candidate` 恒 true（正式签名后也无法通过严格模式） | `generate_release_metadata.py`：`--commit` 必须 7–40 位小写 hex、`--run-id/--run-attempt` 正整数；`candidate = (signature=="unsigned-candidate")`；unsigned+approved 拒绝；生成时即校验 SBOM/audit/test-report 的 version/commit 与输入一致。`verify_release.py`：commit/run 格式校验；`candidate` 与签名模式一致（allow-unsigned 要求 true、严格模式要求 false）；`approved` 必须有非空 approver + 合法非空 ISO `approvedAt`；两种模式强制跨文件 version/commit 绑定；新增 `--expected-commit/--expected-run-id/--expected-run-attempt`（CI release-candidate 传入真实 `github.sha/run_id/run_attempt`，不匹配 FAIL）；`releaseBlockers` 按状态精确匹配。单测覆盖手改反例（tampered commit、test-report 不一致、approvedAt=null、candidate 不一致、expected-* 不匹配等）。 |
| V3（低） | CI cargo 未 `--locked`（无 `--locked` 时可能静默改 Cargo.lock） | `run_test_report.py` 的 cargo 命令改为 `cargo test --manifest-path src-tauri/Cargo.toml --locked`；CI static clippy 增加 `--locked`；测试断言命令含 `--locked`。 |
| V4（低） | 支撑文件内容校验偏弱（仅 allPassed/单组件/1000B） | 结合 V2 增加跨文件 version/commit 校验；保留真实生成/static 校验链。 |
| V5（低） | `LICENSE_AUDIT.md` §2.1/§6 "405 本地 + 107" 口径不准确（实际本地命中 429：405 有文本 + 24 无 LICENSE 文件） | 已更正为 429 本地（405 文本 + 24 无文件）+ 107 API（89 文本 + 18 无文件）。 |
| V6（低） | 仓库 `release/0.1.0/{sbom,audit}` 与候选包内文件仅 timestamp 不同 | 已用候选包内文件替换仓库副本：`release/0.1.0/sbom.cdx.json` SHA-256 `cb004d27…`、`license-audit.json` `992bf6c3…`，与候选 `SHA256SUMS`/`release-metadata.json` 完全一致；`--check` 仍通过。 |
| V7（低） | 关于页通知失败提示写入 `#help-backup-status`（位于"数据与卸载"区） | 关于页新增 `#help-notices-status` 状态区，`showThirdPartyNotices` 失败写入该处；`stage9Ui` 断言。 |
| V8（低） | `release-notes` 缺"首次发布无上一稳定版"说明 | 不在冻结的候选发布说明中改动（保持与候选内 `release-notes.md` 哈希 `01a65507…` 一致）；在 `docs/RELEASE_CANDIDATE_0.1.0.md` §4 记录，发布前（阶段 11）补入正式发布说明。 |
| V9（低） | `test-report` 无 runId/产物标识 | `run_test_report.py` 新增可选顶层 `ci:{runId,runAttempt,workflow}`（仅 CI 环境变量存在时）；候选 C1 的报告生成于加固前不含该字段（靠 metadata/CI 绑定）；C3 起新报告含 `ci`。 |
| V10（低） | 严格模式字段门禁边界、非规范支撑文件名、签名后哈希重算等 | ADR-010/CHECKLIST/§9.4 已如实记录；正式发布前按 RELEASE_CHECKLIST 人工核对与阶段 11 真实签名流程处理。 |

整改后门禁：C3 时 Rust 420/0/1；前端 341；脚本 **256**（+19：元数据 78→91、测试报告 71→77）；e2e 1017/1/1018；C3 run 51511263659（attempt 1）全绿。**最终候选记录已更新为 C4（`66b77d1`，run 51524101291）**：C4 在 C3 基础上补齐主机管理 UI 与 README/个人开发者指南（前端 358/13 文件，e2e 1034/1/1035），候选包已重新构建/下载复验/冒烟并归档（`release/0.1.0/candidate/`，C5 docs-only 归档提交）。C3 对 C1 候选的复验结果保留于 §9.2 历史说明；正式发布/阶段 11 必须从最终签名提交重新构建、签名、重算哈希并复验。

## 10. 2026-12-24 补充：主机管理 UI、README 使用说明与个人开发者指南（C4）

> 背景：用户要求"个人开发者如何完成 Q-18/Q-16"并"完善 README 为使用说明文档"。核对发现原候选缺少主机新建/编辑/复制/删除的界面（仅后端命令与列表/收藏/批量），README 无法给出真实可用的上手流程，故本轮同时补齐主机管理 UI 与帮助主题，再重写 README 并新增个人开发者发布指南。

### 10.1 代码/文档变更

- **主机管理 UI**（仅前端接线，复用既有白名单 IPC，无后端/依赖变更）：
  - 新增 `src/stores/hostForm.ts`：表单值 ↔ `HostInput` 纯逻辑（名称/地址/端口/用户名/标签/收藏；trim、长度上限 255、端口 1–65535、标签中英文逗号去重、标签 JSON ≤4096、编辑保留 id/groupId、新建生成 id、复制名称校验、并发冲突/数据库不可用错误映射、不把可能含秘密的原始错误回显）。
  - `src/pages/hosts/hostListPage.ts`：工具栏“+ 新建主机”、行内“编辑/复制/删除”、受控 `<dialog>` 表单（字段级错误聚焦、保存中禁用、并发冲突提示并刷新、不静默覆盖）、复制（默认“原名 副本”，新 ID，不继承凭据/历史）、删除（确认；仅本地配置）、操作状态区 `#host-status`。
  - 帮助：`HELP_TOPICS` 新增 `hosts` 主题；修正 `sftp-conflict` 主题与实际实现一致（上传拒绝覆盖已存在远端目标；下载不弹覆盖确认、先写 `.auronex-part` 后落盘——覆盖确认/跳过/另存为 RT-10-23 仍未实现）。
- **README**：重写为使用说明（功能概览、系统要求、获取/校验/安装、快速上手、主机管理、连接与终端、SFTP、快捷键、帮助/更新/关于、备份/恢复/清理、数据位置与隐私、故障排除、源码构建、当前限制与缺口、许可证与第三方通知、文档索引），并如实标注候选未签名与各缺口。
- **个人开发者指南**：新增 `docs/SOLO_DEVELOPER_GUIDE.md`：Q-18 许可证选项（MIT / Apache-2.0 / MIT OR Apache-2.0 / 专有）与逐文件修改清单；Q-16 macOS（Apple Developer US$99/年、Developer ID、notarytool、stapler）与 Windows（Azure Trusted Signing 或 OV/EV 证书、signtool）步骤、费用、Secrets 清单、受保护 Environment、证书到位后的 CI 改造与禁止事项；Q-05/Q-07/Q-15/Q-20 个人确认方式与执行顺序。
- **文档同步**：README、SOLO_DEVELOPER_GUIDE、OPEN_QUESTIONS（Q-16/Q-18 指引 + 变更记录）、RELEASE_CHECKLIST（指引）、REQUIREMENTS_TRACEABILITY v1.5（RT-05-02/04/09/10 + 变更记录）、本文件 §10。

### 10.2 本机实测（C4 工作区）

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm test` | 0 | **13 文件 / 358 passed**（+17：hostForm 16 项 + 帮助主题/契约 1 项） |
| `PATH="/tmp/dshbin:$PATH" /tmp/dshbin/pnpm build` | 0 | JS 456.29 kB（gzip 121.57 kB）、CSS 35.87 kB（gzip 8.43 kB）、index 0.69 kB |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml` | 0 | 420 passed / 0 failed / 1 ignored（无后端改动） |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check` | 0 | 通过 |
| `cargo clippy --all-targets --locked --manifest-path src-tauri/Cargo.toml -- -D warnings` | 0 | 无 warning |
| `python3 scripts/generate_sbom.py --check` / `check_licenses.py` / `generate_notices.py --check` | 0 | PASS（637 组件；582/55/0/0；通知 1,233,708 B 未变） |
| `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s scripts/tests` | 0 | Ran 256 tests, OK |
| `PYTHONDONTWRITEBYTECODE=1 python3 scripts/run_test_report.py --pnpm /tmp/dshbin/pnpm --output /tmp/c4-test-report.json` | 0 | rust 420/0/1、frontend 358/0/0、scripts 256/0/0；passed 1034 / failed 0 / ignored 1 / total 1035；`allPassed=true` |

### 10.3 未执行/限制

- 主机表单 UI 未做真实 GUI 点击/屏幕阅读器人工验收；DOM 级交互未自动化（纯逻辑 16 项单测 + 源码接线契约测试覆盖）。
- 主机分组/profile、SSH config 导入导出、测试连接、SFTP 覆盖确认（RT-10-23）等仍为缺口（README“当前限制”列出）；不因本轮 README/UI 补齐而宣称这些项完成。
- Q-16/Q-18/Q-05/Q-07/Q-15/Q-20 状态不变（指南提供操作路径，不代替用户选择与付费/审批）。
- C4 是**最终候选提交**：原 C1 候选记录（`642eac2`）不含主机 CRUD UI，已被 C4 取代；C4 CI run 51524101291（attempt 1）全绿，候选包已下载复验（`--allow-unsigned --expected-*` PASS 21 checks；严格模式 FAIL 4 项）并完成 macOS aarch64 DMG 挂载/启动/正常退出冒烟，记录归档于 `docs/RELEASE_CANDIDATE_0.1.0.md` 与 `release/0.1.0/candidate/`。正式发布仍须从最终签名提交重建、签名/公证、重算哈希并重新复验。

## 11. 关键缺陷修复：Tauri v2 ACL 未授权导致真实应用 IPC 全部被拒（C7，2026-12-24）

### 11.1 现象与根因

- **现象**（用户手动测试 0.1.0 候选包反馈“无法使用”）：应用窗口能打开（1200×800，进程存活、日志记录 `app started`），但界面显示“核心启动失败”（或无法加载主机页），所有操作不可用。此前阶段 10 的候选“冒烟”只验证了进程启动、数据目录/日志/`runtime.entry` 标记与正常退出，**没有验证前端 IPC/界面**，因此未发现。
- **诊断**（临时诊断构建，隔离 HOME；提交前已移除）：前端 `bootstrap` 写入的启动诊断显示：
  - `diag-boot = start`
  - `diag-startup-error = startup_status not allowed. Command not found`
  - `diag-startup = null`、`diag-appinfo = null`
  - `diag-error = diag_report not allowed. Command not found`
  - 即 `startup_status`、`app_info` 等全部自定义命令被 Tauri v2 ACL 拒绝，`bootstrap` 捕获失败后进入“核心启动失败”分支。
- **根因**：
  1. `src-tauri/build.rs` 通过 `tauri_build::AppManifest::new().commands(&["app_version"])` 声明了**应用命令 ACL 清单**，但只列了 `app_version`；Tauri v2 在存在应用 ACL 清单时，只有清单中且被 capability 授予 `allow-<kebab-command>` 的命令才允许调用（`tauri-2.13.1/src/ipc/authority.rs`、`webview/mod.rs` 的 ACL 检查）。
  2. `src-tauri/capabilities/minimal.json` 的 `permissions` 为 `[]`：既没有 42 个命令的 `allow-*`，也没有事件监听所需的 `core:event:default`（`ssh://event`、`sftp://event` 的 `listen` 会失败）。
  3. `src/tests/security_config.test.ts` 错误地断言 `cap.permissions == []`（把“无高权限插件”误写成“零权限”），没有校验命令是否真的被授权；也没有真实 IPC/UI 集成测试。
- **教训**：进程启动 + 正常退出 ≠ 应用可用；涉及能力/ACL/权限的变更必须有跨文件一致性测试（注册表 ↔ 构建清单 ↔ capability）与至少一次真实运行时 IPC/UI 验证；仅 mock invoke 的前端单测无法发现 ACL 拒绝。

### 11.2 修复内容（C7）

- `src-tauri/build.rs`：`AppManifest::commands` 补全全部 **42** 个已注册命令（`app_version`、`app_info`、`startup_status`、`inspect_logs`、`clear_logs`、`recovery_inspect_db`、`recovery_retry`、`backup_list`、`backup_create`、`backup_restore`、`data_retention_preview`、`delete_local_data`、`open_external_url`、`third_party_notices`、`list_hosts`、`search_hosts`、`create_host`、`update_host`、`set_host_favorite`、`duplicate_host`、`delete_hosts`、`batch_hosts`、`ssh_connect`、`ssh_send_input`、`ssh_resize`、`ssh_disconnect`、`ssh_auth_respond`、`host_key_trust`、`host_key_forget`、`sftp_connect`、`sftp_list_dir`、`sftp_mkdir`、`sftp_rename`、`sftp_delete`、`sftp_upload`、`sftp_download`、`sftp_tasks`、`sftp_cancel_task`、`sftp_start_next`、`sftp_pump`、`sftp_put_file`、`sftp_get_file`）。
- `src-tauri/capabilities/minimal.json`：`permissions` = `core:event:default` + 42 个 `allow-<kebab-command>`；仍**不包含**任何 shell / fs / http / opener / dialog / updater / process 等高权限插件权限（最小权限边界不变）。
- 回归测试：
  - Rust `lib.rs` 新增 `every_registered_command_is_acl_allowlisted`：解析 `generate_handler!` ↔ `build.rs` `AppManifest::commands` ↔ `minimal.json` 权限三处清单，断言完全一致（42 个）、非 allow 权限仅 `core:event:default`、无高权限插件权限。
  - 前端 `security_config.test.ts`：原 `permissions == []` 断言改为“仅 `core:event:default` + allow-* 且无高权限插件”；新增测试核对三处清单一致，并验证 `services/tauri_api/*` 中实际 `invoke` 的每个命令都已注册且已授权。
  - `.gitignore` 增加 `src-tauri/permissions/autogenerated/`（`tauri-build` 每次构建从 `build.rs` 生成，不提交；避免探针/旧构建残留）。
- 临时探针（已移除，不进入正式构建）：在隔离 `HOME` 下运行修复后的 debug 二进制，额外加一个临时 `diag_report` 命令（同时加入清单/权限）把结果写入 `/tmp/auronex-probe.json`，逐一调用命令并检查是否出现 `not allowed/Command not found`。

### 11.3 修复后验证证据

| 验证 | 结果 |
| --- | --- |
| 探针：ACL 拒绝列表 `blocked` | **`[]`（0 个被拒）**；42 个命令全部 ACL 通过（未注册参数的命令返回参数错误，而非 ACL 错误） |
| `startup_status` / `app_info` | `startup_status` 返回 `db.available=true`、`environment.supported=true`（字段完整）；`app_info` 返回 name/version/license/licensePending/official links |
| `third_party_notices` / `inspect_logs` / `recovery_inspect_db` | 成功返回（通知全文、日志行、DB integrity=ok） |
| 主机全链路（隔离临时 DB） | `create_host` → `update_host` → `search_hosts` → `set_host_favorite` → `duplicate_host` → `batch_hosts` → `list_hosts` 均成功；`delete_hosts` 使用旧 `updatedAt` 时按设计返回并发冲突（非 ACL/功能问题；真实 UI 删除会用当前版本） |
| 事件监听 | `listen("ssh://event")`、`listen("sftp://event")` 均成功（`core:event:default` 生效） |
| 界面渲染 | 探针读取 `document.body.innerText` 含“Auronex Remote Access Studio / 主机 / 帮助与关于 / 主题 / + 新建主机 / 搜索 / 排序 / 降序 / 仅收藏 / 名称 地址 端口 用户名 最近连接 收藏 / 未选择主机”；`#host-new` 存在 |
| 自动化门禁（修复后） | Rust `cargo test --locked`：**421 passed / 0 failed / 1 ignored**（+1 ACL 回归）；前端 `pnpm test`：**13 文件 / 359 passed**（security_config 9→10）；`cargo fmt --check`、`cargo clippy --all-targets --locked -- -D warnings` 通过；脚本 256 通过；`pnpm build` 通过（JS 456.29 kB / gzip 121.57 kB） |

### 11.4 对候选发布的影响

- **C4 候选（`66b77d1`，run 51524101291）作废**：其构建时间早于本修复，真实应用不可用；`release/0.1.0/candidate/` 中的 C4 元数据/哈希仅作历史记录，不得再分发/测试。
- C7 提交后由 CI 重新构建候选包；修复后的候选另行下载、复验（`verify_release.py --allow-unsigned --expected-*`）、启动/UI 验证并更新 `docs/RELEASE_CANDIDATE_0.1.0.md` 与 `release/0.1.0/candidate/`（C8 docs-only 归档）。
- 手动交付给用户的测试包同步替换为修复后的构建（本地验证包若先于 CI 提供，会明确标注“本地修复构建，待 CI 候选替换”）。

## 12. 阶段 11：三栏 SSH 工作台 UI 重构（C8，2026-12-25）

> 需求来源：用户要求参考 Termius/Tabby/FinalShell 的交互方式重新设计 UI（原创视觉），固定三栏布局、左右独立折叠、主机分组 + IP + 命名子会话、主机标签 + 会话标签 + 工具栏 + 深色终端、右侧 SFTP 目录树/文件列表/传输任务；浅色外壳 + 深色终端；中文界面。此为用户新 UI 规格；不删除既有安全/功能要求（仅按新布局重排，并保留批量操作、搜索/排序/收藏、复制/粘贴/查找/过载保护、指纹确认/变更阻断、SFTP 安全语义、日志/恢复/备份/更新/帮助/第三方通知/主题等）。

### 12.1 实现内容

- **后端**：新增 `commands/group_commands.rs`（`list_groups`/`create_group`/`rename_group`/`delete_group`，4 个命令）；`build.rs`、`capabilities/minimal.json` 与 Rust/前端 ACL 测试同步至 **46** 个命令（新增 `allow-list-groups`/`allow-create-group`/`allow-rename-group`/`allow-delete-group`）；沿用 `GroupRepository`（删除分组只移主机到未分组、保留主机；乐观锁冲突）；无新增表/迁移/依赖。
- **左侧主机导航**（`pages/hosts/hostSidebar.ts` + `hostFormDialog.ts`；替代原 `hostListPage.ts`）：
  - 品牌（原创 `>_` SVG 图标 + “Auronex SSH”）/搜索/收藏筛选/新建 SSH 主机/批量/排序/折叠；
  - 树：收藏置顶 → 分组（按名称）→ 未分组；IP 主机节点（地址、名称副标题、状态点、+ 新建会话/编辑/更多）；命名子会话（状态点、重命名/删除；当前会话浅蓝底 + 蓝色文字 + 左蓝条；当前主机浅蓝底）；
  - 分组操作：新建主机到此分组、重命名、删除（确认：主机移入未分组）；主机操作：新建会话/编辑/复制/收藏/删除（确认；删除断开活动会话并清理会话定义）；批量模式：显式勾选、收藏/删除先预览影响并确认；搜索多关键词、6 字段排序升降序；左栏折叠为 52px 图标栏。
  - 主机表单：名称/地址/端口/用户名/分组（支持“＋ 新建分组…”）/标签/收藏；校验与并发冲突提示；复用 `hostForm.ts`。
- **工作区状态**（`stores/workspace.ts` + `workspaceStore.ts`）：命名会话（按主机）、打开的主机标签、当前主机/会话、IP 展开、分组折叠、左右折叠；仅 id/名称/布局持久化到 `localStorage`（`auronex.workspace.v1`），无凭据；损坏/非法/未知主机清洗；删除主机清理引用。
- **中间终端工作区**（`pages/terminal/terminalPage.ts` 重写）：
  - 第一层主机标签（地址 + 状态点 + × + `+` 新建主机）；第二层当前主机会话标签（名称 + 状态点 + × + `+`）；第三层工具栏（连接状态 pill + 消息；重新连接/新建会话/SFTP 文件/广播输入/复制/粘贴/搜索/清屏/更多）；
  - 深色终端 `#111318`、xterm.js 主题（绿/蓝/灰调色板）、等宽字体、每会话独立运行时/查找栏/节流器；空状态含真实感 Shell 示例（标注“示例/连接后显示真实输出”，不冒充已连接）；
  - 多会话独立连接/切换/输出/断连/主机指纹确认与变更阻断/认证提示/重连/断开/关闭会话/关闭主机工作区；广播输入发送到当前主机全部已连接会话；工具栏复制/粘贴/搜索/清屏；当前会话/标签高亮；错误与断开日志入口；`⌘F`/`⌘C`/`⌘V` 沿用安全规则。
- **右侧 SFTP 文件导航**（`pages/sftp/sftpPage.ts` 重写为 `SftpSidebar`）：
  - 标题/主机地址/折叠；上传/下载/刷新/隐藏文件切换；面包屑；目录树懒加载（根 `/`，优先进入 `/home/<username>`）；文件列表（名称/类型/大小/修改时间）；选中/双击进入/双击下载/键盘操作；新建文件夹/重命名/删除；上传（本地路径+远端名；已存在目标拒绝覆盖）/下载；传输任务（状态/进度/取消）；失败/中断/未知/校验失败如实提示；按主机独立保存 SFTP 会话/路径/树缓存；密码仅内存；折叠为 46px 边缘按钮。
- **设置与帮助浮层**（`main.ts`）：左栏底部/`⌘,` 打开；复用 `HelpPage`（帮助/快捷键/检查更新/关于/第三方通知/数据与卸载）；浮层右上角外观切换（浅色/跟随系统/深色；默认 **浅色**，`theme.ts` 默认由 system 改为 light；终端始终深色）；关闭按钮/遮罩/`Esc`。
- **主控制器**（`main.ts` 重写）：三栏装配、数据加载与剪枝、SFTP 请求联动、主机/会话删除清理、特殊状态（启动失败/环境不支持/数据库恢复面板）。
- **样式**（`src/styles.css` 追加三栏设计系统）：左 232px/折叠 52px、右 268px/折叠 46px、中间自适应；浅色外壳 `#edf0f4/#f7f8fa`、深色终端 `#111318`、克制蓝 `#2f6feb`、细边框/轻阴影、无渐变底；保留原帮助/恢复/日志/主题变量/焦点可见/减少动效/高对比度规则；工具栏在窄窗口折叠文字标签为图标（保留 title/aria-label）。
- **测试**：新增/更新 `workspace.test.ts`、`sidebarTree.test.ts`、`threePaneUi.test.ts`；更新 `hostForm.test.ts`、`theme.test.ts`、`helpContent.test.ts`、`stage9Ui.test.ts`、`security_config.test.ts`（46 命令/ACL 清单）；其余纯逻辑测试（find/clipboard/outputGuard/terminalInput/terminalTabs/updateCheck/hostList 等）保留。

### 12.2 实测（本机 macOS arm64，隔离 HOME 调试构建 + 临时探针，探针已移除）

**自动化门禁**

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml` | 0 | **427 passed / 0 failed / 1 ignored**（+6 group 命令测试；+1 ACL 清单测试，46 命令） |
| `cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check` | 0 | 通过 |
| `cargo clippy --all-targets --locked --manifest-path src-tauri/Cargo.toml -- -D warnings` | 0 | 无 warning |
| `pnpm test` | 0 | **16 文件 / 396 passed**（+37：workspace 14、sidebarTree 8、threePaneUi 10、hostForm/security/theme/help 调整） |
| `pnpm build` | 0 | 通过；JS 522.29 kB（gzip 140.29 kB）、CSS 79.20 kB（gzip 15.59 kB） |
| `scripts/run_test_report.py` e2e | 0 | rust 427/0/1、frontend 396/0/0、scripts 256/0/0；passed **1079** / failed 0 / ignored 1 / total 1080；`allPassed=true` |
| SBOM/许可证/通知 `--check` | 0 | 637 组件、582/55/0/0、通知 1,233,708 B（未变） |

**真实运行时探针（临时 `window.__app` + localStorage 输出，已从提交移除）**：在隔离 HOME 下启动 debug 构建，通过真实 IPC 创建分组“开发环境”与两台主机、写入 3 个子标签（标签1/标签2/标签3）并触发渲染，读取 DOM/布局/计算样式：

| 检查 | 结果 |
| --- | --- |
| 1200×768 三栏宽度 | 左 **232** / 中 **700** / 右 **268**（约 58% 中间）；`bodyScrollW=1200` 无横向溢出 |
| 左栏折叠 | 左 **52** / 中 **880** / 右 **268**（`.sidebar-left.collapsed`，4 个图标按钮）；展开恢复 232/700/268 |
| 右栏折叠 | 左 **232** / 中 **922** / 右 **46**（`.sidebar-right.collapsed`）；展开恢复 232/700/268 |
| 品牌/空状态 | 品牌含“Auronex SSH”；空树显示“还没有 SSH 主机 / 新建 SSH 主机”；空工作区显示欢迎 + 示例 Shell（`[root@server ~]# hostname / server / pwd / /root`） |
| 创建后的树/标签 | 树含“开发环境 / 10.10.10.10（Probe Web）/ 标签1 / 标签2 / 标签3 / 10.10.10.11”；主机标签 `10.10.10.10`；子标签 `标签1/标签2/标签3`；active host=1、active session=1 |
| 工具栏 | 9 个按钮：`reconnect, new-session, sftp, broadcast, copy, paste, find, clear, more` |
| 视觉计算值 | 终端背景 `rgb(17,19,24)`（#111318）；当前会话标签/左侧当前会话行背景 `rgb(230,239,255)`（#e6efff）；当前会话未连接时终端区显示“尚未连接/连接会话”+ 示例 |
| SFTP 连接 | 点击“连接 SFTP/工具栏 SFTP”弹出密码对话框：“连接 SFTP / 主机密码（root@10.10.10.10）/ 取消 / 连接 SFTP” |
| 设置与帮助浮层 | 点击左栏底部“设置与帮助”后浮层显示（`hidden=false`），内容含帮助/快捷键/检查更新/关于/数据与卸载；关闭按钮恢复 `hidden=true` |
| 主控制器 | 通过真实 IPC `create_group`/`create_host`/`list_hosts`/`list_groups` 后刷新渲染成功（ACL 46 命令可用） |

### 12.3 未执行/限制（如实）

- **未做真实截图/像素级人工视觉验收**（本机无屏幕录制权限）；布局/样式以上述计算值 + DOM 文本 + 构建产物验证，未做多窗口尺寸/缩放/高 DPI 的截图核对。
- **真实 SSH/SFTP 连接回归未在新 UI 下执行**：连接对话框、主机指纹确认/变更阻断、认证提示、终端复制/粘贴/查找/广播、SFTP 目录树/上传/下载/重命名/删除/任务等沿用原已验证逻辑并迁移到新布局，但本机未对新 UI 做真实服务器端到端连接测试（此前阶段 4–8 的适配器/命令单测与集成测试仍通过）。
- 会话定义/工作区布局在 `localStorage`（不在 DB/备份）；清除 WebView 数据会丢失命名会话（主机/分组仍在 DB）。
- SFTP 隐藏文件默认显示（新 UI 目录树示例含 `.bashrc`/`.profile`；RT-10-06 原“默认关闭”按新设计调整，仍可一键切换）；SFTP 不自动连接（需密码按钮/工具栏触发）；仅密码认证。
- 既有缺口保持：连接配置 profile、SSH config 导入导出、独立测试连接按钮、SFTP 覆盖确认/跳过/另存为、递归传输/拖放、目录内搜索、文件详情/复制路径等；更新检查无正式源；Windows/Linux 真机安装与屏幕阅读器人工验收未做。
- **候选影响**：C4 候选（`66b77d1`，run 51524101291）早于本 UI 重构，不含三栏工作台；C8 提交后由 CI 重建候选（新候选 run/产物见 `docs/RELEASE_CANDIDATE_0.1.0.md` 与最终汇报）；本地测试包同步更新为 C8 构建。


### 12.4 C10 调整（2026-12-25）：子标签命名与 SFTP 拖拽上传

- **子标签命名**：按用户要求移除“系统管理/应用服务/数据库”等示例命名；默认生成 `标签1`、`标签2`…（`DEFAULT_SESSION_NAME="标签"`，`nextSessionName` 无空格），新建/重命名对话框、提示、帮助、README 统一为“子标签/标签N”；IP 下只列出用户实际创建的子标签（不预置任何标签）。
- **SFTP 拖拽上传**：
  - 新增 `services/tauri_api/dnd.ts`（唯一访问 `@tauri-apps/api/webview` 的位置）：用 Tauri v2 `getCurrentWebview().onDragDropEvent` 订阅原生拖拽 `enter/over/drop/leave`（路径 + 物理坐标）；未新增 IPC 命令或 capability 权限（沿用 `core:event:default`）。
  - 新增 `stores/sftpDrop.ts` 纯逻辑：`baseNameOfPath`、`looksLikeDirectoryPath`、`planDroppedUploads`（当前目录已存在同名项跳过不覆盖；同批同名仅第一个；文件夹/空路径/`.`/`..` 跳过并给原因）、`pointInRect`、`toCssPoint`。
  - `sftpPage.ts`：订阅拖拽；仅当**右栏展开**且指针位于右侧面板时显示放置提示（`.sftp-drop-overlay`，虚线蓝框 “释放以上传到 /当前目录/”）；`drop` 时需已连接 SFTP，否则提示先连接；按计划逐个 `sftpUpload(sessionId, hostId, joinRemote(currentPath,name), path)` 入队并 `pumpTasks`，状态提示“已通过拖拽加入 N 个上传任务 / 跳过失败明细”；同名/文件夹不覆盖、不入队；任务完成/失败/未知走既有事件与任务列表；折叠状态/指针在面板外不触发。
  - 帮助新增 `sftp-upload` 主题说明拖拽规则；README/测试说明/帮助同步。
  - 测试：新增 `sftpDrop.test.ts`（纯逻辑 7 项 + 静态接线/样式/帮助 4 项）；`workspace.test.ts` 更新为“标签N”；共新增/调整测试，前端 396→**407** 通过（17 文件）。
- 验证结果（C10 工作区）：Rust 427/0/1；前端 **17 文件 / 407 通过**；脚本 256；e2e **1090 passed / 1 ignored / total 1091**；`pnpm build` 通过（JS 545.05 kB / gzip 145.96 kB，CSS 80.10 kB / gzip 15.74 kB）。CI：C8（`82e5196`，run 51708951055）aarch64 runner 取消→失败；**C9（`48c48c0`，run 51710963127）attempt 1 全绿**，产出新 UI 候选 artifact `release-candidate-0.1.0`（36,086,916 bytes，未含 C10 调整）；C10（`4bb479b`，run 51715361899）CI 重建中；本地测试包为 C10 构建（7,071,074 bytes，SHA-256 `67740cc5…`）。
- 限制：拖拽依赖 Tauri 原生 drag-drop（需在真实桌面窗口验证，探针无法模拟系统级拖拽）；仅支持文件，文件夹暂不支持；拖拽上传不会覆盖同名项（需先删除/重命名远端文件）；`over/enter` 的坐标来自 Tauri 物理像素并按 `devicePixelRatio` 换算，Retina 下已按逻辑坐标判断（本机未做真实拖拽自动化）。

## 13. 阶段 12：连接体验（C11，2026-12-25）——默认 root / 保存密码 / 创建即 SSH 连接 / 复制子标签

> 用户反馈：① 创建/点击后没有直接建立 SSH 通道（要看到真实 SSH 会话）；② 新建主机默认用户应是 root；③ 要能保存密码；④ 创建后默认就 SSH 连接上；⑤ 能用快捷方式直接把“标签1”复制成“标签2”。范围：连接体验与凭据保存，不改变既有无明文回退、指纹门禁、不自动重连等安全约束。

### 13.1 实现

- **默认 root**：新建主机表单默认 `username = "root"`（`stores/hostForm.ts`），占位/帮助/README 同步；已有主机用户名不受影响。
- **保存密码（OS 系统钥匙串）**：
  - 后端新增 `commands/credential_commands.rs`：`save_host_password` / `delete_host_password` 两个 IPC 命令（ACL/build.rs/lib.rs 同步为 **48** 命令）；复用 `adapters/credential_store::KeychainCredentialStore`（macOS Keychain / Windows Credential Manager / Linux Secret Service），前缀 `auronex-remote-access-studio:`，引用 `host/<host_id>`（用户名槽位固定 `password`）；数据库 `hosts.credential_ref` 只存非秘密引用；`HostView` 新增非秘密布尔 `has_saved_password`；无明文回退；错误仅类别文案。
  - `ssh_connect` 新增 `use_saved_password` 可选参数，`sftp_connect` 新增 `use_saved_password` 可选参数：由后端从钥匙串读取密码（不经过前端、不写日志/事件）；未保存/读取失败返回 `no_saved_password`/`credential_unavailable`，前端退回连接对话框并提示；不自动循环重试。
  - 保存时机：用户明确勾选“保存密码到系统钥匙串”（新建主机表单/连接对话框默认展示该选项；仅在连接成功后写入）；未勾选但输入新密码时清除旧的已保存密码；编辑主机可勾选“清除已保存的密码”；删除主机时 `delete_hosts` 清理钥匙串条目；复制主机不继承密码（`copy_host` 保持 `credential_ref=None`）。
  - 密码不写数据库/日志/localStorage；`credential_ref` 非秘密；`CredentialError::is_not_found` 用于幂等清理。
- **创建即 SSH 连接 / 新建子标签自动连接**：
  - 新建主机 `onSaved` → 主控制器 `terminal.autoConnectHost(hostId, credentials)`：确保“标签1”存在并激活，优先使用创建时填写的密码直接连接（并可按勾选保存），否则若 `hasSavedPassword` 用系统钥匙串自动连接，否则打开连接对话框。
  - 新建子标签（左侧 `+`/工具栏/会话 `+`）`connectSession`、点击未连接占位“连接会话”、`重新连接`：有已保存密码则自动连接，否则弹出连接对话框；**断连后不自动重连**（仅用户主动连接/创建/复制时）。
  - 修复连接早期事件丢失：`ssh_connect` 返回 sessionId 之前后端已发出状态/输出/认证提示事件；单连接在途时前端将早期事件归属到唯一在途 key，多连接时暂存并在成功后重放（`inflightKeys`/`pendingEvents`），避免首屏输出/交互式认证提示丢失。
- **复制子标签（标签1 → 标签2）**：
  - `stores/sessionShortcuts.ts` 纯逻辑：macOS `⌘D`（Meta+D），Windows/Linux `Ctrl+Shift+D`；不拦截 `Ctrl+D`（终端 EOF）。
  - 入口：子标签栏复制按钮（`#session-duplicate`）、左侧子标签行复制图标（`data-action="session-duplicate"`）、工具栏“更多”菜单“复制当前子标签”、全局快捷键（终端内由 xterm 自定义键处理，非终端元素由 document 监听，输入框/对话框/浮层内不触发）。
  - 复制逻辑：取当前主机会话列表下一个默认名称（`nextSessionName`，如 标签1 → 标签2），新增独立子标签并自动连接（有已保存密码直接连接，否则连接对话框）。
- **SFTP 使用已保存密码**：`requestConnectForHost` 优先 `sftpConnect(hostId, "", true)` 自动连接；失败/无保存密码时提示并弹出密码框重新输入，不循环重试。
- **帮助/README/测试说明**：帮助 `hosts` 主题补充 root 默认、保存密码、自动连接、复制快捷键（⌘D/Ctrl+Shift+D）；`sftp-upload` 主题补充 SFTP 自动使用钥匙串密码；README/测试说明更新；`savedPasswordUi.test.ts`、`sessionShortcuts.test.ts` 新增。
- **未新增依赖/表/迁移**；命令数 46→48。

### 13.2 实测

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked` | **435 passed / 0 failed / 1 ignored**（+8：credential_commands 保存/读取/删除/引用清理/错误码；ACL 48 命令清单） |
| `cargo fmt --check` / `cargo clippy --all-targets -D warnings` | 通过 |
| `pnpm test` | **19 文件 / 420 passed**（+13：sessionShortcuts 4、savedPasswordUi 9；fixtures 更新 hasSavedPassword/默认 root） |
| `pnpm build` | 通过；JS 555.16 kB（gzip 148.53 kB）、CSS 80.10 kB（gzip 15.74 kB） |
| `scripts/run_test_report.py` | **1111 passed / 0 failed / 1 ignored / total 1112**，`allPassed=true` |
| `scripts` 256 项 / SBOM/许可/通知 `--check` | 通过（无新增依赖） |

**真实运行时验证（临时探针/临时 russh 服务端，已移除）**：
- 真实钥匙串适配器（`KeychainCredentialStore` + 本机 macOS Keychain，非 GUI 进程）：`save/load/delete` 保存、读取（长度一致）、删除均成功；在隔离 `HOME`（无 `Library/Keychains`）下保存失败返回 `KeychainUnavailable`，无明文回退。
- 临时 russh 测试 SSH 服务端（仅测试用 example，非提交内容）：
  - 可见窗口探针（隔离 HOME，未挂 Keychains）：新建主机默认用户 **root**、密码字段/保存勾选存在 → 提交后自动创建 **标签1** → 主机指纹确认对话框 → 信任后 **已连接**（状态 pill、树节点、host/子标签标签均正确；日志仅有 `host_key_unknown` 失败记录，之后无失败）；因隔离 HOME 缺少系统钥匙串，保存密码失败被如实提示“连接成功，但保存/清除密码失败：无法写入系统凭据库，密码未保存”。
  - 隐藏窗口探针（隔离 HOME + 挂载真实 Keychains 目录）：创建主机后写入 `credential_ref = host/<id>`（非秘密引用）与 `hasSavedPassword`、主机密钥已固定（`known_hosts` 有记录），日志出现 `host_key_unknown` 后无后续连接失败；`保存密码`成功（隔离数据库中 credential_ref 非空）。但隐藏窗口下 WKWebView 后台定时器被系统节流/暂停，探针未能在超时内完成“复制按钮/快捷键 → 标签2/标签3 自动连接”的完整 UI 断言；该路径由纯逻辑/静态/后端解析测试覆盖，需人工按测试说明验证。
- 用户真实数据未被修改：探针均在隔离 `HOME` 下运行；真实钥匙串测试条目已删除（探针遗留的测试主机钥匙串条目尝试用 `security delete-generic-password` 清理）；用户真实应用数据目录未触碰。

### 13.3 限制/未验证（如实）
- **Windows Credential Manager / Linux Secret Service 的真实保存/读取未执行**（仅架构层 + 单测/编译；macOS Keychain 已验证）。
- 未签名 app 每次重新构建后代码签名可能变化，macOS 可能再次要求允许访问钥匙串；跨重启读取未做自动化验证（同进程保存/读取已验证；如被拒绝会显示明确错误并退回手动输入，无明文回退）。
- 真实 SSH 端到端在 C11 已用临时 russh 服务端验证“创建主机 → root → 指纹确认 → 自动连接”；**密码保存后跨连接/复制子标签自动读取密码**的完整 UI 流程（及用户真实服务器 `10.151.5.52` 的实际登录）未在本机自动化中完整验证。
- 连接对话框“使用已保存的密码”取消勾选/覆盖保存/清除、SFTP 自动钥匙串连接、编辑主机清除密码、删除主机清理钥匙串等路径以单测/静态测试为主；未做完整 GUI 人工回归。
- 保存密码仅支持密码认证；私钥口令不保存；SFTP 仍仅密码认证；删除/清理失败仅记录稳定事件码并提示，不影响其他功能。
- 候选影响：C10 CI（`4bb479b`，run 51715361899）已全绿；C11 需重新构建候选（见候选记录/最终汇报）。


## 14. 阶段 12：双层授权 + 完全免费方案（C12，2026-12-25/26）

### 14.1 阶段 0 止血（提交 `a1fa784`）
- 新增 `LICENSE`（Auronex Proprietary License，免费专有授权，Copyright (c) 2026 Wylnexus）、`CLA.md`（永久/全球/免版税/可再许可，DCO 不足）、`TRADEMARK.md`（名称与图标商标保留、修改版必须改名）。
- `src-tauri/Cargo.toml` 用 `license-file = "LICENSE"`、`package.json` 用 `SEE LICENSE IN LICENSE`；应用关于页、第三方通知、SBOM/README 去掉“待确认 Q-18”；SBOM/审计/通知重新生成并 `--check` 全绿。
- Q-01~Q-20 全部定版（`docs/OPEN_QUESTIONS.md` v2.0）。

### 14.2 阶段 1 核心拆分（提交 `bce8896`、`96e4290`）
- 新增 workspace member `src-tauri/auronex-core`（`auronex-core` crate，无 Tauri/WebView/UI 依赖、无全局单例）：移入 `adapters/{ssh,sftp,credential_store}`、`domain/`、`security/`、`storage/`、`telemetry/` 与 `runtime.rs`；外壳 `src-tauri/src/commands` 改为调用核心 API 的适配层，`lib.rs` 重新导出核心模块。
- 核心 API v1 冻结草案与 C ABI 头文件骨架见 `docs/CORE_API_V1.md`、`docs/SDK_C_ABI.h`；语言绑定示例选 UniFFI（理由见 CORE_API_V1 §3）。
- **私有核心仓**：`Wylnexus/auronex-core`（private=true），用 `git filter-repo` 从公开仓历史提取核心路径（2 个提交，无 shell/pages/commands 文件），打 tag `core-v0.1.0` 并上传 `libauronex_core_aarch64-apple-darwin.a`（43,263,432 B，SHA-256 `349e5ac2…`）、`libauronex_core_x86_64-apple-darwin.a`（44,803,360 B，SHA-256 `2a26254a…`）与 `SHA256SUMS` 到私有 Release `497415651`。
- **未执行**：Windows x86_64、Linux x86_64 预编译核心库（本机 macOS 无 Windows/Linux C 交叉工具链，`aws-lc-sys` 交叉编译失败）；外壳 CI 尚未改用私有仓只读 token 拉取预编译库（Actions Secrets 中无 token，见 §14.5）。

### 14.3 阶段 2 文档与候选重建
- `docs/SOLO_DEVELOPER_GUIDE.md` 重写为零费用路线（付费签名路线已放弃）；`docs/DISTRIBUTION.md`、`docs/PRIVACY.md`、`docs/STORE_SUBMISSION.md`、`docs/SDK_EULA_DRAFT.md`、`docs/SDK_LICENSE_OPS.md`、`scripts/sdk_license_verify.py` 已落盘。
- 候选包：`release-candidate-0.1.0` 的 CI run 见 `docs/RELEASE_CANDIDATE_0.1.0.md`；C12 提交后 CI 候选需由最新 main 重新构建/归档（见 §14.5）。

### 14.4 阶段 3 零费用分发准备
- `scripts/package_msix.sh` + `scripts/data/AppxManifest.xml`（Store 签名），`scripts/package_macos.sh`（ad-hoc 未公证 DMG），`scripts/package_linux.sh`（DEB/RPM 校验），`scripts/data/{auronex.json,auronex.rb,studio.auronex.remote-access.yml}`（Scoop/Homebrew cask/Flathub 清单），`.github/workflows/ci.yml` 增加 `attest` job（Artifact Attestations，免费）。
- 可自动化验证：`bash -n` 三个脚本通过；`hdiutil verify` C11 DMG 有效；`scripts/package_msix.sh` 的 `makeappx` 打包与 Store 提交、`package_macos.sh` 的 universal DMG、`package_linux.sh` 的 DEB/RPM 元数据需在对应平台产物就绪后执行（**未执行**）。

### 14.5 门禁与未执行项（如实）
- `cargo test --locked --workspace`：**435 passed / 0 failed / 1 ignored**（core 344 + shell 91）；`cargo fmt --check` / `cargo clippy --all-targets -D warnings` 通过；`pnpm test` **19 文件 / 420 passed**；`pnpm build` 通过；`python3 -m unittest discover -s scripts/tests` **256 passed**；`scripts/run_test_report.py` **1111 passed / 1 ignored / total 1112**；SBOM/审计/通知 `--check` 全绿。
- **构建/依赖门禁**：SBOM 637 组件（cargo 536 外部 + npm 101），allowed 582 / review 55 / blocked 0 / unknown 0；Cargo.lock 538 包（537+ auronex-core 本地成员）；通知 1,233,838 B。
- **未执行**：Windows/Linux 核心预编译库打包与上传；外壳 CI 私有仓 token 配置与三平台构建；C12 CI 候选归档与 `verify_release.py` 复验；Microsoft Store / Flathub / Homebrew tap 发布（账号动作）；三平台真机人工验收；macOS universal DMG 与 ad-hoc 签名实际打包；Q-02 性能基准实测；SDK 商用 EULA 律师复审；私钥生成与离线签发演练（文档 SOP 已就绪，私钥不进任何仓库）。

## 15. C13：历史 Bug 条件 → 性质提取与属性/回归测试（2026-12-26）

> 目标：从 §8.5/§8.6/§11 与 verifier5 复验记录中提取“导致问题的条件与应始终成立的性质”；能用属性测试表达的用属性测试（Rust `proptest` 1.x + 前端确定性伪随机），不能合理表达的保留/补充回归测试；先复现旧条件、再验证修复后的实现。

### 15.1 性质提取对照

| 历史缺陷 | 触发条件 | 应始终成立的性质 | 测试形式 |
| --- | --- | --- | --- |
| C7 / §11 ACL 全拒 | `build.rs` 声明清单但 `minimal.json` 权限为空/缺 `allow-*` 或 `core:event:default` | 注册表 ↔ AppManifest ↔ capability 三清单一致；无高权限插件 | **回归测试**（跨文件清单，非随机属性）：`lib.rs::every_registered_command_is_acl_allowlisted`、`security_config.test.ts`、`propertyRegressions.test.ts` ACL 回归 |
| verifier5 M1 / §8.5 指纹验收 | 只比对 SHA-256 不比对算法；`trust_new` 覆盖不同键；`replace_trusted` 无 CAS | 仅算法+指纹完全一致才 `Trusted`；`Changed` 永不 `may_connect`；`trust_new` 拒绝覆盖；替换需精确 `expected_old` | **Rust 属性测试**（`proptest` 64 例/性质）`host_key_gate_never_silently_accepts_changed_key`、`replace_trusted_requires_exact_expected_old_fingerprint` |
| verifier5 认证退避 | 失败计数未按 `Instant` 检查退避窗口 | 窗口内失败必被 `WaitNotElapsed` 拒绝；满窗口后允许 | **Rust 属性测试** `auth_backoff_rejects_failures_before_window` |
| verifier5 keepalive | 发送后未满间隔即计未应答 | `mark_missed` 在满一个间隔前恒返回 false、`missed()==0` | **Rust 属性测试** `keepalive_does_not_count_missed_before_full_interval` |
| RT-05-06/09 复制主机 | 复制继承 `credential_ref`/连接历史 | 复制新 ID 且 `credential_ref=None`、`last_connected_at=None` | **Rust 属性测试** `copied_host_never_inherits_credentials_or_history` |
| RT-07-21/22 输入队列 | 队列无界增长 | 容量常量恒定有界（>0 且 ≤4096） | **Rust 属性测试** `input_queue_capacity_is_bounded_and_positive` |
| L7 / §8.5 空白选区保护 | 有选区但读取为空时误消费按键发 `^C`；复制时 trim/合并空白 | 空/null/undefined 返回 `none`；非空选区原样返回；超阈值才确认；界面 `hasSelection()` 提示不误发 `^C` | **前端属性测试**（250 组随机字符串）+ **回归测试** `propertyRegressions.test.ts` |
| RT-09 粘贴确认 | 多行/超长按阈值未确认直接粘贴 | 分类与行数/字符阈值严格一致 | **前端属性测试**（250 组） |
| RT-08-03/17 查找 | 无匹配越界/旧世代覆盖/不环绕 | 环绕导航在 `[0,count)` 内且 `count` 步回到原点；无匹配恒 -1 | **前端属性测试**（200 组） |
| RT-07-12/13/19 输出安全 | OSC 52 读请求/危险序列/超长行 | 读剪贴板请求必阻断且不写入终端；DCS/APC 剥离；超长行截断保前 4096 字符 | **前端属性测试**（200 组） |
| RT-10-01/23/C10 拖拽上传 | 同名覆盖/同批重复/文件夹上传 | 已存在目标或同批同名不入 accepted；accepted+skipped 总数守恒；目录跳过 | **前端属性测试**（200 组） |
| RT-05-01/02/08 收藏与批量 | 收藏在原分组重复、搜索扩大选择 | 收藏置顶且不重复；所有分组主机 id 集合等于原集合；批量只作用于显式勾选 | **前端属性测试**（100 组）+ 回归 |
| R1/L2/L6/C9/C11 其余 | 页面切换丢提示、资源未释放、批量模式暴露行内操作、连接早期事件丢失 | toast 挂 body、dispose/ResizeObserver 断开、批量隐藏行内操作、inflightKeys/pendingEvents 归属与重放 | **回归测试**（源码契约，`propertyRegressions.test.ts`） |

### 15.2 修复前后验证（先复现旧条件）

- 旧条件复现脚本（`/tmp/verify_old_bug.py`，不入库）验证：旧 ACL 条件 `permissions == []` 现已为 **49 项（48 allow-* + core:event:default）**；`verify()` 同时比对算法与指纹；`classifyCopy` 不含 `.trim()`；`copy_host` 清空 `credential_ref`；`ALL_OLD_CONDITIONS_REPRODUCED_AND_FIX_VERIFIED`。
- 新增依赖：`proptest = "1"`（dev-dependencies，仅测试；SBOM/审计/通知已 `--refresh` 重生成：外部 crates **545** + npm 101 = **646** 组件；allowed 591 / review 55 / blocked 0 / unknown 0；文本覆盖 577/646，缺口 69 如实保留）。
- 新增文件：`src-tauri/auronex-core/tests/property_regressions.rs`（7 项：6 属性 + 1 ACL 回归守卫）、`src/tests/propertyRegressions.test.ts`（6 属性 + 6 回归 = 12 项）。

### 15.3 门禁（2026-12-26 实测）

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked --workspace --manifest-path src-tauri/Cargo.toml` | **442 passed / 0 failed / 1 ignored**（core 344 + property 7 + shell 91） |
| `cargo fmt --all -- --check` / `cargo clippy --all-targets --locked --workspace -- -D warnings` | 通过 |
| `pnpm test` | **20 文件 / 432 passed**（+12） |
| `pnpm build` | 通过 |
| `python3 scripts/run_test_report.py` | **1130 passed / 0 failed / 1 ignored / total 1131**，`allPassed=true` |
| SBOM/审计/通知 `--check` | 全绿 |

## 16. C14：SSH 终端输出 base64 未解码导致乱码（2026-12-26）

### 16.1 现象与根因
- **用户实测反馈**：「输入密码、信任密码之后，没有进入 SSH 对话框，跳出来的是一窜乱码」——实际是已连上 SSH，但终端显示 base64 字符串而非真实 Shell 输出。
- **根因**：后端 `SshManager::emit_output` 发送 `BASE64.encode(PTY bytes)`（`dataBase64`），前端 `terminalPage.ts` 原本用 `terminal.write(decodeOutput(event.dataBase64))`；但在 `e0917c1`（输出节流改造）中被误改为 `runtime.throttle.push(event.dataBase64)`，直接把 base64 文本写入 xterm。此后所有 C8–C13 版本都带此缺陷。
- **教训**：属性/单元测试此前只测了 `decodeOutput` 独立函数，未测「事件 → 节流器 → xterm」链路；真实 SSH 服务端验证（§13.2）只断言了状态 pill 与标签 title，未断言终端文本。

### 16.2 修复
- `src/pages/terminal/terminalPage.ts`：output 事件先 `decodeOutput(event.dataBase64)` 得到原始 PTY 字节，再经每个运行时独立的 `TextDecoder("utf-8", { stream: true })` 流式解码后进入 `OutputThrottle`；保留 OSC 52/危险序列剥离、超长行截断、节流与内存压力保护；末尾 `decoder.decode()` 冲刷残留字节。
- 新增回归测试 `src/tests/terminalOutputDecode.test.ts`（3 项）：① 复现旧条件（base64 直接入节流器产出乱码、不含真实 Shell 文本）；② 修复后按块 base64 解码 + 流式 UTF-8 还原含中文的真实 Shell 输出（含汉字跨块拆分）；③ 源码契约断言 `decodeOutput(event.dataBase64)` 且不再 `throttle.push(event.dataBase64)`。

### 16.3 验证
- 修复前：`vitest run src/tests/terminalOutputDecode.test.ts` **1 failed / 2 passed**（源码契约失败，复现旧问题）。
- 修复后：`pnpm test` **21 文件 / 435 passed**；`pnpm build` 通过；**真实 russh 测试 SSH 服务端探针**（临时 example 与探针已移除，未入库）：创建主机 → 默认 root → 密码 `testpass` → 指纹确认 → `connected=true`、终端文本 `Welcome to Linux\n[root@server ~]# `、`hasRealShell=true`、`isBase64Garbage=false`、状态栏“密码已保存到系统钥匙串”。
- 后续门禁与测试包更新见最终提交记录。

## 17. C15：左侧导航栏只列 IP 地址（2026-12-28）

- **用户要求**：导航栏里面只需要 IP 地址，不要存“标签1/标签2”的信息。
- **实现**：`src/pages/hosts/hostSidebar.ts` 移除 IP 节点展开箭头（`host-toggle`）、子标签行（`session-row`/`session-open`/`session-duplicate`/`session-rename`/`session-delete`）、`+` 新建会话按钮（`host-new-session`）、菜单“新建会话”及全部会话增删改方法；`HostSidebarCallbacks` 移除 `onConnectSession`/`onSessionRemoved`，`main.ts` 同步移除接线。左侧现在只渲染分组/收藏 → IP 主机节点（含状态点、收藏标记、编辑/更多）。
- **保留**：中间工作区的两层标签（主机标签 + 子标签）、子标签栏 `+`/复制按钮、`⌘D`/`Ctrl+Shift+D` 复制子标签、创建即连接、已保存密码自动连接全部保留；工作区状态仍保存在 `localStorage`（仅中间工作区会话定义与布局，左侧不再显示/承载）。
- **测试**：更新 `threePaneUi.test.ts`、`hostForm.test.ts`、`savedPasswordUi.test.ts` 静态契约，断言左侧不再含任何 session 相关 action/DOM，同时保留中间工作区契约；`pnpm test` 21 文件/435 通过，`pnpm build` 通过；README/Store 描述同步。

## 18. C16：按 IP 节点广播输入 + 拖拽上传失效修复（2026-12-28）

### 18.1 按 IP 节点广播
- 用户要求「广播命令要按照 IP 去选择节点广播执行命令」。
- `src/pages/terminal/terminalPage.ts`：`broadcast: boolean` 改为 `broadcastTarget: { hostId: string } | null`；点击工具栏“广播输入”弹出 IP 节点菜单：当前 IP（显示地址与已连接会话数）/ 全部 IP / 关闭广播。`broadcastInput()` 仅向所选 IP 下（或全部 IP）状态为 `connected` 的会话发送输入；工具栏显示“广播中 · <IP> · N 会话”或“广播中 · 全部 IP · N 会话”。
- 帮助与 README 同步；`threePaneUi.test.ts`、`broadcastAndDrop.test.ts` 覆盖。

### 18.2 拖拽上传失效修复
- 用户反馈「没办法拖拽上传文件」。旧实现要求 `tauri://drag-drop` 的坐标经 `devicePixelRatio` 换算后命中右侧面板矩形，否则完全忽略；WKWebView 的坐标原点/缩放与 DOM 不一致时会导致 drop 被吞、无提示。
- `src/pages/sftp/sftpPage.ts`：`handleFileDropEvent` 不再按坐标命中过滤；只要 SFTP 已连接且右栏展开，原生 drop 事件即按当前目录入队 `sftpUpload`（仍经过 `planDroppedUploads` 同名跳过/文件夹跳过/不覆盖）；未连接或右栏折叠显示明确提示；无路径提示“若从浏览器拖入，请改用 Finder 文件”。
- `src/styles.css`：`.sftp-drop-overlay` 改为 `position: fixed; inset: 8px; z-index: 120`，拖动文件到窗口任意位置都能看到放置目标提示。
- 保留 `core:event:default` + `onDragDropEvent` 原生 Tauri 机制，未新增依赖/权限；未做真实 Finder 拖放自动化（需人工验证）。

## 19. C17：精简死代码与重复逻辑（2026-12-28）

> 目标：尝试删除代码库中一半不必要的代码，同时保持全部现有功能与测试覆盖。实际**未达到 50%**：全量代码约 47,000 行中约 45% 为内联单元测试（不得降低测试覆盖），生产代码经静态扫描（死 CSS 规则、未引用导出、未调用 IPC、重复辅助函数）可安全移除的主要是下面这些；更多激进删除会触及已确认功能或测试契约，故不做。

### 19.1 已删除/合并（共 599 行删除 + 27 行新增 = 净减 572 行；另存 2 个共享模块 69 行）

| 类别 | 内容 | 行数 |
| --- | --- | --- |
| 死 CSS | 按 TS/HTML/测试引用扫描移除 41 条无任何引用的规则（旧主机表、旧终端页、旧 SFTP 表、旧批量条、C15 后残留的 session-dot/session-name/tree-toggle 等） | **253** |
| 重复辅助函数 | 5 处重复的 `escapeHtml`/`escapeAttr`/`cssEscape` 合并到 `src/components/html.ts`；`sftpPage.ts` 的 5 个路径辅助合并到 `src/stores/sftpPath.ts`；`recovery/ui.ts` 改为重导出 | **~95** |
| 未调用 IPC | 删除 `sftp_start_next`、`sftp_put_file`、`sftp_get_file` 三个后端命令（`lib.rs`/`build.rs`/`capabilities`/`commands/mod.rs` 同步 48→45）及对应前端 wrapper、专用测试段；保留 `sftp_upload`/`sftp_download`/`sftp_pump` 完整队列实现 | **~190** |
| 重复错误映射 | `commands/sftp_commands.rs::map_client_error` 复用核心 `SftpError` 映射 | ~20 |
| 死代码/导出 | `credential_commands.rs::delete_saved_password_for_deleted_host`、`workspace.ts::makeGroupId`、`hosts.ts` 的 `HOST_COMMANDS`/`GROUP_COMMANDS`/`searchHosts`、`sftp.ts` 的 3 个未用 wrapper | ~45 |

### 19.2 行为差异核对
- 全部已确认功能保留：三栏 UI、IP-only 左栏、中间双层标签与 `⌘D` 复制、默认 root/保存密码/创建即连接、按 IP 节点广播、真实 SSH 输出解码、SFTP 目录树/文件列表/拖拽上传/任务队列、备份恢复/数据库检查/删除数据、手动更新检查、关于与第三方通知、主题、帮助。
- 被删的 3 个 IPC 命令在生产前端零调用（静态扫描确认）；`host_commands.rs::search_hosts` 保留为后端白名单命令（历史契约/测试引用），仅移除前端未用 wrapper。
- ACL 命令数 48→45；`security_config.test.ts` 与 `lib.rs::every_registered_command_is_acl_allowlisted` 同步。

### 19.3 门禁（2026-12-28 实测）
- `cargo test --locked --workspace`：**442 passed / 0 failed / 1 ignored**（删 3 个命令后相应测试断言与日志计数同步，未减少任何测试文件/用例数）；`cargo fmt --check`、`cargo clippy --all-targets -D warnings` 通过。
- `pnpm test`：**22 文件 / 437 passed**；`pnpm build` 通过。
- `scripts/run_test_report.py`：**1135 passed / 0 failed / 1 ignored / total 1136**，`allPassed=true`。
- SBOM/审计/通知 `--check` 全绿（无新增/删除依赖；proptest 仍仅 dev 依赖）。

### 19.4 未执行的更激进删减（如实）
- 未删除 `src/stores/terminalTabs.ts`（236 行，当前生产代码不再引用，仅 16 项既有测试覆盖）：删除它会导致测试覆盖减少，违反“不得降低测试覆盖范围”，故保留。
- 未删除 `scripts/` 的发布脚本套件（6,927 行，各有独立测试与 CI 门禁）、未删任何内联单测（Rust 约 10,966 行、前端测试 5,524 行），因此整体行数无法减半。

## 20. C18：双击 IP 自动 SSH 连接 + 删除最后一个子标签后关闭工作区（2026-12-28）

- **用户反馈**：删除 IP 下所有标签后 IP 工作区未关闭；双击导航栏 IP 后未自动 SSH 连接。
- **实现**：
  - `hostSidebar.ts` 新增 `dblclick` 委托（命中 `.host-row`、排除批量复选框）→ 回调 `onConnectHost(hostId)`；`.host-row` 增加 `data-host-id` 与“双击自动 SSH 连接 <IP>”提示；`main.ts` 接线到 `terminal.autoConnectHost(hostId)`（自动创建/恢复“标签1”，已保存密码直连，否则弹连接框）。
  - `terminalPage.ts::requestCloseSession` 在删除会话后若该主机 `sessionsByHost[hostId]` 为空，调用 `store.closeHost(hostId)` 关闭空主机工作区标签。
- **测试**：新增 `src/tests/doubleClickConnect.test.ts`（3 项，含纯函数行为核对）；`pnpm test` 23 文件/440 通过；`pnpm build` 通过；全量门禁见最终提交记录。
- **C18b 修复**：用户反馈双击 IP 仍不连接。根因：单击 IP 时 `store.openHost()` 触发 `renderTree()` 重建整个 `#host-tree` DOM，浏览器原生 `dblclick` 因两次点击落在不同 DOM 节点而不会触发。改为组件内自建双击判定：`host-open` 点击时记录 `{hostId, at}`，400ms 内同一 `hostId` 再次点击即调用 `onConnectHost(hostId)`（不受 DOM 重建影响）。


## 21. C19：拖拽上传改为 DOM 拖放直传（不依赖原生拖拽事件，2026-12-28）

- **用户反馈**：拖拽文件到窗口后无反应，要求拖拽后直接上传到当前路径。
- **根因**：macOS 上 WKWebView/Tauri 的原生 `onDragDropEvent`（`tauri://drag-drop`）可能不投递到页面（wry 的 `NSDraggingDestination` 未注册拖拽类型，事件被窗口层截获）；前两轮 C10/C16 只修了坐标命中与提示覆盖，实际收不到 drop 事件。
- **修复（双通道）**：保留既有原生通道（`listenFileDrops` → `sftp_upload` 本地路径队列），新增**浏览器 DOM 拖放通道**：
  - `sftpPage.ts`：在 SFTP 侧栏绑定 `dragover`/`dragenter`/`dragleave`/`drop`；`dragover` 强制 `dropEffect=copy` 并显示全窗口放置提示；`drop` 读取 `event.dataTransfer.files`，按当前目录条目名去重（同名跳过不覆盖、同批同名仅第一个），`fileToBase64` 后调用 `sftpUploadBytes` 直传，完成后 `reloadDir` 刷新列表并提示“已通过拖拽上传 N 个文件到 <路径>/：…”。
  - 新 IPC `sftp_upload_bytes(sessionId, hostId, remotePath, fileName, contentBase64)`（`sftp_commands.rs`）：校验绝对路径/文件名/大小（≤64 MiB），目标已存在返回 `sftp_target_changed` 不覆盖；写入 `<目标>.auronex-part`（CREATE|EXCLUDE|WRITE）→ flush/close → 核对临时文件大小 → `rename` 原子改名；`map_sftp_error` 改为 `pub` 供命令层复用。
  - ACL 45→46（`build.rs`/`lib.rs`/`capabilities`/`security_config.test.ts`/`every_registered_command_is_acl_allowlisted` 同步）。
  - 新增 `src/tests/domDropUpload.test.ts`（3 项静态契约）。
- **验证**：`pnpm build` 通过；`pnpm test` 24 文件/443 通过；`cargo test --locked --workspace` 442+7+91 通过；全量门禁与打包见后续记录。真实“从 Finder 拖入”需人工验证（本机无法自动化 OS 拖放）；DOM 通道不依赖原生事件，只要页面收到 `drop` 即可上传。


### 21.1 C19b：拖拽即自动连接 SFTP（2026-12-28）

- **用户要求**：「拖拽的时候不需要 SFTP 连接，拖拽到对话框之后，直接触发 SFTP 的上传」。
- **实现**：`sftpPage.ts` 将 DOM 拖放监听提升到 `document`（窗口任意位置可接收，`dispose` 移除）；`handleDomDrop` 不再要求已连接/右栏展开：有选中主机时调用 `handleDroppedFilesAutoConnect()`，若未连接先 `await requestConnectForHost(hostId)`（已保存密码直连 → 否则弹密码框 → 取消/失败则提示“SFTP 未连接，拖拽上传已取消”），连接成功后自动展开右栏并直接上传到当前目录；无主机时提示“请先选择一台 SSH 主机，再拖拽文件上传”。放置提示文案改为“释放后自动连接 SFTP 并上传到当前目录”。
- **测试**：`domDropUpload.test.ts` 更新为 5 项契约；`pnpm test` 24 文件/444 通过。


## 22. C20：SFTP 文件右键菜单（下载/上传/重命名/删除/刷新，2026-12-28）

- **用户要求**：「SFTP 选择文件之后右键里面有下载按钮」。
- **实现**：`sftpPage.ts` 在文件行上绑定 `contextmenu`：右键时选中该行并调用 `openFileContextMenu(x, y, name, kind)`，在光标位置弹出菜单：**下载文件**（文件夹显示“下载（文件夹暂不支持）”且禁用；复用 `downloadEntry` 的本地路径输入 + 队列下载）、上传文件到此目录、重命名、删除（复用既有确认）、刷新目录；`menu.ts::openMenu` 新增 `options.point` 支持视口坐标定位并自动收敛到窗口内。
- **测试**：新增 `src/tests/sftpContextMenu.test.ts`（3 项）；`pnpm test` 25 文件/447 通过；`pnpm build` 通过；全量门禁见提交记录。


## 23. C21：复选框左对齐 + 主机表单“测试连接”按钮（2026-12-29）

- **用户要求**：① 连接对话框中的“保存密码到系统钥匙串”复选框要与密码框等左对齐，不要居中；② 新建/编辑主机表单增加“测试连接”按钮，与“收藏该主机”左对齐。
- **复选框居中根因**：`.terminal-dialog label { display:flex; flex-direction:column; }` 与 `.checkbox-row { align-items:center }` 叠加，导致复选框行按列布局居中。修复：`.checkbox-row, .terminal-dialog label.checkbox-row, .ui-dialog label.checkbox-row, .host-form label.checkbox-row { flex-direction: row; justify-content: flex-start; text-align: left; }`，复选框 `margin: 0 !important; flex: 0 0 auto`，`.host-form-grid .checkbox-row` 增加 `align-self:start; justify-self:start`。
- **测试连接实现**：
  - 后端新增 `ssh_test_connection(hostId, auth, useSavedPassword)`（`ssh_commands.rs`）：复用 `ssh_connect_for_state_with_store` 完成 TCP/指纹门禁/认证后立即 `state.ssh.disconnect(session_id)`；不新增会话、不写终端/历史、不保存密码；首次连接/指纹变更仍按原策略返回 `host_key_unknown`/`host_key_changed` 阻断；ACL 46→47（`lib.rs`/`build.rs`/`capabilities`/`security_config.test.ts`/`every_registered_command_is_acl_allowlisted` 同步）。
  - 前端 `sshTestConnection` wrapper（`services/tauri_api/ssh.ts`）；主机表单 `hostFormDialog.ts` 底部操作区新增 `#host-form-test`“测试连接”按钮（位于取消右侧、保存左侧，与操作区左对齐），`#host-form-test-status` 显示成功/失败原因（中文）；测试使用表单当前输入值，新建主机时先临时 `createHost` 测试，结束后 `deleteHosts([[tempHost.id, tempHost.updatedAt]])` 清理临时主机；编辑已保存密码主机时可直接用钥匙串密码测试；未输入密码提示“请先输入主机密码”。
  - 样式：`.host-form-actions` / `.host-form-test-status`。
- **测试**：新增 `src/tests/hostFormTestConnection.test.ts`（3 项）；`pnpm test` 26 文件/450 通过；`cargo test --locked --workspace` 442+7+91 通过。

## 24. C22：终端工具栏迁移到右侧导航栏 + 右侧图标缩小（2026-12-29）

- **用户要求**：删除中间子标签下面那一行（连接信息/重连/SFTP/广播/复制/粘贴/搜索/清屏等），全部迁移到右侧导航栏；右侧导航栏图标小一点。
- **实现**：
  - `terminalPage.ts`：移除中间 `#terminal-toolbar` 渲染与点击绑定；`renderToolbar()` 改为回填右侧栏容器 `#right-term-tools.term-actions`（状态 pill + 会话信息 + 9 个紧凑图标按钮，文字仅 `title/aria-label`）；`renderStatusArea()` 改为 `document.querySelector("#terminal-status")`；点击由 `document.addEventListener("click", toolClickHandler)` 委托（仅匹配 `.term-actions` 内 `[data-tool]`，`dispose` 移除）；新增 `mountToolbarIntoRightSidebar()`。
  - `sftpPage.ts`：三种右侧栏模板（无主机/未连接/已连接）在 header 下加入 `<div id="right-term-tools" class="right-term-tools term-actions" hidden>` 容器；`SftpSidebarCallbacks.onAfterRender` 在每次渲染后调用 `terminal.mountToolbarIntoRightSidebar()`（`main.ts` 接线，先创建 terminal 再创建 sftp）。
  - `styles.css`：右侧栏 `.right-term-tools` 纵向布局（状态行 + 换行图标按钮 26×26、图标 13px、隐藏文字；广播提示 10px）；`sftp-head` 40px、标题图标 14px、`sftp-tool` 23px/图标 12px、`sftp-rail` 图标按钮 30×30/图标 14px，整体缩小。
- **测试**：`pnpm test` 26 文件/450 通过；`pnpm build` 通过；全量门禁见提交记录。真实界面布局需重装后人工确认。

## 25. C23：重连/刷新复用进程内已保存密码缓存 + 断开态回车重连 + 右栏缩进后终端工具栏仍可用（2026-12-29）

- **用户要求**：① 刷新/重连之后又要求输入钥匙串密码，要修掉；② 标签断开连接之后，可以按回车键重新连接；③ 图2 的终端工具栏（重连/新建会话/SFTP/广播/复制/粘贴/搜索/清屏/更多）要在右侧导航栏缩进后仍可使用，并能看到对应图标。
- **实现**：
  - **进程内已保存密码缓存（Rust，不落盘）**：`app/state.rs` 的 `AppState` 增加私有 `saved_passwords: Mutex<HashMap<String, CachedSavedPassword>>`（键=主机 id，值=非秘密 `credential_ref` + 密码，仅内存；构造签名不变）。新增 `cached_saved_password` / `remember_saved_password` / `forget_saved_password`。`credential_commands.rs` 新增 `resolve_saved_connect_auth_cached(state, store, host)`：命中且 `credential_ref` 一致时直接构造 `ConnectAuth::Password`，**不再调用钥匙串 `load`**；未命中才读一次并写入缓存。`ssh_commands.rs`（含 `ssh_test_connection`）与 `sftp_commands.rs` 的 `use_saved_password` 分支改用该函数；`save_host_password` 成功后写缓存；`delete_host_password`、`cleanup`（`delete_hosts` 成功删除后）、`update_host`（编辑主机后）立即失效对应缓存。首次读取仍走系统钥匙串（系统可能弹一次授权，不绕过）。
  - **断开态回车重连**：`stores/terminalInput.ts` 新增纯函数 `isPlainEnterKey`（仅无修饰键的 Enter）；`terminalPage.ts` 在 xterm `attachCustomKeyEventHandler` 与 document `keydownHandler` 两处兜底，仅当当前会话 `status === "disconnected"` 时触发 `reconnectOnEnterIfDisconnected`（`enterReconnectGuard` 防重入，`setTimeout(0)` 延后重建避免在 xterm 事件中同步销毁 runtime；有已保存密码走 `beginSavedPasswordConnect`，否则 `openConnectDialog`）；对话框/浮层/输入框/查找栏/已连接终端不拦截；断开状态文案追加“按回车重新连接”。
  - **右栏缩进窄栏**：`sftpPage.ts::renderRail()` 内加入 `<div id="right-term-tools" class="right-term-tools term-actions" role="toolbar" aria-label="终端工具栏" hidden></div>`，`render()` 统一在 rail/panel 渲染后调用 `onAfterRender`（移除 `renderPanel` 内重复回调）→ `terminal.mountToolbarIntoRightSidebar()` 填充；`styles.css` 新增 `.sftp-rail` 可纵向滚动、`.sftp-rail .right-term-tools` 纵向图标列（按钮 30×30、图标 14px、隐藏状态文字/广播提示，保留 9 个工具按钮与 active 态）。
  - `helpContent.ts` 更新：移除“尚未提供独立测试连接按钮”旧句，补充测试连接、进程内密码缓存与系统钥匙串首次授权的说明。
  - 文档：README（布局图、功能概览、连接/终端/右栏折叠/快捷键/隐私/FAQ）。
- **测试**：新增 Rust 单测 `cached_resolution_hits_memory_without_reading_keychain_again`、`cache_never_persists_password_in_state_debug_or_logs`（`credential_commands.rs`，用计数 mock 验证命中缓存后 `load` 次数不增加、引用变化/forget 后重新读取）；新增前端 `terminalInput.test.ts` 的 `isPlainEnterKey` 用例 + `savedPasswordUi.test.ts` 的缓存/回车重连/缩进窄栏工具栏契约。`pnpm test` **26 文件 / 454 通过**；`cargo test --locked --workspace` **344 + 7 + 93 通过（1 ignored）**。

## 26. C24：移除系统钥匙串，密码仅在进程内存中复用（2026-12-29）

- **用户要求**：不能保存系统密码；直接使用服务 IP 连接 SSH；删除所有需要系统密码（系统钥匙串）的代码。
- **实现**：
  - **删除钥匙串代码与依赖**：删除 `src-tauri/auronex-core/src/adapters/credential_store/`（`KeychainCredentialStore`/`MockCredentialStore`/`SecretHandle`）与 `src-tauri/src/commands/credential_commands.rs`（`save_host_password`/`delete_host_password` 命令）；`auronex-core` 移除 `keyring` 依赖并重新锁定 `Cargo.lock`（cargo 组件 545→506）；ACL/lib.rs/build.rs 三处同步（47→45 命令）。
  - **进程内会话密码表**：`AppState` 改为 `session_passwords: Mutex<HashMap<String, String>>`（键=主机 ID，仅内存）。`ssh_connect`/`sftp_connect` 连接成功后记住密码（`remember_session_password`），供本次运行期间重连/刷新/新建子标签/SFTP 自动复用；认证失败、删除主机、编辑主机立即清除（`forget_session_password`）；`use_saved_password` 参数更名为 `use_session_password`，无密码返回稳定错误码 `no_session_password`。数据库 `hosts.credential_ref` 列保留但恒为空（避免迁移风险），`hasSavedPassword` 语义改为“本次运行已记住密码”（由命令层结合 AppState 填充）。
  - **前端**：`hosts.ts` 删除 `saveHostPassword`/`deleteHostPassword` wrapper；`ssh.ts`/`sftp.ts` 参数改名 `useSessionPassword`；连接对话框删除“使用已保存的密码/保存密码到系统钥匙串”复选框（`authFieldsHtml` 简化）；主机表单删除“保存密码到系统钥匙串/清除已保存的密码”复选框；SFTP/SFTP 拖拽自动连接与提示文案全部改为会话密码语义；帮助内容删除全部钥匙串引导（含 OS 凭据保留段）。
  - **测试/门禁同步**：`savedPasswordUi.test.ts` 重写为“会话密码（不使用系统钥匙串）”契约（8 项）；`doubleClickConnect`/`helpContent`/`hostFormTestConnection`/`security_config`（45 命令）更新；Rust 侧 ACL 计数 47→45；`test_release_licenses` 组件计数 545/646/591→506/607/552 并刷新 SBOM/NOTICES/缓存（`generate_sbom.py --refresh` + `generate_notices.py`）。
- **测试**：`run_test_report.py` **1115 passed / 0 failed（rust 409 + frontend 450 + scripts 256），PASS**；`pnpm build`、`cargo fmt --check`、`cargo clippy -D warnings`、许可证三项 `--check` 全绿。

## 27. C25：测试连接直接 SSH 探测，无需先信任主机指纹（2026-12-29）

- **用户要求**：测试链接的时候不需要信任，直接 ssh 去测试。
- **实现**：
  - `auronex-core/src/adapters/ssh/handler.rs` 新增 `SshProbeHandler`（`client::Handler`）：`check_server_key` 直接接受服务端公钥以完成握手，**不读取也不写入 `known_hosts`、不记录信任结果**。正常会话仍由 `SshClientHandler` 执行严格门禁（未知/变更阻断）。
  - `auronex-core/src/adapters/ssh/manager.rs` 新增 `SshManager::test_connection(host_id, auth)`：直接向主机地址/端口发起一次性 SSH 握手与凭据认证，成功即返回（不创建活动会话、不发送会话事件）；`authenticate` / `authenticate_with_agent` / `authenticate_with_agent_client` 改为泛型 `H: client::Handler<Error = russh::Error> + Send`，复用同一套认证与失败退避策略。
  - `ssh_commands.rs::ssh_test_connection` 改为调用 `state.ssh.test_connection`（不再复用 `ssh_connect_for_state`，不触发 `host_key_unknown`/`host_key_changed` 阻断）；支持会话密码；仅记录稳定错误码。
  - `hostFormDialog.ts` 移除“首次连接需要先信任主机指纹/主机密钥已变更”的测试连接提示，改为超时/无法连接的服务 IP 诊断提示；帮助内容与 README 同步。
- **测试**：`handler.rs` 新增 `probe_handler_accepts_unknown_and_changed_keys_without_touching_store`（验证未知与变更密钥探测均接受、不写入/替换 known_hosts、正常处理器仍阻断变更）；`hostFormTestConnection.test.ts` 契约更新。`run_test_report.py` 与全量门禁见提交记录。

## 28. C26：恢复“保存密码”能力——改为应用自管理的本机加密凭据（方案 B，2026-12-29）

- **用户要求**：没有保存密码的按钮，每次连接都要重新输入密码；不是免密登录，要有保存密码的方法；确认方案 B（保存到本机应用数据文件、应用自管加密、非系统钥匙串），重启后也不用重新输入。
- **实现**：
  - 新增 `src-tauri/src/app/credentials.rs`：`SavedCredentialStore` 将 `host_id -> password` 用 **AES-256-GCM** 加密保存到应用数据目录（`credentials.enc`；随机 96 位 nonce、AAD 绑定版本），随机 256 位密钥保存在 `credentials.key`（Unix 0600，原子写入）；损坏/密钥丢失/篡改按“未保存”处理，**不回退明文**；绝不写数据库/日志/事件/localStorage，也不访问 OS 钥匙串。启动时懒加载进内存，写盘成功后才更新内存。
  - `AppState` 保留 C24 的进程内记忆（未勾选保存时本次运行复用），新增本机已保存层：`resolved_password`（已保存优先，其次会话）、`remember_saved_password`、`forget_saved_password`、`clear_saved_passwords`、`has_saved_password`（已保存或本次运行已记住）。
  - 命令层恢复 `save_host_password` / `delete_host_password`（ACL 45→47，`lib.rs`/`build.rs`/`minimal.json`/Rust ACL 测试同步）；`ssh_connect`/`sftp_connect`/`ssh_test_connection` 的 `use_saved_password` 从本机保存或会话缓存解析；认证失败时清除过期密码（使用已保存密码失败会一并删除保存项）；`delete_hosts`/`update_host` 失效规则同步；`delete_local_data` 增加删除本机加密密码文件与预览清单。
  - 前端：`hosts.ts` 恢复 `saveHostPassword`/`deleteHostPassword`；`ssh.ts`/`sftp.ts` 参数恢复 `useSavedPassword`；连接对话框恢复“使用已保存的密码（本机加密）”“保存密码到本机（加密存储，不使用系统钥匙串；下次自动连接）”复选框；新建主机表单恢复“保存密码到本机”，编辑主机恢复“清除已保存的密码”；连接成功/清除后调用 `onHostsChanged()` 刷新主机列表（修复 C24 中 `hasSavedPassword` 陈旧导致每次都要重新输入的问题）；SFTP 失败/提示文案与本机保存语义一致。
  - 文档同步：README、`docs/SECURITY.md` §3、`docs/ADR/ADR-004-credential-store.md`（标注 C26 变更）、`docs/REQUIREMENTS_TRACEABILITY.md` RT-06-04、`docs/PRIVACY.md`、`docs/ARCHITECTURE.md`、`docs/PRD.md`、`docs/TEST_PLAN.md`、`docs/CORE_API_V1.md`、帮助内容（`helpContent.ts`/`helpPage.ts`）。
  - 安全权衡（用户已确认）：密钥与密文同目录、应用自管，只能防误读/普通备份泄露，不能防御能读取同一系统账户文件的攻击者；Unix 权限 0600；删除本地数据会一并删除密码文件；不使用系统钥匙串，因此不会出现 macOS 钥匙串授权弹框。
- **测试**：Rust 新增 `app::credentials::tests` 4 项（AES-GCM 回环且文件无明文、篡改/密钥丢失不降级、空/超长拒绝、清理删除文件）；`savedPasswordUi.test.ts` 重写为 C26 契约（8 项）；`security_config` 命令数 45→47；全量门禁与打包结果见提交记录。

## 29. C27：未连接标签回车直连 + 拖拽自动连接 SFTP 上传到当前路径 + SFTP 单文件列表（2026-12-30）

- **用户要求**：① 标签未连接状态下按回车就能直连；② 拖拽一个文件到标签/终端区域或 SFTP 面板就触发 SFTP 上传，并上传到面板当前路径；③ SFTP 连接后不要上下两个框（目录树 + 文件列表），只显示当前路径下的所有文件。
- **实现**：
  - `terminalPage.ts`：回车连接从仅 `disconnected` 扩展到 `idle`（尚未连接）/`disconnected`/`failed`（任何未连接且非忙碌状态）；`connectOnEnterIfNotConnected` 用 `enterReconnectGuard` 防重入、`setTimeout(0)` 延后连接；有已保存/本次运行记住的密码走 `beginSavedPasswordConnect` 直连，否则 `openConnectDialog`；空状态提示“点击连接会话或直接按回车键连接”，状态栏未连接显示“按回车连接”、失败显示“按回车重试”；对话框/输入框/按钮/查找栏/已连接终端回车不拦截。
  - `sftpPage.ts`：原生拖拽（`handleFileDropEvent`）不再要求“SFTP 已连接且右栏展开”；新增 `handleNativeDroppedUploadsAutoConnect`：未连接先 `requestConnectForHost`（有已保存密码直接连，否则弹密码框），成功后再上传到当前路径；右栏折叠时自动展开；DOM 拖拽通道保持自动连接；覆盖层提示“释放后自动连接 SFTP 并上传到当前目录”。
  - `sftpPage.ts`：已连接面板移除 `sftp-tree`（目录树）及 `renderTree`/`renderDirNode`/`toggleTreeDir`/`openTreeFile`、树缓存 `children`/`expanded` 与树点击/双击处理器；`initialLoad`/`reloadDir`/`refreshAll` 简化为只加载当前路径；`renderPathBar` 新增“上一级”按钮（根目录禁用）；保留面包屑、双击目录进入、右键菜单与所有文件操作。`styles.css` 移除目录树样式、新增 `.sftp-up`。
  - 文档：README、帮助内容（SFTP 单列表/上一级/拖拽自动连接/回车连接）同步。
- **测试**：新增 `src/tests/enterAndSftpPanel.test.ts`（3 项：回车直连、拖拽自动连接上传、单文件列表与上一级）；更新 `threePaneUi`（不再有 sftp-tree）、`broadcastAndDrop`、`sftpDrop`、帮助断言；`pnpm test` 27 文件/453 通过；Rust 320+7+87 通过。

## 30. C28：拖拽上传到准确目标目录 + 右上角上传通知 + 底部实时状态栏与右栏资源监控框（2026-12-30）

- **用户要求**：拖拽文件要上传到指定路径（如当前在 `/data` 就传到 `/data`）；右上角要有通知框显示上传结果；底部状态栏实时显示 CPU%、内存 已用/总量、磁盘%、↑/↓ 网络速率、负载、延迟（毫秒）；右边导航栏也有一个资源监控框显示同样信息。
- **实现**：
  - **后端**：`SshManager` 为每个活动会话保留 `client::Handle`，新增 `exec_capture`（独立只读 exec 通道，不占用 PTY、不污染终端输出）、`current_dir`（通过 `/proc/<pid>/cwd` 或 `lsof` 查询交互式 shell cwd）与 `sample_metrics`（采样 `/proc/stat`、`/proc/meminfo`、`df -Pk /`、`/proc/net/dev`、`/proc/loadavg`、cwd 与往返延迟）；新增 `ssh_current_dir` / `ssh_metrics` 命令（ACL 47→49）。解析为纯函数 `parse_metrics_output`，缺项 None（不伪造数据）。
  - **前端**：`stores/hostMetrics.ts::HostMetricsMonitor` 每 2 秒轮询，差分计算 CPU%、上下行速率，格式化内存/磁盘/负载/延迟；`components/metricsView.ts` 为底部栏 `#metrics-bar` 与右栏资源监控框 `#sftp-metrics` 提供一致文案；`main.ts` 底部栏订阅，`sftpPage.ts` 右栏订阅并仅更新监控框（不重绘文件列表）。
  - **拖拽准确目标目录**：`sftpPage.ts` 记录拖拽落点是否在右侧面板；终端区域拖拽通过 `sshCurrentDir` 确定 shell cwd（如 `/data`），右栏拖拽取 SFTP `currentPath`；放置提示用 `displayDir` 消除 `//`；原生/DOM 双通道用 `claimDrop` 去重；上传完成后 `showTopRightNotice` 显示成功/失败、文件名与目标路径。
  - **右上角通知**：`components/notices.ts` 多条堆叠、5 秒自动消失、可手动关闭。
  - 文档：README、帮助内容与测试说明同步。
- **测试**：Rust 新增 4 项解析单测（Linux /proc 字段、缺项容错、cwd 规范化、采样脚本来源）；前端新增 `metricsAndNotices.test.ts` 7 项（差分计算、格式化、通知/监控/拖拽静态契约）；更新 4 项旧拖拽契约；`pnpm test` 28 文件/460 通过、`cargo test` 324+7+87 通过；全量门禁见提交记录。

## 31. C29：修正当前目录显示与双击导航 + 资源监控改为独立浮动窗口（2026-12-30）

- **用户要求**：当前目录路径错误（底部显示 `当前目录：//`）；无法双击文件夹进入目录下载/上传文件；资源监控要在右侧导航栏里是单独的一个窗口，不要和 SFTP 混在一起（确认方案 C：独立悬浮窗口，底部状态栏保留）。
- **实现**：
  - `sftpPage.ts`：提取导出 `displayDir`（根 `/`、子目录 `/data/`），`reloadDir`/`initialLoad`/`refreshAll`/上传提示统一使用，消除 `//`；单击文件行改为 `selectFileRow` 只更新 `.selected` 类、aria-selected 与重命名/删除按钮状态，**不再调用 `renderPanel()` 重建 DOM**（C18b 同类问题），双击事件可正常触发：双击目录 `navigateTo` 进入、双击文件 `downloadEntry` 下载；右键与键盘选择同样不重建列表。
  - `components/metricsWindow.ts`：独立可拖动浮动监控窗口 `id="metrics-window"`（关闭按钮、订阅 `hostMetricsMonitor`，仅更新窗口内容）；由 `main.ts` 底部状态栏右侧 `#metrics-window-toggle`“资源监控”按钮开关；从 `sftpPage.ts` 的 SFTP 面板中完全移除 `renderMetricsPanelHtml`/`#sftp-metrics` 与订阅，底部实时状态栏保留。
- **测试**：新增 `src/tests/pathClickAndFloatingMetrics.test.ts` 3 项（displayDir 与状态文案、单击不重建/DOM 双击进入与下载、独立浮动窗口契约）；更新 `metricsAndNotices.test.ts` 与 `domDropUpload.test.ts`；`pnpm test` 29 文件/463 通过；全量门禁见提交记录。

## 32. C30：左右导航收起后无残留窄栏，由底部两个按钮弹出（2026-12-31）

- **用户要求**：将左右导航栏缩进全部放到最下面；主对话框左右不残留任何窄栏（红框），都根据底部缩进按钮弹出；底部只有两个缩进按钮，其余工具图标在弹出后的对应导航栏里。
- **实现**：
  - `main.ts`：底部栏只保留 `#bottom-left-toggle`「主机」与 `#bottom-right-toggle`「SFTP」两个缩进按钮 + 实时状态文本；点击切换 `leftCollapsed` / `rightCollapsed`。移除底部“资源监控”按钮。
  - `hostSidebar.ts` / `sftpPage.ts`：删除 `renderRail()`（不再渲染 52px / 46px 窄图标栏），折叠态 `root.innerHTML = ""`。所有工具图标保留在展开（弹出）态面板内；右栏 SFTP 工具栏新增 `data-sftp-action="metrics-window"` 入口调用 `toggleMetricsWindow()`，右栏内仍含 `#right-term-tools`（终端工具栏 9 图标）、上传/下载/刷新/隐藏文件等。
  - `styles.css`：`.sidebar-left.collapsed, .sidebar-right.collapsed { display: none; width: 0; flex-basis: 0; border: 0; }`；弹出态 `position: fixed; bottom: 26px; z-index: 85` 覆盖浮层，主终端始终全宽；底部按钮样式 `.metrics-bar-toggles`。
  - 文档：README、帮助内容同步。
- **测试**：新增 `src/tests/bottomPopoutNav.test.ts` 3 项；更新 `threePaneUi`、`metricsAndNotices`、`pathClickAndFloatingMetrics` 契约；`pnpm test` 30 文件/466 通过；全量门禁见提交记录。

## 33. C31：修复 C30 启动展开态浮层覆盖主界面与设置浮层被遮挡（2026-12-31）

- **用户反馈**：「把项目改崩溃了，检查代码」。日志显示 C30 包启动后数秒即退出（多次重启），并非原生崩溃；定位为前端布局问题：C30 把展开态左右栏改为 `position: fixed` 浮层，但 `WorkspaceStore` 默认/持久化的 `leftCollapsed=false, rightCollapsed=false` 仍让其一启动就同时覆盖主终端；且弹出侧栏 `z-index:85` 高于设置浮层 `z-index:60`，设置浮层被遮挡。
- **修复**：
  - `main.ts::initWorkspace` 创建 store 后强制 `setLeftCollapsed(true)` / `setRightCollapsed(true)`（启动始终左右收起、主终端全宽；会话内仍可用底部两个按钮弹出/收起）；底部按钮通过 `store.subscribe(syncBottomToggles)` 实时同步高亮与 `aria-pressed`；两个按钮缺省态按 `true` 处理。
  - `styles.css` 删除旧的 `.sidebar-left.collapsed{width:52px}` / `.sidebar-right.collapsed{width:46px}` 冲突规则；`.overlay-root{z-index:100}` 高于弹出侧栏 `85`；新增 `.metrics-bar-btn.active` 高亮态。
  - 保持 `defaultWorkspace()` 纯函数契约不变（`false/false`），仅启动层强制收起，避免破坏既有单元测试。
- **测试**：`bottomPopoutNav.test.ts` 新增启动强制收起与层级契约；`run_test_report.py` **1141 passed / 0 failed**，fmt/clippy/许可证检查全绿；测试包已更新。

## 34. C32：欢迎页按参考图重做 + 底部两端纯图标缩进按钮（2026-12-31）

- **用户要求**：打开后主页按参考图显示欢迎页（插画/标题/副标题/Quick Connect 与 Add Connection）；底部栏两端各一个纯图标缩进按钮，左边贴开头、右边对齐右边。
- **实现**：
  - `terminalPage.ts::emptyWelcomeHtml` 改为参考图风格：终端窗口+云朵插画、轨道装饰、“欢迎使用 SSH 终端”标题、副标题、“快速连接”（优先最近连接过的主机，否则新建主机）与“新建连接”按钮；移除欢迎页中的 Shell 示例块；CSS 新增 `.welcome-illustration` 等样式（无渐变）。
  - `main.ts` 底部栏由 `#bottom-left-toggle` / `#metrics-bar-text` / `#bottom-right-toggle` 顺序组成，两个按钮仅含 `chevronsRight` / `chevronsLeft` 图标（无文字），`justify-content: space-between` 使左按钮贴最左、右按钮贴最右；CSS 新增 `.welcome-*`、`.btn-outline`、`.metrics-bar` 两端布局。
- **测试**：新增 `src/tests/welcomeAndBottomBar.test.ts` 2 项；`pnpm test` 31 文件/469 通过；全量门禁见提交记录。

## 35. C33：参考 sshyard，发起连接时左右导航栏自动回收（2026-12-31）

- **用户要求**：双击链接之后左右导航栏没有自动回收，参考 sshyard 软件的 UI 设计（终端优先，连接后侧栏自动收起）。
- **实现**：`TerminalWorkspaceCallbacks` 新增 `onConnectStarted?: () => void`；`terminalPage.ts` 在 `openConnectDialog`（需要输入密码/指纹）与 `beginConnect`（直接连接）两个统一入口通知主控制器；`main.ts::onConnectStarted` 同时 `setLeftCollapsed(true)` 与 `setRightCollapsed(true)`。覆盖双击主机、新建主机自动连接、欢迎页快速连接、未连接回车直连与重连、工具栏重连；单击主机行与 SFTP 拖拽自动弹出右栏不受影响。
- **测试**：新增 `src/tests/autoCollapseOnConnect.test.ts` 3 项；`pnpm test` 32 文件/472 通过；全量门禁见提交记录。

## 36. C34：修复折叠态未同步 `collapsed` class 导致的空白侧栏（2026-12-31）

- **用户反馈**：启动后左侧仍留一大片空白白色区域（截图红框外左侧 232px 空白），要么显示左侧导航栏、要么完全不要导航栏。
- **根因**：C30 折叠态改为清空 `innerHTML` 并依赖 `.sidebar-left.collapsed { display:none; width:0 }`；但 `HostSidebar` 构造函数与 `setData()` 折叠分支只清空内容、**没有给 `#left-sidebar` 加上 `collapsed` class**，CSS 规则未命中，于是保留了 232px 空白。`setLiveStatuses()` 同样未同步。
- **修复**：
  - `hostSidebar.ts`：构造函数按 `store.leftCollapsed` 同步 `collapsed` class；`setData()` 折叠分支加 `collapsed` class、展开分支移除；`setLiveStatuses()` 同步；`render()` 保持 toggle。
  - `main.ts`：`initWorkspace` 启动时同时给 `leftRoot`/`rightRoot` 加 `collapsed` class，确保首帧即隐藏，不依赖异步 render。
- **测试**：新增 `src/tests/collapsedClass.test.ts`；`pnpm test` 33 文件/473 通过；全量门禁见提交记录。

## 37. C35：启动不显示服务器 IP 标签、左右导航栏默认展开、连接后自动收起（2026-12-31）

- **用户要求**：刚打开时不要显示服务器 IP 标签；启动时两边导航栏都显示，连接服务器之后自动缩进。
- **实现**：
  - `workspace.ts` 新增纯函数 `resetOpenWorkspaces(state)`：清空 `openHosts` / `activeHostId` / `activeSessionByHost`，保留 `sessionsByHost`（主机会话定义）、左侧树展开/分组折叠与左右栏折叠状态；幂等。
  - `workspaceStore.ts` 新增 `resetOpenWorkspaces()` 方法并持久化。
  - `main.ts::initWorkspace`：创建 store 后调用 `store.resetOpenWorkspaces()`，启动不再恢复上次主机标签（始终落在欢迎页，不显示服务器 IP 标签）；启动改为 `setLeftCollapsed(false)` / `setRightCollapsed(false)` 并移除左右根节点的 `collapsed` class，两侧导航栏默认展开。
  - `styles.css`：移除 C30 的 `:not(.collapsed)` 覆盖式浮层规则（`position: fixed` / `top:0` / `bottom:26px` / `z-index:85`），展开态恢复为正常占位列；折叠态仍 `display:none; width:0` 完全隐藏；`.app-shell` 高度已按 `calc(100vh - 26px)` 避开底部栏。
  - 保留 C33：`onConnectStarted` 发起连接即 `setLeftCollapsed(true)` / `setRightCollapsed(true)` 自动收起；底部两端纯图标缩进按钮可手动展开/收起。
- **测试**：新增 `src/tests/startupWorkspace.test.ts` 4 项；更新 `bottomPopoutNav`、`collapsedClass`、`autoCollapseOnConnect` 中与启动状态相关的断言；`pnpm test` 34 文件/477 通过；全量门禁见提交记录。

## 38. C36：清理文档/配置漂移、补候选与当前源码差异说明、新增防漂移测试（2026-12-31）

- **背景**：C35 后只读扫描发现若干文档/配置与实现不一致：README 仍写 46px/52px 窄栏、Shell 输出示例、右栏资源监控框、Q-18/Q-05/Q-07/Q-15/Q-20 待确认与“仓库无根 LICENSE”；CORE_API_V1 / ARCHITECTURE / PROJECT_STRUCTURE 仍列 OS 凭据适配器（Keychain/Credential Manager/Secret Service）；Cargo.toml 残留 Keychain 注释；capabilities 描述写 47 个命令而实际 49；DISTRIBUTION / STORE_SUBMISSION / LOCAL_RUN / ADR 索引状态过期；`release/0.1.0/candidate/` 仍对应已作废的 C4 `66b77d1`。
- **修复（仅文档、配置注释与描述，无运行时代码行为变更）**：
  - README：按当前实现修正左/右栏折叠与收起（完全隐藏、无 46px/52px 窄栏）、欢迎页、资源监控入口（右栏图标打开独立浮动窗口）、关于页许可证（Auronex Proprietary License）、Q 项定版状态与发布缺口；新增“候选归档与当前源码不一致”说明与发布前重建要求；ASCII 布局图更新为单文件列表 + 底部两端按钮。
  - CORE_API_V1 / ARCHITECTURE / PROJECT_STRUCTURE / DEPENDENCY_REVIEW / ADR 索引与 ADR-003/004/005/006/008/009/010：移除 OS 凭据适配器/Keychain 描述，标注 C24/C26 方案（应用自管理本机加密文件 AES-256-GCM）与 Q 项定版；CORE_API 说明当前核心以 `src-tauri/auronex-core` workspace 成员存在、对外分发不含核心源码。
  - `src-tauri/Cargo.toml` 删除残留 Keychain 注释；`capabilities/minimal.json` 描述 47→49（与实际 allow-* 数量一致）。
  - DISTRIBUTION / STORE_SUBMISSION / LOCAL_RUN / `scripts/dev-run.sh` 注释：移除系统钥匙串与 SFTP 目录树等过时表述。
  - `docs/RELEASE_CANDIDATE_0.1.0.md` / `docs/RELEASE_CHECKLIST.md`：明确候选产物/元数据仍为 C4（已作废）、当前 HEAD 尚无对应 CI 候选、正式发布前必须由 CI 重新构建归档。
- **测试**：新增 `src/tests/docConsistency.test.ts` 5 项（命令数一致、无钥匙串依赖注释、README 无 46/52px 与无根 LICENSE 表述、CORE_API 无凭据适配器且说明核心位置、候选记录标注 C4/HEAD 差异）；全量门禁见提交记录。
