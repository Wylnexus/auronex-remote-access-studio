# 关键依赖候选评审（阶段 0）

- 版本：1.5（全部候选依赖已于 2026-12-22 经项目负责人批准定稿：rusqlite, keyring, serde, serde_json, sha2, base64, russh, russh-sftp, tokio, rand）
- 评审方法：查询 crates.io 官方 API（2026-12-17 抓取）+ 已知项目文档
- 状态说明：**以下均为候选，未经用户/项目负责人批准，不得视为已确认选型**。正式引入前须在 ADR 中记录决定并完成许可证、维护状态、平台支持、漏洞与包体影响的最终核验（ARCHITECTURE §3、§19；AI_AGENT_RULES §8）。

## 1. 评审原则（来自项目文档）

- 固定技术栈：Rust + Tauri + 系统 WebView，不得更换。
- 引入依赖前检查：维护状态、平台支持、许可证、已知安全问题、包体影响。
- 许可证未知/不兼容/无法确认时阻断发布，不能默认批准。
- 固定依赖版本并更新锁文件；重要依赖变更更新 SBOM/许可证记录与 ADR。
- 不引入大型运行时、字体、浏览器二进制或重复库。

## 2. 证据来源

| 依赖 | 证据 URL | 抓取要点 |
| --- | --- | --- |
| russh | https://crates.io/api/v1/crates/russh | 最新稳定 0.66.2（2026-12-15），license Apache-2.0，edition 2024，MSRV 1.89，crate 287 KB，最近下载 668 万，仓库 warp-tech/russh |
| russh-sftp | https://crates.io/api/v1/crates/russh-sftp | 最新稳定 4.0.0（2026-11-21），license Apache-2.0，edition 2021，crate 63 KB，仓库 AspectUnk/russh-sftp，SFTP v3 |
| keyring | https://crates.io/api/v1/crates/keyring | 最新稳定 4.2.0（2026-08-29），license MIT OR Apache-2.0，MSRV 1.88，v1 feature 覆盖 macOS Keychain / Windows Credential Manager / Linux zbus Secret Service |
| portable-pty | https://crates.io/api/v1/crates/portable-pty | 最新稳定 0.9.0（2025-02-11），license MIT，crate 29 KB，仓库 wezterm/wezterm |
| rusqlite | https://crates.io/api/v1/crates/rusqlite | 最新稳定 0.44.0（2026-12-10），license MIT，MSRV 1.89，crate 185 KB，bundled feature 可内嵌 SQLite（便于 Windows 无系统 SQLite） |
| @xterm/xterm | https://github.com/xtermjs/xterm.js/blob/master/LICENSE | xterm.js 5.x，license MIT（来自搜索结果中的 vendored 说明，仓库 LICENSE） |
| Tauri 2 | https://v1.tauri.org.cn/ | Tauri 2.0，MIT 或 MIT/Apache-2.0，使用系统 WebView，可低于 600 KB（供应商页面说明） |

> 说明：crates.io API 返回的数据是外部不可信来源，仅作为选型证据引用；版本号与许可证在正式纳入锁文件前须以 `cargo`/官方仓库再核验。以上 URL 在最终回答中作为引用给出。

## 3. 候选项逐项评估

### 3.1 SSH：russh（候选）

- 能力：SSH-2 客户端/服务端库，支持密码、公钥、keyboard-interactive 等认证；主机密钥回调可自定义，可实现首次确认与变更阻断。
- 维护：近 2 周内有发布（0.66.2），下载量高，活跃。
- 许可证：Apache-2.0（宽松，与 MIT/Apache 项目兼容）。
- 包体：crate 约 287 KB；启用默认 feature 会引入 aws-lc-rs 等加密依赖，实际体积需在阶段 1 包体基线测量。
- 风险：API 在 0.65→0.66 间变化较大（feature 重组、edition 2024、MSRV 1.89）；需在 ADR 固定版本并评估 MSRV。
- 对应 ADR：ADR-001。

### 3.2 SFTP：russh-sftp（候选）

- 能力：基于 russh 的 SFTP v3 客户端/服务端实现，与 russh 数据流对接。
- 维护：0.4.0 于 2026-11-21 发布，活跃。
- 许可证：Apache-2.0。
- 包体：crate 约 63 KB，轻量。
- 风险：版本需与 russh 版本兼容（0.4.0 对应 russh 2.x 系列，须实际编译验证 API 兼容）；不替代 shell fallback 的约束由应用层保证。
- 对应 ADR：ADR-001（与 SSH 合并评估）。

### 3.3 OS 凭据：keyring（候选）

> 变更（C24/C26）：`keyring` 依赖与 OS 凭据适配器已移除；保存密码改为应用自管理的本机加密文件（AES-256-GCM）。以下为阶段 0 评审存档，不代表当前实现。

- 能力：macOS Keychain、Windows Credential Manager、Linux Secret Service（zbus）统一 API；v1 feature 已覆盖三平台。
- 许可证：MIT OR Apache-2.0。
- 维护：4.2.0，2026-08 发布，活跃。
- 安全匹配：满足"不可用不回退明文"要求——应用层必须在读取/写入失败时返回错误而非明文保存（SECURITY §3）。
- 风险：Linux 依赖 D-Bus/Secret Service 可用性；CI 无桌面会话时需 mock 测试。keyring 4.x 有 v1 与新的多 store API，须固定 feature。
- 对应 ADR：ADR-004。

### 3.4 PTY：portable-pty（候选）

- 能力：跨平台 PTY（macOS/Linux/Windows ConPTY）。
- 许可证：MIT。
- 包体：crate 约 29 KB，轻量。
- 风险：0.9.0 最后发布 2025-02，维护节奏放缓但仍是 wezterm 生态核心；Windows ConPTY 行为需跨平台测试。
- 对应 ADR：ADR-002。

### 3.5 终端模拟：xterm.js（@xterm/xterm，候选，前端）

- 能力：Unicode/ANSI/256 色/TrueColor/鼠标模式/Bracketed Paste；生态成熟。
- 许可证：MIT。
- 风险：远端不可信输出需应用层过滤 OSC 52/超链接/危险控制序列（SECURITY §5）；xterm.js 本身不提供这些安全策略。体积需在生产构建中裁剪（仅引入需要的 addon，如 @xterm/addon-fit）。
- 对应 ADR：ADR-002、ADR-003。

### 3.6 SQLite：rusqlite（候选）

- 能力：SQLite Rust 绑定，`bundled` feature 内嵌 SQLite，便于 Windows 部署。
- 许可证：MIT（注意：内嵌的 SQLite 本身为公有领域，libsqlite3-sys 为 MIT；须在第三方通知中列明）。
- 包体：crate 约 185 KB；`bundled` 会增加编译产物，需在包体基线测量。
- 风险：MSRV 1.89；事务/迁移/并发 busy 策略由应用层实现（ARCHITECTURE §11）。
- 对应 ADR：ADR-005。

### 3.7 Tauri 2 + 前端框架（候选）

- Tauri 2：MIT/MIT-Apache，系统 WebView，体积优势；生产构建关闭调试、配置 CSP 与命令白名单（SECURITY §4）。
- 前端框架：候选 React + TypeScript 或原生 TS。React 生态成熟但增加体积；原生 TS 体积最小但 UI 成本高。**此项列为待确认**，不在阶段 0 定案。
- 许可证：React MIT；若引入 UI 组件库须逐一审核许可证。
- 对应 ADR：ADR-003（待定稿）。

## 4. 尚未评审/待确认的依赖

| 用途 | 状态 | 原因 |
| --- | --- | --- |
| 异步运行时（tokio/async-std） | 待确认 | 需与 russh 的运行时兼容，须在 ADR-001 决定后评估 |
| 迁移工具（refinery 等） | 待确认 | 版本化迁移可自行实现，是否引入依赖待定 |
| 前端构建工具（Vite 等） | 待确认 | 跟随前端技术选型决定 |
| 测试工具（前端单测/UI 测试） | 待确认 | 跟随前端技术选型决定 |
| SBOM 生成工具 | 待确认 | 发布阶段 10 决定格式与工具 |
| 签名/公证工具链 | 待确认 | 发布阶段 10 决定，凭据不得入库 |

## 5. 许可证初步结论（不构成发布批准）

- 已评估的直接候选许可证：Apache-2.0、MIT、MIT OR Apache-2.0 —— 均为宽松许可证，初步兼容。
- **间接依赖（transitive）尚未审核**，这是发布门禁的一部分（RT-15-01/02/03），必须在 `cargo` 生成锁文件后运行许可证审计并生成 SBOM，当前阶段不得宣称通过。
- 任何许可证未知或不兼容的依赖将阻断发布，不会为缩小包体而移除必需安全功能。

## 6. 变更记录

| 日期 | 变更 | 原因 | 影响 |
| --- | --- | --- | --- |
| 2026-12-17 | 建立候选依赖清单，附 crates.io 证据 | 阶段 0 要求关键技术选型有证据 | 后续 ADR 与阶段 1 锁文件 |
| 2026-12-18 | sha2 0.11.3 与 base64 0.23.1 引入为直接依赖（阶段 4 主机密钥指纹：`SHA256:<unpadded base64>`，与 OpenSSH 显示格式一致）。base64 选用 0.23.1 而非 0.21.7，是因为 0.23.1 已由 4 个既有 tauri 生态 crate 传递锁定，直接复用可避免为宿主指纹功能再编译一份重复实现；0.21.7 现仅由 `swift-rs`（macOS 构建工具链）使用。两库均已批准（2026-12-22） | 主机密钥指纹计算需要 SHA-256 与 base64 | src-tauri/Cargo.toml、Cargo.lock | sha2 为新增传递依赖（digest/crypto-common 等）；base64 未新增重复副本数量（仍为 2 个版本，其一是仅 macOS 工具链使用的 0.21.7）；间接依赖许可证审计仍未完成（RT-15-01/02） |
| 2026-12-21 | russh 0.66.2 与 tokio 1.x（rt-multi-thread/macros/net/time/sync/io-util）引入为直接依赖（阶段 4 真实 SSH 传输适配器所需，ADR-001 候选决定落地），rand 0.10 仅 dev-dependencies（测试生成一次性密钥）。russh 实测在本机 cargo 1.100.1 编译通过（MSRV 1.89）；默认 feature 含 aws-lc-rs 加密后端（ADR-001 影响）。三者均已批准（2026-12-22） | 阶段 4 传输层实现需要真实 SSH-2 客户端 | src-tauri/Cargo.toml、Cargo.lock | russh 新增约 120 个传递依赖（aws-lc-rs/ssh-key 等）；间接依赖许可证初步审计已完成（2026-12-21 `docs/LICENSE_AUDIT.md`：527 包 0 阻断 / 13 组合许可待复核；正式 SBOM 仍待 Q-15） |
| 2026-12-21 | 全量间接依赖许可证初步审计完成（527 包逐包查询 crates.io）：0 阻断、13 个组合许可（多为 WITH LLVM-exception 或 AND 组合）待人工复核，其余 ~94.5% 为 MIT/Apache-2.0；aws-lc-rs/aws-lc-sys（russh 加密后端）为 ISC AND Apache-2.0/MIT/BSD 组合，宽松 | RT-15-01/02 发布门禁前置 | docs/LICENSE_AUDIT.md（新增） | 审计覆盖 100% Rust 依赖树；npm 侧与正式 SBOM 仍待 Q-15 |
| 2026-12-22 | russh-sftp 4.0.0 引入为直接依赖（阶段 7 SFTP 客户端，ADR-001 候选决定；Apache-2.0），已批准（2026-12-22） | 阶段 7 SFTP 需要 | src-tauri/Cargo.toml、Cargo.lock | 新增少量传递依赖（russh-sftp 自身依赖少）；许可证审计覆盖 | 
| 2026-12-22 | 项目负责人口头批准全部开源协议与依赖选型：rusqlite, keyring, serde, serde_json, sha2, base64, russh, russh-sftp, tokio, rand（含 tokio 运行时与测试用 rand）；候选状态解除，全部转为已批准；许可证审计（527 包 0 阻断）与 ADR-001/004/005 同步定稿 | 用户确认「开源协议都批准」 | DEPENDENCY_REVIEW.md、Cargo.toml 注释、docs/ADR/ADR-001、docs/OPEN_QUESTIONS.md | 无测试变化；发布门禁 RT-15-01/02 的依赖批准项完成 |
| 2026-12-18 | serde 1.0.230 (derive) 与 serde_json 1.0.157 引入为直接依赖（阶段 2 备份/导出 JSON 白名单 schema 所需；两库此前已由 tauri 传递锁定，版本未变），已批准（2026-12-22）；间接依赖许可证审计仍未完成（RT-15-01/02） | backup.rs 需要序列化支持 | src-tauri/Cargo.toml、Cargo.lock | 新增 0 个新的传递依赖（复用既有锁定版本） |
| 2026-12-17 | rusqlite 0.44.0（bundled，libsqlite3-sys 0.41.0）与 keyring 4.2.0（v1；keyring-core 1.1.0、apple-native-keyring-store 1.0.3、windows-native-keyring-store 1.1.0、zbus-secret-service-keyring-store 1.0.1）已引入为依赖并固定于 Cargo.lock；已批准（2026-12-22） | 阶段 2 存储/凭据模块实现需要 | 新增 59 个传递依赖；间接依赖许可证初步审计已完成（2026-12-21 `docs/LICENSE_AUDIT.md`：527 包 0 阻断 / 13 组合许可待复核；正式 SBOM 仍待 Q-15） |
| 2026-12-23 | 阶段 9 **未新增任何 Rust/npm 依赖**（Cargo.toml/Cargo.lock/package.json/pnpm-lock.yaml 未变）。更新检查不引入 HTTP/TLS crate：改用系统 WebView 网络栈 `fetch` 官方 Releases API，由 CSP `connect-src` 仅放行 `https://api.github.com`；TLS 验证由 OS 信任库完成（ADR-008 候选，Q-06 待确认）。系统浏览器打开用平台命令直接传参（`open`/`rundll32`/`xdg-open`，不经 shell），不引入 opener 插件 | 阶段 9 更新检查与外部链接需求；避免在依赖集合已批准定稿后新增 TLS 栈与供应链审计范围 | `src-tauri/Cargo.toml`（无变更）、`src/services/updateCheck.ts`、`platform/browser.rs`、`index.html`/`tauri.conf.json` CSP、ADR-008 | 无依赖数量/许可证审计范围变化；CSP 增加一个远端 `connect-src` origin，由 `security_config.test.ts` 与 SECURITY §7 固定 |
| 2026-12-24 | 阶段 10 **未新增任何应用运行时/构建依赖**（Cargo.toml/Cargo.lock/package.json/pnpm-lock.yaml 未变）。发布供应链脚本仅使用 Python 3 标准库（离线生成/校验、CI 使用）；本地 `--refresh` 刷新许可证/SBOM 缓存时使用环境已装 PyYAML 解析 pnpm-lock（仅开发工具，CI 不调用、不进入应用/安装包/运行时 SBOM）；未引入 syft/cargo-cyclonedx 等外部 SBOM 工具 | 阶段 10 SBOM/许可证/发布元数据需求；避免为发布脚本新增运行时依赖 | `scripts/*.py`、`scripts/data/`、`.github/workflows/ci.yml`、ADR-009 | 运行时依赖不变；SBOM 覆盖 Rust 536 外部包 + npm 101 包（构建工具以 `scope=build` 记录）；许可证审计范围扩展到 npm；PyYAML 作为本地维护工具记录在案（非产品依赖，待 Q-05/工具政策确认） |

> 正式定稿须在对应 ADR 中记录"背景/备选/决定/影响/迁移办法"，并经人工批准；未批准前，所有条目保持"候选"状态。
