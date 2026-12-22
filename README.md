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
- 阶段 7-8（SFTP）已实现：独立 SFTP 连接（与终端隔离）、路径规范化防 traversal、stale 列表禁写、目录列表/创建目录/重命名/删除（写前重校验）、任务队列（并发上限 4，状态机含 unknown/integrity_failed/interrupted，无自动重试）、**真实分块上传/下载 worker**（进度事件、协作式取消、下载临时文件 + 校验后原子改名、不完整文件保留标记）；前端 SFTP 页面（上传/下载/任务面板）。Rust 全量 `cargo test` **255 通过 / 0 失败 / 1 ignored**。
- 许可证：Rust 依赖树 527 包已完成初步审计（[docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md)：0 阻断 / 13 组合许可待复核）；CI 工具链已固定 1.100.1。
- 本机 `rustc/cargo` 1.100.1 可用；系统 `node/pnpm` 仍使用 Harness 自带运行时。
- 三平台**构建**与四种安装包体积已由 CI 实测通过（2026-12-22）；**启动/安装冒烟、签名、公证、发布测试**仍未执行，未执行前一律标记「未执行」。

> 本 README 仅描述现状，不把任何未实现、未运行或未验证的内容声明为已完成。阶段 1/2 实测详情见 [docs/BUILD_BASELINE.md](docs/BUILD_BASELINE.md)。
