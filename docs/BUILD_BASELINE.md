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
