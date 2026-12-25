# 待确认技术参数与信息缺口（阶段 0）

- 版本：2.0（阶段 12 / C12：全部 Q 项定版——免费专有授权 + 零费用分发 + 私有核心/SDK 预留；详见 §3 定版记录）
- 依据：PRD §19、ARCHITECTURE §19、RELEASE §4、TEST_PLAN §5.4
- 原则：以下参数**不得由实现者默默假设**；必须先提出候选并经确认/基准验证后固化（AGENTS §3.5、AI_AGENT_RULES §2.4）。
- **当前决定（2026-12-25 定版）**：维护者确认**免费专有授权 + 完全免费分发 + 私有核心/SDK 预留**方案（见 §3）。Q-01~Q-20 状态按下表更新；**不再等待用户确认即可推进技术工作**；仅账号/实名/付费类动作需维护者本人执行（Microsoft Store 注册与提交、Flathub 提交、GitHub 私有仓创建等，见 `docs/DISTRIBUTION.md`）。0.1.0 仍为**内部候选**（未签名/未公证/未人工批准），不得写成正式稳定版。
- **定版原则**：全程零费用（不购买 Apple Developer、不购买 Windows 代码签名证书、不买域名/服务器/商标注册、不接入付费或绑卡服务）；核心源码不开源（私有仓 + 预编译二进制）；不伪造签名/测试/哈希/验收结论。

## 1. PRD §19 明确待定

| # | 参数 | 当前已知约束 | 状态 | 处理阶段 |
| --- | --- | --- | --- | --- |
| Q-01 | 最低支持 OS 版本 + 系统 WebView 版本 | macOS/Windows 仅支持仍收安全更新的版本（PRD §13）；Linux 测 Debian/Ubuntu 与 RHEL/Fedora。**阶段 9 已落候选预检值**（`platform::preflight`，待确认后改常量一行）：macOS ≥ 12.0、Windows ≥ 10 build 17763（1809）、Linux Debian ≥ 11 / Ubuntu ≥ 22.04 / RHEL ≥ 9 / Fedora ≥ 38；WebView2 缺失阻止核心连接，Linux WebKitGTK 版本未精确检查 | 已定版（策略式，2026-12-25）；当前及前两个大版本（macOS 13/14/15、Windows 10 22H2+/11、Linux Debian 11+/Ubuntu 22.04+/RHEL 9+/Fedora 38+ 作为现候选下限）；现候选下限已过安全更新期，正式分发时抬升；内部使用不承诺。常量在 `platform::preflight`，正式分发前复核。 | ADR-006 / 阶段 1、9 |
| Q-02 | 性能测试具体毫秒目标、内存预算、允许退化比例 | 查找需记录三平台中位数与高分位（PRD §8.3）；"具体响应目标需在实施阶段设定并经基准验证，不得臆造为已确认指标"（TEST_PLAN §5.4） | 已定版（先实测再定预算，2026-12-25）；不臆造毫秒/内存预算；先做三平台实测基准再定预算与允许退化比例（实测未执行，见 BUILD_BASELINE §14）。 | ADR-007 / 阶段 6 |
| Q-03 | 最终 UI 设计稿与精确尺寸 | 查找栏在终端右上、窄窗适配（PRD §8.2） | 已定版（冻结三栏 UI，2026-12-25）；冻结 C8 三栏工作台 UI（左 232px / 右 268px / 中自适应、独立折叠、浅色外壳 + 深色终端）；后续视觉调整仅作为 bugfix/用户需求变更处理。 | 阶段 6/9 UI 设计 |
| Q-04 | SQLite schema 字段与迁移版本 | 只存引用不存秘密；事务；版本化迁移（PRD §11） | 已定版（接受现 schema，2026-12-25）；接受当前 SQLite schema 与 busy_timeout=2000ms；补迁移/恢复回归（`storage::migrations`/`storage::recovery` 既有测试 + 新增回归记录见 BUILD_BASELINE §14）。 | ADR-005 / 阶段 2 |
| Q-05 | 依赖许可证批准清单与法律审查规则 | 未知/不兼容阻断发布（PRD §15）。**阶段 10 候选政策**（`scripts/check_licenses.py` + `docs/LICENSE_AUDIT.md` v2 + `release/0.1.0/license-audit.json`）：MIT/Apache-2.0/BSD/ISC/Zlib/0BSD/Unlicense/CC0/Unicode/BSL/OpenSSL/MPL-2.0（弱 copyleft，保留声明）允许；未知/缺失/强 copyleft（GPL/AGPL/SSPL 且非可选宽松分支）阻断；AND/WITH/多 OR/选项含 LGPL 列入复核并逐条建议；当前 Rust 536 外部包 + npm 101 包审计结果见 LICENSE_AUDIT v2 | 已定版（接受候选政策自审记录，2026-12-25）；接受候选政策自审：allowed 582 / review 55 / blocked 0 / unknown 0；55 个 review 项按消费侧选择（OR 选 MIT、不采用 r-efi 的 LGPL 分支、MPL-2.0 保留声明不改其文件）；`docs/LICENSE_AUDIT.md` v2 为记录；正式法律审查由维护者决定是否另行进行。 | 阶段 1/10，见 DEPENDENCY_REVIEW、ADR-009 |
| Q-06 | 官方更新源 URL、发布站域名与证书部署 | 严格 HTTPS、同 origin 重定向（PRD §12）。**阶段 9 候选**：官方仓库 `https://github.com/Wylnexus/auronex-remote-access-studio`；更新元数据 `https://api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest`；发布页 `https://github.com/Wylnexus/auronex-remote-access-studio/releases`；CSP `connect-src` 仅放行 `https://api.github.com`（前端系统 WebView 用 OS 信任库验证 TLS；重定向一律拒绝，比同 origin 更严格） | 已定版（GitHub Releases，2026-12-25）；更新源为 GitHub Releases API（`api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest`）；不购买域名/服务器；CSP 仅放行 `api.github.com`。 | ADR-008 / 阶段 9 |

## 2. 其他需确认参数

| # | 参数 | 候选/约束 | 状态 | 处理阶段 |
| --- | --- | --- | --- | --- |
| Q-07 | 50 MB 单位口径 | RELEASE §4：若按十进制 MB 则门槛 50,000,000 bytes；若按 MiB 须在规范中明确；首个正式版前固定，不能超限时临时更改。**阶段 10 现状**：CI/大小门禁/发布元数据/`check_package_size.py`/`generate_release_metadata.py` 均用十进制 MB（`50,000,000 bytes`，`--unit MB --limit 50`）候选口径 | 已定版（十进制 MB，2026-12-25）；50 MB = **50,000,000 bytes**（十进制）；CI/`check_package_size.py`/`generate_release_metadata.py` 统一 `--unit MB --limit 50`。 | ADR-011 / 阶段 1 之前、阶段 10 |
| Q-08 | 前端 UI 技术（React vs 原生 TS）与构建工具 | Tauri 2 方向确定；前端框架待定（ADR-003） | 已定版（关闭，2026-12-25）；前端为原生 TypeScript + Vite（非 React），已落地并通过测试；ADR-003 维持。 | 阶段 1 |
| Q-09 | Rust 工具链版本、目标 triple、CI 构建矩阵 | 本机已装 cargo/rustc 1.100.1；russh 0.66.2 需 MSRV 1.89（实测本机 1.100.1 编译通过） | 已定版（关闭，2026-12-25）；工具链 Rust 1.100.1、Node 24、pnpm 11.28.5；CI 矩阵 macOS arm64/x86_64、Windows x86_64、Linux x86_64。 | 阶段 1 |
| Q-10 | 终端缓冲区/行长/查找工作预算/缓存/内存上限数值 | 默认 scrollback 10,000 行已确认（PRD §7.3）；其余数值待定。**代码内已落候选值**：会话输入队列容量 1024 条（`domain::session::CANDIDATE_INPUT_QUEUE_CAPACITY`，PRD §7 仅要求有界） | 已定版（2026-12-25）；输入队列 1024 条、scrollback 10000 行（已实现并被测试引用）；其余查找/缓存预算随 Q-02 实测确定。 | ADR-007 / 阶段 5、6 |
| Q-11 | 连接超时默认值与 keepalive 间隔 | PRD §6：有合理默认值且可配置 / 固定合理间隔，无具体数值。**代码内已落候选值**：连接超时默认 30s（范围 1–300s，用户可配置，`domain::host_config`）；keepalive 固定 30s 间隔、连续 3 次未应答判定断线（`domain::keepalive`，`CANDIDATE_KEEPALIVE_INTERVAL_SECS` / `CANDIDATE_KEEPALIVE_MAX_MISSED`） | 已定版（2026-12-25）；连接超时默认 30s（范围 1–300s 可配置）；keepalive 30s × 3 次未应答判定断线。 | 阶段 4 |
| Q-12 | 认证尝试次数上限与等待时间 | PRD §6：有上限，无具体数值。**代码内已落候选值**：每会话最多 5 次失败尝试，退避 1s 起按 2 的幂增长、封顶 30s，预算耗尽须开新会话（`domain::auth_policy`，`CANDIDATE_MAX_AUTH_ATTEMPTS` / `CANDIDATE_AUTH_BASE_DELAY_MS` / `CANDIDATE_AUTH_MAX_DELAY_MS`）。**注意**：默认 5 次上限下实际等待为 1s/2s/4s/8s（最大 8s）；30s 为公式上限，仅当策略允许 ≥6 次时生效） | 已定版（2026-12-25）；每会话最多 5 次认证失败，退避 1s 起按 2 的幂增长、封顶 30s；预算耗尽需开新会话。 | 阶段 4 |
| Q-13 | 日志总量上限与单文件大小（默认 7 天已确认） | PRD §11：限制总量与单文件轮转，无具体数值。**阶段 9 候选值**（`telemetry::log_store`，确认后改常量）：单文件 1 MiB（轮转）、保留 3 个轮转文件、总量 8 MiB、默认保留 7 天（PRD 已确认）；低磁盘写入失败时优先清理最旧轮转日志后重试一次 | 已定版（2026-12-25）；单文件 1 MiB × 3 个轮转、总量 8 MiB、保留 7 天；低磁盘优先清理最旧轮转后重试一次。 | 阶段 2/9 |
| Q-14 | 高风险命令分类的具体规则 | PRD §7.2：删除/提权/系统/磁盘/网络；不依赖简单字符串匹配 | 已定版（0.1.x 不做阻断，2026-12-25）；高风险命令（删除/提权/系统/磁盘/网络）在 0.1.x 不做拦截/阻断，仅保留既有输出安全过滤（OSC 52/危险序列）；后续版本再评估。 | 阶段 5 |
| Q-15 | SBOM 格式、许可证政策、归档位置 | PRD §15：正式版本生成并归档。**阶段 10 候选**（ADR-009）：CycloneDX 1.5 JSON；组件=536 Rust 外部 + 101 npm（`purl`/许可/哈希/来源/scope）；归档 `release/0.1.0/sbom.cdx.json`、`release/0.1.0/license-audit.json`、`THIRD-PARTY-NOTICES.md`，并随 CI `release-candidate-0.1.0` 候选包归档；缓存 `scripts/data/` 支持离线复现；`--check` 漂移门禁 | 已定版（CycloneDX 1.5 随版归档，2026-12-25）；SBOM 格式 CycloneDX 1.5 JSON，随版本归档于 `release/<version>/sbom.cdx.json`、`license-audit.json`、`THIRD-PARTY-NOTICES.md` 并随 Release/候选包附带。 | ADR-009 / 阶段 10 |
| Q-16 | 签名/公证证书保管与 CI 权限 | PRD §13、RELEASE §5：凭据不得入库。**阶段 10 候选**（ADR-010）：当前未配置证书，CI 不签名/不公证；候选包显式 `unsigned-candidate`、`publishReady=false`（`candidate=true`），`verify_release.py` 默认严格模式阻断未签名/未批准/`candidate!=false` 包，仅 `--allow-unsigned` 允许候选；严格模式**仅字段/一致性门禁**（校验 commit/run 格式、跨文件 version/commit 绑定、`approved` 必须有 approver+approvedAt、CI `--expected-*` 绑定），不执行真实签名验证且 metadata 自身未签名（手改 metadata 可绕过字段门禁，阶段 11 必须接入真实签名校验并对 metadata/审批做受控绑定）；目标方案为 GitHub Actions Secrets（受保护环境/审批）+ macOS codesign/notarytool/stapler + Windows signtool/受控签名 + 签名后重算哈希/重验。**个人开发者操作步骤/费用/Secrets 清单**见 `docs/SOLO_DEVELOPER_GUIDE.md` §2 | 已定版（零费用签名方案，2026-12-25）；不购买证书；Windows 走 Microsoft Store + MSIX（Store 签名），macOS 为未公证 DMG（ad-hoc `codesign -s -`）+ GitHub Releases + 自建 Homebrew tap，Linux 为 DEB/RPM + Flathub；各包附 SHA256SUMS；公开仓启用 GitHub Artifact Attestations；`verify_release.py` 严格模式如实记录未公证等阻断项。 | ADR-010 / 阶段 10、11 / SOLO_DEVELOPER_GUIDE §2 |
| Q-17 | 205 阶段中缺失的逐字原始确认记录 | PRD §18：当前记录只有摘要，部分中间阶段逐项选择缺失 | 已定版（标记不可恢复不补造，2026-12-25）；205 阶段缺失的逐字原始记录标记为**不可恢复**，不补造；以现有 `REQUIREMENTS_TRACEABILITY.md` + 变更记录为准。 | 追溯补录（不改变当前基线） |
| Q-18 | 应用自身许可证与版权声明 | PRD §12 要求关于页显示许可证、§15 要求安装包/应用内提供适用许可证与第三方通知；仓库目前无根 `LICENSE`，`Cargo.toml` 未声明 `license`。**阶段 10 进展**：第三方组件通知已生成（`THIRD-PARTY-NOTICES.md`，含许可文本/版权行/缺口）并接入应用内"关于 → 查看第三方通知"与候选包；**应用自身许可证仍未确定**，关于页如实显示"待确认"，不臆造许可证。**个人开发者选项（MIT / Apache-2.0 / MIT OR Apache-2.0 / 专有）与逐文件修改清单**见 `docs/SOLO_DEVELOPER_GUIDE.md` §1 | 已定版（免费专有授权 + 商标保留 + SDK 预留，2026-12-25）；应用 = **Auronex Proprietary License（免费专有授权）**，Copyright (c) 2026 Wylnexus，全文见根 `LICENSE`；允许免费使用（含商业环境内部使用）与免费原样转发安装包（附许可证），禁止转售/收费再分发/反编译做竞品/抽取核心当 SDK 出售；修改版必须改名，Auronex 名称与图标商标保留（`TRADEMARK.md`）；外部贡献须签 `CLA.md`（永久、全球、免版税、可再许可，DCO 不足）；核心/SDK = 私有源码 + 二进制商用 EULA 预留（`docs/SDK_EULA_DRAFT.md`，待律师复审）；`Cargo.toml` 用 `license-file = "LICENSE"`、`package.json` 用 `SEE LICENSE IN LICENSE`；关于页/通知/SBOM/README 已同步。 | 阶段 10 / 发布前 / SOLO_DEVELOPER_GUIDE §1 |
| Q-19 | 更新检查响应大小上限、请求超时与发布说明长度上限 | PRD §12 要求限制响应大小和耗时、严格长度校验，无具体数值。**阶段 9 候选值**（`src/services/updateCheck.ts`）：响应 ≤ 256 KiB（流式累计超限即中止）、请求超时 8s、发布说明 ≤ 16,000 字符、资产列表 ≤ 100 项；失败不自动重试 | 已定版（2026-12-25）；更新检查响应 ≤ 256 KiB、请求超时 8s、发布说明 ≤ 16,000 字符、资产列表 ≤ 100 项；失败不自动重试。 | ADR-008 / 阶段 9 |
| Q-20 | 正式发布审批人/批准记录、官方发布渠道与回退策略 | RELEASE §9/§10：人工批准前须展示版本/提交/CI 编号/四包大小与哈希/签名状态/测试结果/许可证与 SBOM/未关闭缺陷/上一稳定版与回退说明；官方发布页统一提供安装包、SHA-256、发布说明、许可证与第三方通知；保留上一稳定版。**阶段 10 候选**：官方发布页暂用项目 GitHub Releases（`github.com/Wylnexus/auronex-remote-access-studio/releases`，与 Q-06 候选一致）；`release-metadata.json` 的 `approval` 字段待人工填写 approved/approver/approvedAt（脚本支持 `--approval-status approved --approver --approved-at`）；首次发布无上一稳定版；最终候选记录见 `docs/RELEASE_CANDIDATE_0.1.0.md`（C4 `66b77d1`，CI run 51524101291）；个人开发者审批/渠道/回退建议见 `docs/SOLO_DEVELOPER_GUIDE.md` | 已定版（2026-12-25）；审批人 = 维护者（Wylnexus）；渠道 = Microsoft Store + GitHub Releases + Homebrew tap / Flathub；保留上一版包与哈希；分平台验收（macOS/Windows/Linux 各自清单，见 `docs/DISTRIBUTION.md` §6）；0.1.0 仍为内部候选，正式发布前需维护者本人完成账号类动作与真机人工验收。 | 阶段 10/11 |

## 3. 处理规则

1. 未确认参数在代码/配置中不得写入伪装成"已确认"的具体数值；如实现必须取值，须在 ADR 中标为候选并注明待基准验证。
2. 性能目标必须通过固定数据集与三平台基准验证后固化（TEST_PLAN §5.4）。
3. 50 MB 单位口径必须在首个正式版本前固定，不能在包体超限时临时更改（RELEASE §4）。
4. 需求行为变化须同步更新 PRD、TEST_PLAN 与追溯矩阵，并登记变更记录（AI_AGENT_RULES §9）。

## 4. 变更记录

| 日期 | 变更 | 原因 |
| --- | --- | --- |
| 2026-12-17 | 建立待确认参数清单 | 阶段 0 要求未知参数明确列出，不默默假设 |
| 2026-12-18 | 阶段 2 补齐：HostRepository（乐观锁冲突检测）与备份/导出/恢复（白名单 JSON、恢复失败保留原数据）实现并验证；busy_timeout=2000ms 候选值不变 | ROADMAP 阶段 2 交付物补齐 | storage/repositories、storage/backup、RT-11-05/10/12/13 状态 | 新增 15 项单测（repositories 7 + backup 8） |
| 2026-12-18 | 阶段 3 领域层实现并验证：连接超时候选值 30s（范围 1–300s）写入 host_config.rs（DEFAULT_TIMEOUT_SECS，Q-11 候选）；groups/connection_profiles 候选 schema 落库（Q-04 补充） | ROADMAP 阶段 3 交付 | domain/host_config.rs、storage/migrations.rs | 新增 25 项单测 |
| 2026-12-18 | 阶段 4 策略层落地 Q-11/Q-12 候选值：keepalive 固定 30s + 连续 3 次未应答判定断线（domain/keepalive.rs）；认证每会话 5 次失败上限、退避 1s→30s 封顶（domain/auth_policy.rs）。两处均以命名常量暴露，确认后改常量一行 | ROADMAP 阶段 4 交付；硬规则要求候选值必须标注待确认 | domain/keepalive.rs、domain/auth_policy.rs | 新增 18 项单测（keepalive 7 + auth_policy 11） |
| 2026-12-19 | Q-10 补充输入队列容量候选 1024；Q-12 注明默认 5 次下实际等待 1/2/4/8s（30s 为公式上限）；keepalive 未应答判定改为满一间隔才计数 | verifier5 复验整改 | domain/session.rs、domain/keepalive.rs、domain/auth_policy.rs | 新增 8 项单测；全量 166 通过 |
| 2026-12-21 | 阶段 4 传输层落地：russh 0.66.2 + tokio 1.x 引入（已批准（2026-12-22），ADR-001）；连接超时仍用 Q-11 候选 30s；认证退避用 Q-12 候选（5 次/1s→30s）；xterm-256color 仅在能力匹配时发送（RT-07-08） | ROADMAP 阶段 4 真实传输交付 | adapters/ssh/、commands/ssh_commands.rs | 新增 23 项单测（含真实 russh 服务端集成测试）；全量 218 通过 / 0 失败 / 1 ignored |
| 2026-12-17 | Q-04/Q-09 状态更新 | 阶段 2 存储模块落地候选 schema 与 busy_timeout=2000ms；本机工具链实测 cargo/rustc 1.100.1（CI 版本仍待固定） |
| 2026-12-23 | 阶段 9：Q-01 落候选预检值（macOS 12 / Win10 1809 / Debian 11+·Ubuntu 22.04+·RHEL 9+·Fedora 38+，`platform::preflight`）；Q-06 落候选更新源（项目 GitHub Releases API + 发布页，WebView 系统 TLS + CSP 单源放行，ADR-008）；Q-13 落候选日志上限（单文件 1 MiB/保留 3 个轮转/总量 8 MiB，7 天已确认）；Q-19 新增候选（响应 256 KiB/超时 8s/发布说明 16,000 字符/资产 ≤100）；Q-18 新增"应用自身许可证与版权声明"待确认（仓库无根 LICENSE，关于页如实标注"待确认"） | ROADMAP 阶段 9 交付；硬规则要求候选值标注待确认、不得伪装已确认 | `platform/preflight.rs`、`services/updateCheck.ts`、`telemetry/log_store.rs`、`commands/app_commands.rs`、ADR-006/008 | 新增 Rust 单测 162 项（全量 419 通过，含两轮复验整改 +4）、前端 253 项（全量 340 通过，含整改 +3）；Q-01/Q-06/Q-13/Q-18/Q-19 待负责人确认后改常量/文档/测试边界 |
| 2026-12-24 | 阶段 10：Q-05 落候选许可证政策（脚本集中策略 + LICENSE_AUDIT v2 + license-audit.json）；Q-15 落候选 SBOM（CycloneDX 1.5 JSON，536 Rust 外部 + 101 npm，归档 `release/0.1.0/` + 通知）；Q-16 落候选签名方案（未配置证书 → 候选 `unsigned-candidate`，严格校验阻断）；Q-18 更新（第三方通知已完成并应用内可见；应用自身 LICENSE 仍待确认，阻断正式发布）；Q-20 新增（发布审批人/渠道/回退策略待确认）；Q-07 注明十进制 MB 候选口径 | ROADMAP 阶段 10 交付；硬规则要求候选值标注待确认、不伪造签名/许可 | `scripts/generate_sbom.py`、`scripts/check_licenses.py`、`scripts/generate_notices.py`、`scripts/generate_release_metadata.py`、`scripts/verify_release.py`、`scripts/run_test_report.py`、`scripts/data/`、`release/0.1.0/`、`THIRD-PARTY-NOTICES.md`、`docs/LICENSE_AUDIT.md`、ADR-009/010 | 见 BUILD_BASELINE §9；SBOM/审计/通知计数与测试结果以实际运行为准 |
| 2026-12-24 | 阶段 10 候选实测：CI run 51488136584（commit `642eac2`，attempt 3）静态检查 + 5 构建 + 候选包 job 全绿；候选 5 包 6,268,663–8,028,712 bytes 均 ≤ 50,000,000；`verify_release.py --allow-unsigned` 本机 PASS、严格模式按预期 FAIL；macOS aarch64 DMG 挂载/启动/正常退出冒烟通过；Q-16 仍为 unsigned、Q-18/Q-20/Q-05/Q-15 仍待确认 | 阶段 10 候选发布验收证据；不改变 Q 状态，仅记录实测与阻断项 | `release/0.1.0/candidate/`、`docs/RELEASE_CANDIDATE_0.1.0.md`、`docs/BUILD_BASELINE.md` §9 | 无代码变更；CI 候选 run 记录见 GitHub Actions |
| 2026-12-24 | 个人开发者指引与使用文档：新增 `docs/SOLO_DEVELOPER_GUIDE.md`（Q-18 许可证选择/逐文件清单、Q-16 macOS/Windows 签名公证步骤/费用/Secrets/CI 改造、Q-05/Q-07/Q-15/Q-20 个人确认方式、执行顺序与禁止事项）；README 重写为使用说明（安装、快速上手、主机/终端/SFTP/备份恢复/数据隐私/故障排除/限制/许可证）；补齐主机新建/编辑/复制/删除 UI 与帮助主题 | 用户要求"如何完成 Q-18/Q-16 + README 使用说明"；不改变 Q-16/Q-18 待确认状态；主机表单复用既有白名单 IPC，不新增后端命令/依赖 | `docs/SOLO_DEVELOPER_GUIDE.md`、`README.md`、`src/stores/hostForm.ts`、`src/pages/hosts/hostListPage.ts`、`src/pages/help/helpContent.ts`、`src/tests/{hostForm,helpContent}.test.ts`、`docs/*` | 新增前端单测 17 项（hostForm 16 + 帮助主题/契约调整；前端 358 通过/13 文件）；主机 CRUD 为 UI 接线，Rust 仍 420 通过；发布候选记录在 C4 CI 后更新 |
| 2026-12-25 | C11：连接体验（默认 root；OS 钥匙串保存密码并用于 SSH/SFTP 自动连接与复制子标签；新建主机/子标签默认自动连接；复制快捷键 ⌘D / Ctrl+Shift+D；删除主机清理钥匙串；ACL 48 命令） | 用户要求直接 SSH 通道、root 默认、保存密码、创建即连接、快捷复制标签1→标签2；不改变 Q 状态；密码仅存储于系统钥匙串（无明文回退） | `credential_commands.rs`、`ssh_commands.rs`、`sftp_commands.rs`、`host_commands.rs`、`hostFormDialog.ts`、`hostSidebar.ts`、`terminalPage.ts`、`sftpPage.ts`、`hosts.ts`、`ssh.ts`、`sftp.ts`、`sessionShortcuts.ts`、`helpContent.ts`、测试/文档 | Rust 435/0/1；前端 420（19 文件）；e2e 1111/1/1112；真实钥匙串适配器验证；临时 SSH 服务端探针验证自动连接/默认 root/指纹确认；复制自动连接完整 UI 待人工验证 |
| 2026-12-25 | 阶段 12 / C12：Q-01~Q-20 全部定版（免费专有授权 + 零费用分发 + 私有核心/SDK 预留）；新增 LICENSE/CLA.md/TRADEMARK.md；`Cargo.toml` 用 `license-file = "LICENSE"`、`package.json` 用 `SEE LICENSE IN LICENSE`；关于页/通知/SBOM 去掉“待确认 Q-18”；Q-01~Q-20 状态更新 | 用户定版方案：零费用、保留商用 SDK 独占权、不伪造、凭据安全；不再等待用户确认技术项 | `LICENSE`、`CLA.md`、`TRADEMARK.md`、`scripts/{license_common,generate_notices}.py`、`src-tauri/Cargo.toml`、`package.json`、`src-tauri/src/commands/app_commands.rs`、`src/pages/help/{helpContent,helpPage}.ts`、`src/services/tauri_api/app.ts`、`src/tests/{helpContent,stage9Ui}.test.ts`、`scripts/tests/test_release_licenses.py`、`README.md`、`docs/*` | 脚本 256 通过；Rust 435/0/1；前端 420（19 文件）；SBOM/审计/通知重新生成并通过 `--check`；`pnpm build` 通过 |
| 2026-12-25 | C10：子标签默认“标签1/标签2…”并移除示例命名；SFTP 右侧面板支持原生文件拖拽上传（同名跳过不覆盖、文件夹暂不支持、需先连接且右栏展开）；帮助新增 `sftp-upload` 主题 | 用户要求调整子标签命名并新增拖拽上传；不改变 Q 状态 | `src/stores/{workspace,sftpDrop}.ts`、`src/services/tauri_api/dnd.ts`、`src/pages/sftp/sftpPage.ts`、`src/pages/help/helpContent.ts`、`src/styles.css`、`README.md`、`docs/*` | 前端 407（17 文件）；Rust 427；脚本 256；拖拽真实操作待人工测试 |
| 2026-12-25 | 阶段 11 三栏 SSH 工作台 UI 重构（C8）：按用户新视觉/交互规格重构左（分组/IP/命名子会话）/中（主机标签+会话标签+工具栏+深色终端）/右（SFTP 目录树+文件列表+任务）三栏与独立折叠；新增 4 个分组 IPC；默认浅色外壳（外观可切跟随系统/深色，终端始终深色）；SFTP 隐藏文件默认显示（设计调整，可切换）；Q-16/Q-18/Q-20/Q-05/Q-07/Q-15 状态不变 | 用户要求重新设计 UI；不改变 Q 待确认状态；候选包需 C8 CI 重建 | `src/main.ts`、`src/styles.css`、`src/pages/*`、`src/stores/*`、`src/components/*`、`src-tauri/src/commands/group_commands.rs`、`src-tauri/build.rs`、`src-tauri/capabilities/minimal.json`、`README.md`、`docs/*` | Rust 427/0/1；前端 16 文件/396；脚本 256；e2e 1079/1/1080；探针布局/样式/交互验证通过 |
| 2026-12-24 | 最终候选 C4（`66b77d1`，CI run 51524101291 attempt 1）复验与归档：`--allow-unsigned --expected-*` PASS 21 checks、严格模式 FAIL 4 项；候选 5 包（6,270,420 / 6,694,033 / 6,868,992 / 8,023,622 / 8,029,639 bytes）与哈希已核对；macOS aarch64 DMG 冒烟通过；`release/0.1.0/candidate/` 与 `release/0.1.0/{sbom,audit}` 更新为 C4 候选副本；C5 docs-only 归档 | 候选记录更新为最终提交；Q-16/Q-18/Q-20/Q-05/Q-15/Q-07 状态不变（仍待确认/阻断正式发布；Q-16/Q-18 操作指引见 SOLO_DEVELOPER_GUIDE） | `release/0.1.0/candidate/*`、`release/0.1.0/{sbom,audit}.json`、`docs/RELEASE_CANDIDATE_0.1.0.md`、`docs/BUILD_BASELINE.md`、`docs/RELEASE_CHECKLIST.md`、`README.md`、`docs/REQUIREMENTS_TRACEABILITY.md` | 无代码/测试计数变化；最终候选复验 21 checks；C5 CI run 见最终汇报 |
| 2026-12-24 | 手动测试发现并修复真实应用不可用：C4 候选包启动后全部 IPC 被 Tauri v2 ACL 拒绝（`startup_status not allowed. Command not found`），显示“核心启动失败”；根因 `build.rs` 仅声明 `app_version`、`capabilities/minimal.json` 权限为空、缺少 `core:event:default`。C7 修复：42 个命令全部列入 `AppManifest` 与 `allow-*`、capability 加 `core:event:default`、新增 Rust/前端 ACL 一致性回归测试、忽略自动生成 permissions；临时探针验证 42 命令全部 ACL 通过、CRUD/事件/UI 正常。C4 候选作废，待 C7 CI 重建候选 | 手动测试反馈“无法使用”；此前验证只覆盖进程启动/正常退出，未验证 IPC/UI（教训已记录）；不改变 Q 状态与需求，仅修复实现缺陷并重建候选 | `src-tauri/build.rs`、`src-tauri/capabilities/minimal.json`、`src-tauri/src/lib.rs`、`src/tests/security_config.test.ts`、`.gitignore`、`docs/*`、`README.md` | Rust 420→**421**（+ACL 回归测试；1 ignored）；前端 358→**359**（security_config 9→10）；脚本 256；修复后 CI 候选 run 见最终汇报 |

## 3. Q 项定版记录（2026-12-25，阶段 12 / C12）

定版方案：**免费专有授权 + 完全免费分发 + 私有核心/SDK 预留**。全部 Q 项状态见 §1/§2 表（已定版）；以下为逐项摘要与实施位置：

| Q | 定版结论 | 实施/影响 |
| --- | --- | --- |
| Q-01 | 策略式「当前及前两个大版本」；现候选下限已过安全更新期，正式分发时抬升，内部不承诺 | `platform::preflight` 常量；`docs/SUPPORTED_PLATFORMS.md` |
| Q-02 | 先实测再定预算，不臆造 | 基准脚本 `scripts/bench_baseline.py`；实测记录待执行（BUILD_BASELINE §14） |
| Q-03 | 冻结三栏 UI | C8 UI 不变；仅 bugfix/用户变更 |
| Q-04 | 接受现 schema 并补迁移/恢复回归 | `storage::{migrations,recovery}` 测试 + BUILD_BASELINE §14 |
| Q-05 | 接受候选政策自审记录 | `docs/LICENSE_AUDIT.md` v2；55 review 项消费侧选择 |
| Q-06 | 更新源 GitHub Releases | `src/services/updateCheck.ts` + CSP 已一致 |
| Q-07 | 50 MB = 50,000,000 bytes | `scripts/check_package_size.py`、CI 环境变量 |
| Q-08/Q-09 | 已落地关闭 | 原生 TS + Vite；Rust 1.100.1/Node 24/pnpm 11.28.5 |
| Q-10 | 队列 1024 / scrollback 10000 | `domain::session`、xterm 配置 |
| Q-11 | 超时 30s、keepalive 30s×3 | `domain::host_config`、`domain::keepalive` |
| Q-12 | 认证 5 次退避 | `domain::auth_policy` |
| Q-13 | 日志 1 MiB×3 / 总量 8 MiB / 7 天 | `telemetry::log_store` |
| Q-14 | 高风险命令 0.1.x 不做阻断 | 仅保留输出安全过滤；后续评估 |
| Q-15 | CycloneDX 1.5 随版归档 | `release/<version>/sbom.cdx.json` + 通知 + 审计 |
| Q-16 | 零费用签名方案 | Microsoft Store MSIX + macOS 未公证 DMG + Linux SHA-256；`docs/DISTRIBUTION.md`、`scripts/package_*.sh` |
| Q-17 | 缺失记录标记不可恢复不补造 | 本文档 + REQUIREMENTS_TRACEABILITY |
| Q-18 | 免费专有授权 + 商标保留 + SDK 预留 | `LICENSE`、`CLA.md`、`TRADEMARK.md`、`docs/SDK_EULA_DRAFT.md`、关于页/通知/SBOM |
| Q-19 | 更新响应 256 KiB / 8s / 16000 字符 | `src/services/updateCheck.ts` |
| Q-20 | 审批人=维护者；渠道=Store+GitHub+Homebrew/Flathub；保留上一版包与哈希；分平台验收 | `docs/RELEASE_CHECKLIST.md`、`docs/DISTRIBUTION.md` §6 |

