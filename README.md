# auronex-remote-access-studio

跨平台 SSH 桌面客户端。

- 后端：Rust
- 桌面框架：Tauri（系统 WebView）
- 平台：macOS / Windows / Linux
- 安装包：macOS DMG、Windows MSI、Linux DEB、Linux RPM（每种实测 ≤ 50 MB）

## 开发规则与文档

开发前必须阅读仓库根目录的 [AGENTS.md](AGENTS.md)，它定义了不可违反的需求保护、执行步骤、测试门禁和汇报格式。

产品与工程文档统一放在 [`docs/`](docs/)：

| 文档 | 用途 |
| --- | --- |
| [PRD.md](docs/PRD.md) | 产品需求与已确认功能基线 |
| [ARCHITECTURE.md](docs/ARCHITECTURE.md) | 技术架构与模块边界 |
| [PROJECT_STRUCTURE.md](docs/PROJECT_STRUCTURE.md) | 目录与代码组织规范 |
| [AI_AGENT_RULES.md](docs/AI_AGENT_RULES.md) | 编码与协作规则 |
| [SECURITY.md](docs/SECURITY.md) | 安全要求与验收清单 |
| [TEST_PLAN.md](docs/TEST_PLAN.md) | 测试策略与验收条件 |
| [RELEASE.md](docs/RELEASE.md) | 构建、签名与发布要求 |
| [ROADMAP.md](docs/ROADMAP.md) | 开发阶段与任务顺序 |
| [REQUIREMENTS_TRACEABILITY.md](docs/REQUIREMENTS_TRACEABILITY.md) | 需求→实现→测试追溯矩阵（阶段 0） |
| [DEPENDENCY_REVIEW.md](docs/DEPENDENCY_REVIEW.md) | 关键依赖候选评审（阶段 0） |
| [SUPPORTED_PLATFORMS.md](docs/SUPPORTED_PLATFORMS.md) | 支持平台与架构列表（阶段 0） |
| [OPEN_QUESTIONS.md](docs/OPEN_QUESTIONS.md) | 待确认技术参数清单（阶段 0） |
| [ADR/](docs/ADR/) | 架构决策记录 |

## 当前状态

- 阶段 0（需求与工程基线）：已完成。
- 阶段 1（仓库、Tauri 安全配置和跨平台 CI）：**已由 CI 完成三平台构建与四格式包体实测**（2026-12-22 run 50957457645 全绿）：macOS DMG（arm64 5,588,670 / x64 5,997,398 bytes）、Windows MSI（6,156,288）、Linux DEB（7,321,802）/ RPM（7,328,934），全部 ≤ 50 MB 门禁且产物已上传（未签名，签名/公证属阶段 10）；本机挂载启动冒烟通过；Windows/Linux 安装/启动冒烟未做，阶段 1 未整体关闭。
- 阶段 2（存储/凭据/日志）已起步：`src-tauri` 新增 `storage/`（SQLite + 版本化迁移）、`adapters/credential_store/`（OS 凭据适配器，无明文回退）、`telemetry/`（日志字段白名单与脱敏）；全量 `cargo test` 218 通过 / 0 失败 / 1 ignored，fmt/clippy 门禁通过。
- 阶段 3（领域层）已完成策略与规则层：分组管理、连接 profile 与不可变快照、SSH config 导入导出解析器（含迁移 v2）。
- 阶段 3（UI 接线层）已实现：主机列表页（搜索/排序/收藏/多选批量确认/复制），后端 8 个白名单 IPC 命令（`commands/host_commands.rs`）、领域服务（`domain/host_service.rs`）、迁移 v4（`favorite`/`last_connected_at`）；DTO 不含任何秘密字段，批量操作只作用于显式选择、不被搜索结果或分组扩大。Rust 全量 `cargo test` **195 通过 / 0 失败 / 1 ignored**（传输层后 218），前端 Vitest 85 项通过（含终端查找 31 项、输出防护 15 项），`pnpm build` 通过。
- 阶段 4（SSH 与认证安全）已实现到真实传输层：算法白名单（`security/algorithm_policy.rs` → `adapters/ssh/config.rs` 生成 russh `Preferred`，禁用 ssh-rsa/CBC/SHA-1 MAC）、主机密钥指纹与信任阻断（`security/host_key.rs` + `adapters/ssh/handler.rs`，未知键待确认、变更键阻断）、连接生命周期状态机（`domain/session.rs`）、认证尝试上限与退避（`domain/auth_policy.rs`）、keepalive 固定间隔（`domain/keepalive.rs`）、四种认证方式（密码/私钥引用/SSH Agent/keyboard-interactive，`adapters/ssh/manager.rs`）。russh 0.66.2 已引入（已批准（2026-12-22），ADR-001），真实握手经本地 russh 服务端集成测试验证（2026-12-21）。Rust 全量 `cargo test` **218 通过 / 0 失败 / 1 ignored**。
- 阶段 5（终端）：已收尾——输出洪泛节流/继续接收/丢缓存不断连（RT-07-21/22）、OSC 52 拦截与写确认（RT-07-12）、DCS/PM/APC 危险序列剥离（RT-07-13）、超长行截断标记（RT-07-19/20/23）。起步部分：主机标签 + 终端子标签（xterm.js，scrollback 10,000）、连接对话框（四种认证）、主机指纹确认/变更阻断 UI、keyboard-interactive 提示、粘贴确认、断连保留内容不自动重连；前端 Vitest **87 项通过**，`pnpm build` 通过。
- 依赖：rusqlite 0.44.0 / keyring 4.2.0 / serde 1.0.230 / serde_json 1.0.157 / sha2 0.11.3 / base64 0.23.1 / russh 0.66.2 / russh-sftp 4.0.0 / tokio 1.x 已固定于 Cargo.lock（已批准（2026-12-22）；rand 0.10 仅测试）。
- 阶段 10（发布供应链与候选版本，**未签名候选**）已落地，未新增应用运行时/构建依赖：
  - **SBOM/许可证审计/第三方通知**：`scripts/generate_sbom.py` 生成 CycloneDX 1.5 JSON（`release/0.1.0/sbom.cdx.json`，**637** 组件 = Rust 外部 536 + npm 101）与 `release/0.1.0/license-audit.json`（allowed 582 / review 55 / **blocked 0** / unknown 0）；`scripts/check_licenses.py` 独立重解析 SPDX 表达式并与审计交叉校验；`scripts/generate_notices.py` 生成根 `THIRD-PARTY-NOTICES.md`（1,233,708 bytes；320 份唯一许可/版权文本；文本覆盖 568/637 = 89.2%；缺口 69 均为上游发布包未附 LICENSE 文件，已如实列清单，未编造）；缓存 `scripts/data/` 支持离线复现，`--check` 做漂移门禁（`--refresh` 才联网、本地使用 PyYAML，CI 不调用）。`docs/LICENSE_AUDIT.md` 更新为 v2（替换旧 527 包审计）；应用内"关于 → 查看第三方通知"可查看全文（`third_party_notices` 命令，编译期嵌入，跨平台一致）。
  - **候选发布元数据/校验/测试报告**：`scripts/generate_release_metadata.py` 识别 5 个产物（2×DMG、MSI、DEB、RPM）、计算 SHA-256/大小、执行 50,000,000 bytes 门禁、复制 5 个支撑文件并生成 `release-metadata.json` + `SHA256SUMS`；`scripts/verify_release.py` 自包含只读校验（默认严格模式要求 `signed-notarized` + `approval=approved`；`--allow-unsigned` 仅接受 `unsigned-candidate` 且强制 `publishReady=false`）；`scripts/run_test_report.py` 运行 Rust/前端/脚本测试并输出 `test-report.json`（含套件计数、失败用例标识 `failedCases`、平台/版本/commit；任一套件失败退出 1）。
  - **CI**：`static` job 增加 cargo test、许可证/SBOM/通知漂移门禁与测试报告；新增 `release-candidate` job 下载 5 个构建产物与测试报告，生成并校验 `release-candidate-0.1.0` 候选包（5 个安装包 + SBOM + 审计 + 通知 + 测试报告 + 发布说明 + 元数据 + `SHA256SUMS`）。
  - **签名/公证**：Q-16 证书未配置，CI 不签名/不公证；候选包显式 `unsigned-candidate`、`publishReady=false`、`releaseBlockers=["signing-notarization-pending","human-approval-pending"]`；正式发布前必须完成签名/公证、重算哈希/复验、三平台安装包级验收与人工批准（见 [docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md)、[ADR-009](docs/ADR/ADR-009-sbom-license-policy.md)、[ADR-010](docs/ADR/ADR-010-signing-custody.md)）。
  - **候选发布 0.1.0 实测**（commit `642eac2`，[CI run 51488136584](https://github.com/Wylnexus/auronex-remote-access-studio/actions/runs/51488136584) attempt 3 全绿；aarch64 job 因 GitHub 托管 arm64 runner 排队在 attempt 1/2 被取消、attempt 3 成功）：5 个安装包均 ≤ 50,000,000 bytes——macOS aarch64 DMG **6,268,663**、macOS x86_64 DMG **6,692,052**、Windows x86_64 MSI **6,868,992**、Linux x86_64 DEB **8,023,198**、RPM **8,028,712** bytes；SHA-256/元数据/测试报告归档于 `release/0.1.0/candidate/` 与 CI artifact `release-candidate-0.1.0`；本机下载候选包 `verify_release.py --allow-unsigned` PASS（C1 原始脚本 18 checks；复验加固脚本 21 checks、带 `--expected-commit/run-id/run-attempt` 绑定）、严格模式按预期被签名/审批门禁阻断（4 项）；macOS aarch64 DMG 本机挂载并完成隔离 HOME 启动 + 正常退出（DB/日志/`runtime.marker` 创建、退出清除 marker）冒烟。
  - **阶段 10 门禁**：Rust `cargo test --locked` **420 通过 / 0 失败 / 1 ignored**；前端 `pnpm test` **341 通过（12 文件）**；脚本测试 `unittest discover` **256 通过**（包体门禁 9 + 许可证/SBOM 79 + 发布元数据 91 + 测试报告 77）；`run_test_report.py` e2e：1017 passed / 0 failed / 1 ignored / total 1018；`pnpm build` 通过（JS 447.06 kB / gzip 118.68 kB）；CI 候选包/产物与本地复验记录见 [docs/BUILD_BASELINE.md](docs/BUILD_BASELINE.md) 阶段 10 与 [docs/RELEASE_CANDIDATE_0.1.0.md](docs/RELEASE_CANDIDATE_0.1.0.md)。独立 verifier 复验结论 PASS-WITH-ISSUES（无高危、不阻断候选；中危项=严格模式仅为字段门禁/跨文件绑定不足，已在 C3 加固并如实记录于 ADR-010 与 BUILD_BASELINE §9.5）。
  - **仍未完成（阻断正式发布）**：签名/公证（Q-16）、应用自身许可证与根 `LICENSE`（Q-18）、三平台安装包级安装/启动/回归/卸载与屏幕阅读器人工验收、人工批准（Q-20）、Q-05 法律/复核项确认、Q-15 SBOM 格式确认；正式发布页/回退说明与上一稳定版属阶段 11。
- 阶段 7-8（SFTP）已实现：独立 SFTP 连接（与终端隔离）、路径规范化防 traversal、stale 列表禁写、目录列表/创建目录/重命名/删除（写前重校验）、任务队列（并发上限 4，状态机含 unknown/integrity_failed/interrupted，无自动重试）、**真实分块上传/下载 worker**（进度事件、协作式取消、下载临时文件 + 校验后原子改名、不完整文件保留标记）；前端 SFTP 页面（上传/下载/任务面板）。Rust 全量 `cargo test` **257 通过 / 0 失败 / 1 ignored**。
- 阶段 9（恢复、更新、帮助和平台细节）已实现，**不新增任何 Rust/npm 依赖**：
  - 异常退出恢复：`runtime.marker` 区分正常/异常退出（正常退出清除、崩溃保留），异常启动在恢复面板提示；不恢复 SSH 会话；未完成 SFTP 传输由 `sftp-inflight.json` 记录并在下次启动标记为 `interrupted`，本地 `.auronex-part` 保留、不自动清理/续传（RT-11-14/15）。
  - 本地日志：`logs/auronex.log*` 7 天保留、单文件 1 MiB 轮转、保留 3 个轮转、总量 8 MiB（后三者为候选值 Q-13）；低磁盘写失败时优先清理旧轮转；有界队列后台写入、失败不阻塞 SSH/SFTP；仅记录白名单字段与错误码，不记路径/密码/终端输出；日志查看入口只在恢复面板与终端/SFTP 错误提示出现，清除前确认且不删主机/数据库（RT-11-17/18/20）。
  - 数据库恢复：打开失败（疑似损坏/版本过新/IO/占用）时保留原文件、不自动重建/覆盖，进入恢复模式（占位内存库，业务命令拒绝执行）；用户可只读检查（`PRAGMA integrity_check`）、从本地备份恢复（数据库不可用或完整性检查失败时先保留 `*.pre-restore-<时间戳>` 原文件副本，可用且完整时事务恢复）、重试；创建备份前执行完整性检查（损坏库不产出备份）；帮助页"数据与卸载"提供正常模式只读数据库检查入口；删除本地数据按"尽力而为、数据库最后删"执行，部分失败时如实返回已删除清单与 `incomplete` 标记（RT-11-12/13/16/23）。
  - 手动更新检查：仅用户点击触发；使用系统 WebView 网络栈请求官方 GitHub Releases API（候选源 Q-06），CSP `connect-src` 仅放行 `https://api.github.com`；拒绝一切重定向（`redirect:"error"`，比"仅同 origin"更严格）、`cache:"no-store"`、8s 超时、256 KiB 流式上限（候选 Q-19）；严格校验 schema/长度/SemVer/官方发布页与官方资产 URL/平台兼容性；失败显示短原因、不自动重试；不自动下载/安装/回滚；确认后经系统浏览器打开官方发布页（RT-12-01~09）。
  - 帮助/关于/外部链接：离线帮助与快捷键、指纹与 SFTP 冲突上下文提示、关于页（应用名/版本/许可证（**待确认**，见 Q-18）/官方发布页）、卸载与数据保留说明；所有外部链接先展示完整目标并确认，后端按官方 URL 白名单二次校验后交给系统浏览器（不经 shell、无内嵌浏览器）（RT-12-10/11/12、RT-11-23）。
  - 主题/剪贴板/无障碍：默认跟随系统浅/深色并可切换持久化；仅复制明确选区、无选择不复制全屏（存在选区但读取为空时提示未复制，不误发 ^C）、大选择确认；应用层不 trim/不合并选中文本（**已知限制**：上游 xterm 6 `getSelection()` 会裁剪每行行尾空白单元，已在帮助页与 BUILD_BASELINE 披露）；焦点可见、减少动效、高对比度、窄屏与语义/播报/导航 `aria-current` 改进（RT-09-01~06）。
  - 平台预检：首次运行检查 OS 版本/架构/数据目录可写/WebView；不支持的 OS/架构/不可写目录/缺失 WebView 说明原因并阻止核心连接（候选最低版本：macOS 12、Windows 10 1809、Debian 11+/Ubuntu 22.04+/RHEL 9+/Fedora 38+，待 Q-01 确认，见 ADR-006）（RT-13-01~09）。
  - 阶段 9 门禁：Rust 全量 `cargo test` **419 通过 / 0 失败 / 1 ignored**；前端 `pnpm test` **340 通过（12 文件）**；`pnpm build` 通过；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` 通过（见 [docs/BUILD_BASELINE.md](docs/BUILD_BASELINE.md) 阶段 9 实测记录）。两轮独立 verifier 复验结论均为 PASS-WITH-ISSUES（无高危，不阻断阶段 9）：M1 备份/恢复完整性检查与正常模式检查入口、M2 正常退出未完成传输文案区分、M3 删除部分失败如实报告（含跨页面 toast 让用户看到"部分删除"）及 R1–R9 低危/测试/文档项均已整改，见 BUILD_BASELINE §8.5–§8.6。
  - **仍未确认/未执行**：Q-01 最低版本、Q-06 官方更新源（暂用项目 GitHub Releases API）、Q-13 日志上限、Q-18 应用自身许可证、Q-19 更新响应上限；真实 GUI 崩溃/恢复/更新检查/剪贴板/屏幕阅读器人工验收、Windows/Linux 平台预检实机运行、安装包卸载与签名/公证（阶段 10）均未执行。
- 许可证：Rust 依赖树 527 包已完成初步审计（[docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md)：0 阻断 / 13 组合许可待复核）；CI 工具链已固定 1.100.1。
- 本机 `rustc/cargo` 1.100.1 可用；系统 `node/pnpm` 仍使用 Harness 自带运行时。
- 三平台**构建**与四种安装包体积已由 CI 实测通过（2026-12-22）；**启动/安装冒烟、签名、公证、发布测试**仍未执行，未执行前一律标记「未执行」。

> 本 README 仅描述现状，不把任何未实现、未运行或未验证的内容声明为已完成。阶段 1/2 实测详情见 [docs/BUILD_BASELINE.md](docs/BUILD_BASELINE.md)。
