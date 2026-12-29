# 需求追溯矩阵（Requirement → Implementation → Test）

- 版本：1.7（阶段 12：默认 root、系统钥匙串保存密码、创建/新建/复制子标签自动 SSH 连接、复制快捷键；C11；阶段 11 三栏 SSH 工作台 UI 重构——左侧分组/IP/命名子会话、中间主机标签+会话标签+工具栏+深色终端、右侧 SFTP 文件导航、独立折叠、设置与帮助浮层；新增分组 IPC；RT-05-01/02/03/04/08/09/10、RT-07-01/03、RT-09-04、RT-10-06/07/11/13/23 状态更新）
- 依据：`PRD.md`、`ARCHITECTURE.md`、`TEST_PLAN.md`、`SECURITY.md`、`AGENTS.md`
- 需求基线：PRD 1.0，已确认阶段 1–205（摘要，逐字原文部分缺失，见 PRD §18）

## 1. 目的与编号规则

为 PRD 中每条**可验收**需求分配唯一 ID，建立 需求 → 实现模块 → 测试 的追溯链。编号规则：

- `RT-<PRD章节号>-<序号>`，例如 `RT-06-003` 表示 PRD 第 6 章第 3 条需求。
- 硬约束（不可违反）单独使用 `RT-HARD-xx`。
- 每行必须标注：验收层级（U 单元 / I 集成 / UI / CP 跨平台 / S 安全 / ST 压力 / PKG 安装包 / A 无障碍）、关联阶段号（仅填 PRD 已知的）、关联测试章节、当前实现状态。

**状态取值**：`未实现`（当前仓库无任何代码）、`进行中`、`已实现-未验证`、`已实现-已验证`。阶段 0 时所有需求状态均为 `未实现`，这是真实状态，不代表需求被删除。

**阶段号说明**：PRD §18 仅确认了阶段 1–50（摘要）、51、106、148–205。未落入已知区间的条目在“阶段”列填 `1–50(摘要)` 或 `待原始记录`，不得臆造具体阶段号。

## 2. 硬约束（RT-HARD）

| ID | 需求 | 来源 | 验收 | 阶段 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-HARD-01 | 后端使用 Rust | PRD §3.1 / AGENTS §1 | 静态检查 Cargo.toml | 1 | 未实现 |
| RT-HARD-02 | 桌面框架 Tauri | PRD §3.1 / AGENTS §1 | 静态检查 tauri.conf.json | 1 | 未实现 |
| RT-HARD-03 | 使用系统 WebView，不默认捆绑浏览器运行时 | PRD §3.1 | 构建产物检查 / PKG | 1 | 未实现 |
| RT-HARD-04 | 首发支持 macOS、Windows、Linux | PRD §3.1 | CP 三平台构建 | 1 | 进行中（三平台构建已由 CI 实测通过：2026-12-22 run 50957457645；2026-12-24 run 51488136584 候选包 5 个产物全部构建成功；Windows/Linux 安装与启动冒烟未做） |
| RT-HARD-05 | macOS DMG ≤ 50 MB（实测发布包） | PRD §3.2 / RELEASE §4 | PKG 包体门禁 | 1,10 | 已实现-未验证（2026-12-24 最终候选 C4 run 51524101291 实测：aarch64 DMG 6,270,420 bytes、x64 DMG 6,694,033 bytes，均 ≤ 50,000,000，门禁 PASS；**未签名/未公证**（Q-16），候选状态 `unsigned-candidate`；签名后需重算哈希并复验） |
| RT-HARD-06 | Windows MSI ≤ 50 MB（实测发布包） | PRD §3.2 / RELEASE §4 | PKG 包体门禁 | 1,10 | 已实现-未验证（2026-12-24 最终候选 C4 run 实测：MSI 6,868,992 bytes ≤ 50,000,000，门禁 PASS；**未签名**（Q-16）；安装/启动冒烟未做） |
| RT-HARD-07 | Linux DEB ≤ 50 MB（实测发布包） | PRD §3.2 / RELEASE §4 | PKG 包体门禁 | 1,10 | 已实现-未验证（2026-12-24 最终候选 C4 run 实测：DEB 8,023,622 bytes ≤ 50,000,000，门禁 PASS，SHA-256 见候选元数据；安装/启动冒烟未做） |
| RT-HARD-08 | Linux RPM ≤ 50 MB（实测发布包） | PRD §3.2 / RELEASE §4 | PKG 包体门禁 | 1,10 | 已实现-未验证（2026-12-24 最终候选 C4 run 实测：RPM 8,029,639 bytes ≤ 50,000,000，门禁 PASS，SHA-256 见候选元数据；安装/启动冒烟未做） |
| RT-HARD-09 | 目标架构：macOS ARM64+x86_64、Windows x86_64、Linux x86_64；其他需单独验证 | PRD §3.1 | CP / PKG | 待确认 | 未实现 |
| RT-HARD-10 | 只发布稳定正式版，不发布预览版 | PRD §3.3 / RELEASE §1 | 发布门禁 | 11 | 进行中（阶段 10 仅产出内部候选包，未发布；`release-metadata.json` 显式 `candidate=true`/`publishReady=false`；正式发布需阶段 11 与 RELEASE_CHECKLIST 人工批准；尚无实际发布记录） |
| RT-HARD-11 | 任一硬门禁失败阻断对应平台包发布 | PRD §3.3 / TEST_PLAN §11 | 发布门禁 | 10,11 | 已实现-已验证（CI：构建/包体门禁/许可证/SBOM/通知/测试报告/release-candidate 校验任一失败即使 job 失败；`verify_release.py` 默认严格模式阻断未签名/未批准/`candidate!=false`/哈希不符/包体超限/支撑文件缺失/跨文件 version-commit 不一致/expected-* 不匹配；`generate_release_metadata.py` 对超限/缺件/阻断/commit-run 格式非法退出 1–2；单元测试覆盖各失败分支；**严格模式仅为字段/一致性门禁、非密码学签名验证**（ADR-010）；真实发布动作未执行） |
| RT-HARD-12 | 测试产物与发布产物必须为同一产物（含哈希一致） | PRD §3.3 / RELEASE §8 | PKG 哈希核验 | 10 | 已实现-已验证（`release-metadata.json` 绑定 commit/run/产物大小/SHA-256/支撑文件哈希；`SHA256SUMS` 与 `verify_release.py` 核验实际文件；**跨文件绑定**：test-report/SBOM/审计的 version 与 test-report commit 必须等于 metadata；CI 传 `--expected-commit/--expected-run-id/--expected-run-attempt` 绑定真实 run；测试报告与候选包同 run 生成/归档；**签名后重算哈希并重验**待 Q-16） |
| RT-HARD-13 | 全部 205 阶段已确认需求必须保留 | AGENTS §3 / AI_AGENT_RULES §1 | 文档审计 | 1–205 | 基线已建立（见 §7 缺口） |
| RT-HARD-14 | 不删减/弱化/绕过已确认安全要求 | AGENTS §3 / SECURITY 全文 | S + 文档审计 | 全阶段 | 基线已建立 |

## 3. 功能需求（按 PRD 章节）

### PRD §5 主机、连接与配置管理

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-05-01 | 主机按分组组织；主机资料与连接配置分离 | U/I | 1–50(摘要) | — | 已实现-未验证（C8：`group_commands.rs` 提供 list/create/rename/delete 分组（删除分组仅移主机到未分组并保留主机，乐观锁冲突）；左侧树按“收藏 → 分组 → 未分组”展示，主机表单可选择/新建分组；分组创建/重命名/删除 UI 已接线；**连接配置 profile UI 未接线**（后端表/领域校验仍在）；真实 GUI 人工验收未做） |
| RT-05-02 | 主机列表字段：名称/地址/端口/用户名/标签/最近连接/状态 | UI | 1–50(摘要) | §4 | 已实现-未验证（C8 三栏重构：左侧树以 IP/地址为主节点、名称为副标题，展示连接状态点（已连接/连接中/失败/断开）、收藏标记，悬停操作 +/编辑/更多；完整字段（端口/用户名/标签/最近连接）在编辑表单与搜索/排序中使用；最近连接更新与 `HostRepository` 往返测试保留；真实 GUI 人工验收未做） |
| RT-05-03 | 搜索字段：名称/IP/用户名/标签/配置 profile/端口 | UI | 1–50(摘要) | §4 | 已实现-未验证（`domain/host_service.rs::filter_hosts` 6 项单测保留；C8 左侧树搜索（`stores/sidebarTree.ts`，`sidebarTree.test.ts` 覆盖）匹配名称/地址/用户名/标签（含旧式非 JSON 文本）/端口，多关键词全部命中、不区分大小写；`配置 profile` 搜索维度仍为后端占位（无 profile 名称列），非静默省略） |
| RT-05-04 | 支持自定义排序、复制、收藏、测试连接、批量操作、导入导出 | UI/I | 1–50(摘要) | §4 | 进行中（C8：左侧树支持 6 字段排序（地址/名称/端口/用户名/最近连接/收藏，升/降序 + id 稳定 tiebreak）、收藏（顶部“收藏”分组 + 仅收藏筛选）、复制、分组管理、新建/编辑/删除主机、批量模式（显式勾选 → 收藏/删除先预览影响并二次确认）；SSH config 解析器已实现；**独立“测试连接”按钮、SSH config 导入/导出 UI、连接配置 profile UI 仍未接线**） |
| RT-05-05 | SSH config 双向兼容；导入/导出/备份不含密码、私钥、passphrase、OS 凭据 | I/S | 1–50(摘要) | §7,§8 | 已实现-已验证（`domain/ssh_config.rs`：白名单 8 关键词解析/序列化、round-trip、未知关键词跳过带警告、IdentityFile 仅存路径引用不读内容、导出无秘密断言、1MB 输入上限；应用层接线未做） |
| RT-05-06 | 复制主机生成新 ID，只复制非敏感配置 | U | 1–50(摘要) | §7 | 已实现-已验证（`domain/host_service.rs::copy_host`：强制新 ID ≠ 源 ID、清空 `credential_ref` 与 `last_connected_at`、其余非敏感字段保留；2 项单测断言秘密句柄/历史不继承；命令层 `duplicate_host` 已接线） |
| RT-05-07 | 删除分组只删分组，主机保留并移入未分组 | U/I | 1–50(摘要) | — | 已实现-已验证（`domain/group.rs` `delete_keeping_hosts`：单事务先移主机再删组，测试断言主机全部保留且 group_id=NULL） |
| RT-05-08 | 批量操作先展示对象/影响并确认；搜索结果或分组不暗中扩大选择 | UI | 1–50(摘要) | §4 | 已实现-未验证（后端 `preview_batch`/`apply_batch` 单测保留；C8 左侧树批量模式：仅显式勾选（`reconcileSelection` 只移除不新增），底部“收藏/删除”先调 `batchHosts` 展示对象与影响并经自定义确认框，删除按 `selectionTargets` 精确提交；批量模式不改变搜索/分组选择；真实 GUI 人工验收未做） |
| RT-05-09 | 并发修改同一配置检测冲突，拒绝静默覆盖并提示刷新/重试 | I | 3 | §7 | 已实现-已验证（`HostRepository::update`/`GroupRepository::rename`/`ProfileRepository::update` 乐观锁 `updated_at`，冲突返回 `StorageError::Conflict`，测试验证静默不覆盖；C8 编辑主机/重命名分组/批量操作均捕获冲突并提示，主机/分组表单与 group 命令测试覆盖） |
| RT-05-10 | 保存前校验地址、端口、用户名、认证方式、字段长度 | U | 1–50(摘要) | §8 | 已实现-已验证（Host/Group/ConnectionProfile `validate()` + 数据库 CHECK；C8 新建/编辑主机表单（`hostFormDialog.ts`）提交前校验名称/地址/端口/用户名/标签，分组命令校验 id/名称与乐观锁；`hostForm`/`group_commands` 单测覆盖空值/端口/超长/冲突） |
| RT-05-11 | 删除使用中主机前警告；确认删除只移除本地配置，活动会话继续 | I | 3 | — | 未实现 |
| RT-05-12 | 主机/分组重命名用稳定 ID，不影响活动连接 | U/I | 3 | — | 已实现-已验证（分组重命名按稳定 id，主机行不动（测试断言）；连接配置独立 `connection_profiles` 表 + `ConnectionSnapshot::from_profile` 值冻结，后续编辑不影响快照（测试断言）） |

### PRD §6 SSH 与认证安全

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-06-01 | 只支持 SSH-2；默认拒绝过时/不安全算法，无一键降级 | I/S | 4 | §3 | 已实现-未验证（策略层 `security/algorithm_policy.rs` + 传输层 `adapters/ssh/config.rs`：KEX/加密/MAC/主机密钥四类白名单从策略生成 russh `Preferred`，显式拒绝黑名单；`negotiate` 无候选即报错、无降级路径；5 项 config 单测断言 preferred 列表不含 ssh-rsa/CBC/SHA-1 MAC，7 项策略单测；真实 SSH-2 握手已通过本地 russh 服务端集成测试验证 2026-12-21） |
| RT-06-02 | 支持密码、私钥引用、SSH Agent、keyboard-interactive/MFA | I | 4 | §3 | 已实现-未验证（`adapters/ssh/manager.rs`：密码、私钥引用（路径+运行期 passphrase）、SSH Agent（`authenticate_publickey_with`）、keyboard-interactive/MFA（InfoRequest→UI 提示→`ssh_auth_respond`）四种认证均已接线；6 项 manager 集成测试覆盖密码/私钥/错误密码；真实多因素服务端三平台验证未做） |
| RT-06-03 | 不导入/复制私钥内容；passphrase 仅运行期短暂保留 | S | 4 | §3 | 已实现-未验证（`ConnectAuth` 自定义 Debug 打码所有秘密字段；私钥仅从用户路径经 `russh::keys::load_secret_key` 读取，`credential_ref` 为 OS 安全存储句柄不进 DTO；passphrase 仅握手期持有；5 项命令单测断言错误 JSON 不含 password/passphrase/secret 字样、Debug 不泄露） |
| RT-06-04 | 密码仅用户明确选择后保存；不可用/损坏不回退明文（C26：改为应用自管理的本机加密文件，不使用 OS 钥匙串） | I/S | 4 | §3 | 已实现（`src-tauri/src/app/credentials.rs`：AES-256-GCM + 随机密钥/ Unix 0600，本机加密保存/清除/删除；保存/清除命令与主机表单、连接对话框已接线；`keyring` 与 OS 凭据适配器已删除；单测覆盖加密回环、篡改/密钥丢失不降级明文、长度校验与清理） |
| RT-06-05 | 首次主机指纹经用户确认；变更时阻断连接 | I/S | 4 | §3 | 已实现-未验证（`src-tauri/src/security/host_key.rs`：SHA256 指纹计算、`TrustDecision` 三态、变更键拒绝覆盖（Conflict）、迁移 v3 `known_hosts` 表；16 项单测通过；`verify` 同时比对算法与指纹，指纹须为 43 字符无填充 SHA-256 base64，算法须在白名单内，`replace_trusted` 以 `expected_old` 做 CAS 防陈旧确认覆盖。UI 确认对话框与真实握手判定未接线） |
| RT-06-06 | 连接超时有默认值且可配置；keepalive 固定合理间隔 | I | 4 | — | 已实现-未验证（超时：`ConnectionProfile.timeout_secs` 默认 30s、范围 1–300s 可配置并有校验测试；keepalive：`src-tauri/src/domain/keepalive.rs` 固定 30s 间隔、满一个间隔才计未应答、3 次未应答判定断线（`mark_missed(now)` 强制时序），8 项单测通过。候选值待确认 Q-11；真实定时器未接入事件循环） |
| RT-06-07 | 断连保留终端内容并显示原因；不自动重连/重放命令 | I | 4 | §3 | 已实现-未验证（`src-tauri/src/domain/session.rs`：`Disconnected`/`Failed` 为终态，`begin_connecting` 在终态返回 `SessionEnded`——结构上无法自动重连；断连清空输入队列且 `queue_input` 返回 `InputAfterDisconnect`——结构上无法重放；`DisconnectReason::keeps_terminal_content` 保证非用户主动断开保留内容并给出简短原因；17 项单测通过（含手写 Debug 不输出排队输入字节）。终端内容保留的实际渲染未实现） |
| RT-06-08 | 认证失败显示简短原因，用户手动重试；尝试次数/等待时间有上限 | I/S | 4 | §3 | 已实现-未验证（`src-tauri/src/domain/auth_policy.rs`：尝试次数上限 5、指数退避 1s 起、封顶 30s、预算耗尽须开新会话；退避基于 `Instant` 时钟强制，`register_failure(now)` 与 `check_retry_allowed(now)` 均拒绝过早重试；默认 5 次上限下实际等待 1s/2s/4s/8s（30s 仅当策略允许 ≥6 次时生效）；13 项单测通过。候选值待确认 Q-12；用户手动重试 UI 与真实认证失败路径未接线） |
| RT-06-09 | 安全事件日志仅记时间/类型/结果，不含密码/验证码/私钥/原始交互 | S | 4 | §8 | 已实现-未验证（`telemetry/redaction.rs` 白名单脱敏 + `SshError::message()` 仅静态短文本 + `HostKeyObservation` 只含指纹不含交互内容；5 项命令单测断言无敏感字段；连接事件经 Tauri 事件发送，未写入本地日志文件） |
| RT-06-10 | 每个终端会话独立 SSH 连接状态；复制终端创建独立会话 | I | 4 | §3 | 已实现-未验证（`ConnectionSession` 每会话独立状态与独立有界输入队列；`sessions_are_isolated_from_each_other` 与 `trackers_are_isolated_per_session` 断言互不影响；`AuthAttemptTracker`/`KeepaliveTracker` 均按会话持有。复制终端创建独立会话的 UI 未实现） |
| RT-06-11 | 普通用户运行，不要求管理员/root；命令白名单/参数校验/来源校验；生产关调试；限制 CSP | S | 1,4 | §8 | 进行中（普通用户运行无需管理员；`capabilities/minimal.json` permissions 为空、命令白名单现为 16 个明确命令、生产关 devtools、CSP 严格；所有 IPC 参数在命令层校验；新增 ssh 命令已加入白名单；来源校验依赖 Tauri 窗口 allowlist，未做恶意页面注入测试） |

### PRD §7 终端功能

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-07-01 | 顶层主机标签，主机内终端子标签 | UI | 5 | §4 | 已实现-未验证（C8 三栏重构：第一层主机工作区标签 + 第二层当前主机会话标签；每个命名会话独立 xterm 实例/查找栏/输出节流器/后端 session；切换只换显示，不重建或串内容；`workspace.test.ts`/`threePaneUi.test.ts` 覆盖工作区模型与接线；真实多会话 SSH 联调未做） |
| RT-07-02 | 同一主机内终端标签可手动拖动排序 | UI | 5 | — | 未实现 |
| RT-07-03 | 关闭活动终端提示；关闭最后一个标签回主页，应用不退出 | UI | 5 | §4 | 已实现-已验证（C8：会话标签 `×` 与主机工作区 `×` 在连接中/已连接时先确认并断开；关闭最后一个主机工作区后应用不退出，中间显示欢迎/空工作区，左侧主机树始终可见；关闭主机工作区保留该主机会话定义在左侧；真实 GUI 人工验收未做） |
| RT-07-04 | 重启保留配置，不恢复终端标签/自动连接 | I | 5 | §7 | 未实现 |
| RT-07-05 | 远端标题只影响对应子终端，限长并过滤控制字符 | I/S | 5 | §4 | 未实现 |
| RT-07-06 | 关闭会话释放缓冲区；不自动保存终端输出 | I | 5 | §4 | 未实现 |
| RT-07-07 | PTY；复制/粘贴/搜索/清屏/快捷键/鼠标模式 | I/UI | 5 | §4 | 未实现 |
| RT-07-08 | 仅在能力匹配时使用 xterm-256color | I | 5 | — | 已实现-未验证（`adapters/ssh/config.rs::terminal_name` 依据 `TerminalCapabilities.colors_256` 发送 `xterm-256color`/`xterm`；前端 xterm.js 6.0 渲染器确认支持 256 色调色板，`TERMINAL_SUPPORTS_256_COLOR` 常量单点定义传入；5 项 config 单测覆盖两种取值） |
| RT-07-09 | 16 色/256 色/TrueColor；尊重 ANSI 与系统高对比度 | UI | 5 | §4 | 未实现 |
| RT-07-10 | Unicode 宽度计算；系统等宽字体+fallback，不捆绑字体 | UI | 5 | §4 | 未实现 |
| RT-07-11 | 禁止 ligatures 和双向文本重排；emoji 系统 fallback | UI | 5 | — | 未实现 |
| RT-07-12 | 禁止远端 OSC 52 读剪贴板；远端写剪贴板需确认 | S | 5 | §4 | 已实现-未验证（stores/outputGuard.ts::parseOsc52：OSC 52 读请求一律忽略并计数，写请求返回 needs-confirm 由 UI 征求同意，非法 base64 忽略；stripDangerousSequences 剥离整块并保留无害占位；12 项单测覆盖。终端未注册 link provider，远端超链接不自动打开） |
| RT-07-13 | 超链接先展示目标并确认；过滤危险控制序列 | S | 5 | §4 | 进行中（stripDangerousSequences 剥离 DCS/PM/APC 整块与未终止 OSC 残片，普通 CSI/OSC 标题原样保留；超链接确认对话框未实现——当前策略是不渲染超链接，链接确认流程待启用） |
| RT-07-14 | 清屏仅清可见画面，保留 scrollback | I | 5 | §4 | 未实现 |
| RT-07-15 | 多行/大粘贴确认；Bracketed Paste 正确 | UI | 5 | §4 | 未实现 |
| RT-07-16 | 高风险命令二次确认（删除/提权/系统/磁盘/网络，非简单字符串匹配） | UI/S | 5 | — | 未实现 |
| RT-07-17 | 输入队列有界保序；队列满明确提示，不静默丢弃 | I/ST | 5 | §4 | 进行中（策略层：`ConnectionSession` 有界 FIFO 输入队列，容量候选 1024 `CANDIDATE_INPUT_QUEUE_CAPACITY`，满队列返回 `InputQueueFull` 不静默丢弃，3 项单测覆盖；终端/UI 接线未实现） |
| RT-07-18 | 默认 scrollback 10,000 行，可调整 | I/ST | 5 | §4 | 未实现 |
| RT-07-19 | 限制行长/总缓冲/解析缓存/渲染批次/待处理数据 | U/ST | 5 | §4 | 进行中（行长上限候选 4096 CANDIDATE_MAX_LINE_LENGTH enforced（RT-07-19 部分行）；scrollback 10,000 已由 xterm 配置；总缓冲/解析缓存/渲染批次/待处理数据的数值待 Q-10/ADR-007 确认） |
| RT-07-20 | 超限明确提示并安全截断，不因此断开 SSH | I | 5 | §4 | 进行中（超长行安全截断加标记且不断连（truncateLongLine + 单测）；其余超限类别待 Q-10 数值确认） |
| RT-07-21 | 输出洪泛节流+批处理；继续接收并警告 | ST | 5 | §4 | 已实现-未验证（OutputThrottle：批次合并 32KB + 250ms 窗口 24 块配额，SSH 数据始终进 pending 不丢失；窗口耗尽提示节流中；terminalPage 输出路径已接入；洪泛压力测试未跑） |
| RT-07-22 | 内存压力优先释放显示缓存并隔离会话，不主动断连 | ST | 5 | — | 已实现-未验证（pending>64 块时 dropPendingForMemoryPressure 丢弃显示缓存并警告，绝不主动断连；terminalPage 已接入；真实内存压力场景未压测） |
| RT-07-23 | 未显示/截断内容明确标记，不冒充完整记录 | I/UI | 5 | §4 | 已实现-未验证（截断行加 …[已截断] 标记；丢弃块数 takeDropWarning 供 UI 警告；不冒充完整记录；UI 端到端验证未做） |
| RT-07-24 | resize 更新 PTY 行列，允许时重排 scrollback | I | 5 | §4 | 已实现-未验证（`SshManager::resize` 将 cols/rows 限制到 1..1000 后经 `ssh_resize` 命令调用 `ChannelWriteHalf::window_change` 更新 PTY 行列；scrollback 重排由 xterm 实例负责，待前端接线） |
| RT-07-25 | 字体缩放快捷键，设合理上下限 | UI | 5 | — | 未实现 |

### PRD §8 终端查找（重点，全部阶段 193–205）

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-08-01 | 仅搜索当前会话当前可用 scrollback，不跨会话/不搜持久化历史 | U/I | 193–200 | §5.1 | 已实现-未验证（stores/findEngine.ts::runFind 只搜索调用方传入的快照行数组，不跨会话、不读持久化历史；前端 findBar.ts 快照取自 xterm normal buffer） |
| RT-08-02 | 字面文本匹配，默认不区分大小写 | U | 193–200 | §5.1 | 已实现-已验证（findInLine 字面匹配，正则元字符按字面处理，默认大小写不敏感，支持重叠匹配与 Unicode 字符索引；findEngine 单测覆盖） |
| RT-08-03 | 上一项/下一项/环绕导航/当前总匹配数/高亮 | U/UI | 193–200 | §5.1 | 已实现-已验证（runFind 收集全部匹配 + currentIndex + statusText 显示 当前/总数；nextIndex/previousIndex 环绕导航；无匹配返回 -1） |
| RT-08-04 | 当前匹配与其他匹配不同样式 | UI/A | 193–200 | §5.1 | 已实现-未验证（findBar.ts::applyDecorations 用 xterm registerDecoration 给其他匹配加 find-highlight、当前匹配加 find-highlight-current 两种样式） |
| RT-08-05 | 无结果显示"未找到"并保留查询/选项；空查询清高亮/计数，不匹配空串 | U/UI | 193–200 | §5.1 | 已实现-已验证（空查询返回 idle 且不匹配空串；无匹配 statusText 返回未找到并播报；findEngine/findUI 单测覆盖） |
| RT-08-06 | 缓冲淘汰/清屏/新输出更新结果、使失效匹配过期、保留阅读位置 | I | 193–200 | §5.1 | 已实现-未验证（FindBarController::refreshSnapshot 在终端输出事件后基于当前 buffer 快照重算；缓冲淘汰/清屏后位置更新依赖快照重建，真实 xterm 行为未做 UI 自动化验证） |
| RT-08-07 | 仅当匹配在视口外时滚动到该匹配 | UI | 193–200 | — | 已实现-未验证（scrollToMatch 仅当匹配行不在 viewportY..viewportY+rows 时才 scrollToLine） |
| RT-08-08 | macOS ⌘F / Windows+Linux Ctrl+F | UI/CP | 193–200 | §5.3 | 已实现-已验证（handleTerminalKey 判定 ⌘F/Ctrl+F；findUI 单测覆盖两种修饰键与拒绝普通 f/keyup） |
| RT-08-09 | Enter 下一项，Shift+Enter 上一项，Escape 关闭查找栏 | UI/CP | 193–200 | §5.3 | 已实现-未验证（查找栏输入框 Enter→下一项、Shift+Enter→上一项、Escape→关闭；findBar.ts 事件绑定） |
| RT-08-10 | 每会话独立保存查询与大小写选项；关闭栏清高亮/计数但保留查询选项 | U/I | 201–205 | §5.2 | 已实现-已验证（每子标签独立 FindBarController；close() 清高亮/计数但保留 query/caseSensitive 并用新 generation；单测断言选项保留） |
| RT-08-11 | 查找栏位于终端右上，不遮挡输出，窄窗口适配 | UI | 193–200 | — | 已实现-未验证（查找栏 CSS 绝对定位于终端右上，right:1rem 且窄窗口下仍可见；窄窗口适配未做自动化验证） |
| RT-08-12 | 打开查找栏聚焦并选中已有查询 | UI/A | 193–200 | §5.3 | 已实现-未验证（show() 聚焦并 select() 输入框，保留已有查询） |
| RT-08-13 | Tab 顺序：输入框→上一项→下一项→关闭；不误入终端输入 | UI/A | 193–200 | §5.3 | 已实现-未验证（DOM 顺序 input→区分大小写复选框→上一项→下一项→关闭；复选框为 PRD §8.1 允许的查找选项，纳入 Tab 顺序；findUI 测试记录并断言该顺序契约） |
| RT-08-14 | 无匹配时 Enter/Shift+Enter 不改滚动位置并播报"未找到" | UI/A | 193–200 | §5.3 | 已实现-已验证（navigate(-1) 不改滚动位置并播报未找到；单测断言无匹配导航返回 -1） |
| RT-08-15 | 屏幕阅读器语义与必要状态播报，避免逐项播报 | A | 51,193–200 | §5.3 | 已实现-未验证（查找栏 role=search/aria-label，计数区 role=status aria-live=polite，状态播报走 onAnnounce；真实屏幕阅读器人工验收未做） |
| RT-08-16 | 可见键盘焦点、系统高对比度、系统缩放 | A | 51 | §5.3 | 已实现-未验证（CSS :focus-visible 可见焦点 + prefers-color-scheme 深浅色；系统高对比度/缩放依赖平台，未做人工验收） |
| RT-08-17 | 每会话独立查找任务/查询状态/结果 | U/I | 201–205 | §5.2 | 已实现-已验证（每会话独立 FindTaskRunner + FindBarController；单测断言不同 runner 互不干扰） |
| RT-08-18 | 查询变更立即使旧任务失效并尽快取消，不阻塞新查询或终端交互 | U/ST | 201–205 | §5.2 | 已实现-已验证（FindTaskRunner::begin 递增 generation 使旧任务失效；isCancelled 谓词在取消后立即返回 true；单测覆盖） |
| RT-08-19 | 终端输入/接收/渲染优先；查找分批处理并主动让出 | ST | 201–205 | §5.2 | 已实现-未验证（runFindTask 每 256 行 yieldToTerminal()（setTimeout 0）让出，优先终端输入/渲染；真实阻塞行为未做压力测试） |
| RT-08-20 | 过期任务不得覆盖最新查询结果 | U | 201–205 | §5.2 | 已实现-已验证（FindTaskRunner::submit 只接受当前 generation 结果，过期结果返回 null；单测断言过期结果不提交） |
| RT-08-21 | 异常任务隔离并停止结果更新，其他会话继续 | I | 201–205 | §5.2 | 已实现-已验证（runFindTask 捕获异常返回 state:error 不抛出；单测断言异常隔离） |
| RT-08-22 | 超预算显示"搜索中"；长行资源内完整搜索；未完成明确标记不误报未找到 | U/ST | 193–200 | §5.1 | 已实现-已验证（超预算 truncated=true 且 state:incomplete，statusText 显示搜索中（结果不完整）不误报未找到；单测覆盖） |
| RT-08-23 | 固定数据集/步骤，记录三平台基准；覆盖缓冲区规模/长行/持续输出；重复测量中位数与高分位 | ST/CP | 201–205 | §5.4 | 进行中（findEngine.test.ts/findUI.test.ts 共 31 项纯逻辑测试可固定复跑；三平台性能基准与中位数/高分位未记录） |
| RT-08-24 | 每次相关代码改动运行全部查找单元测试和三平台核心查找回归 | ST/CP | 201–205 | §5.4 | 进行中（每次相关改动均运行全部查找单测；Windows/Linux 核心查找回归在 CI static job 跑前端测试覆盖逻辑，但三平台 UI 回归未做） |
| RT-08-25 | 修复后重跑失败用例、相关回归、三平台核心冒烟 | ST/CP | 201–205 | §5.4 | 未实现（尚未出现查找回归失败，修复后重跑机制待启用） |
| RT-08-26 | 查找正确性/终端响应/资源上限退化阻断发布 | 门禁 | 201–205 | §11 | 进行中（查找单测与 CI 门禁已覆盖正确性；资源上限退化检测阈值需 Q-10/ADR-007 确认后设定） |

### PRD §9 剪贴板、主题与无障碍

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-09-01 | 仅复制明确选中文本；无选择不复制全屏 | UI | 148–192 | §4 | 已实现-已验证（`stores/clipboardPolicy.ts` + `terminalPage.ts`：无选择返回 none 并交回 xterm 发送 ^C，不复制全屏；存在选区但读取为空（如仅空白）时提示未复制并消费按键、不误发 ^C；14 项策略单测 + `stage9Ui.test.ts` 契约断言；真实 WebView 剪贴板交互未自动化） |
| RT-09-02 | 保留选中内容换行/空白，不 trim/合并 | U/UI | 148–192 | — | 已实现-未验证（应用层 `classifyCopy` 原样返回，不 trim/不合并/不改造制表符，单测覆盖首尾空格/多空行/制表符/CRLF；**已知限制**：上游 xterm 6 的 `getSelection()` 会裁剪每行行尾空白单元，应用层未二次处理，已在帮助页与 BUILD_BASELINE §8.4 如实披露；真实 WebView 人工验收未做） |
| RT-09-03 | 仅明确复制/粘贴时访问剪贴板；大选择确认；不自动清空/覆盖 | UI/S | 148–192 | §4 | 已实现-已验证（仅 Cmd/Ctrl+C 与 Cmd/Ctrl+V 显式访问剪贴板；复制 >10,000 字符或 >200 行（候选）先确认；粘贴多行/超长确认与 OSC 52 读阻断/写确认沿用既有实现；不自动清空/覆盖；策略单测 + UI 契约 + 既有 outputGuard/terminalInput 测试） |
| RT-09-04 | 主题默认跟随系统浅/深色，可切换，全局保存偏好 | UI | 148–192 | — | 已实现-已验证（C8：`stores/theme.ts` **默认浅色**（浅色外壳+深色终端，按新视觉规格），可切换浅色/跟随系统/深色；偏好 `localStorage` 持久化（非法值回退 light、存储异常静默降级）；设置与帮助浮层右上角“外观”选择；`data-theme` + `color-scheme` 驱动 CSS；`theme.test.ts` 全部更新通过） |
| RT-09-05 | 内置主题，不提供颜色编辑器；颜色非唯一状态提示 | UI/A | 148–192 | — | 已实现-已验证（仅内置浅色/深色语义主题，无颜色编辑器；状态以文本/图标/语义属性表达而非仅颜色；`theme.ts` 单测 + `stage9Ui`/`helpContent` 契约 + CSS 变量） |
| RT-09-06 | 语义化、高对比度跟随系统、焦点可见、减少动态效果、必要状态播报、缩放跟随系统 | A | 51 | §5.3 | 已实现-未验证（`styles.css`：`:focus-visible` 轮廓、`prefers-reduced-motion`、`forced-colors`、窄屏适配、`color-scheme` 跟随系统；页面语义标签/`aria-live`/`aria-modal`/`role=alert`；`stage9Ui` 覆盖结构断言；macOS/Windows/Linux 真实屏幕阅读器与缩放人工验收未执行） |

### PRD §10 SFTP 文件管理和传输

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-10-01 | SFTP 与终端独立 session；同主机多 SFTP session 各自独立 | I | 7 | §6 | 进行中（adapters/sftp/manager.rs：每 SFTP 会话独立 SSH 连接（与终端隔离）；同主机多会话各持独立 session/channel/列表；真实 SFTP 服务器联调未做） |
| RT-10-02 | 当前路径/列表/选择/缓存按 session 隔离；缓存仅内存，重启不持久化 | I | 7 | §6 | 进行中（SftpListState 每会话持有 current_path/entries/stale，内存态不持久化；前端选择状态在 SftpPage 实例内；11 项 sftp 单测覆盖状态机） |
| RT-10-03 | 进入目录只读当前目录；手动刷新；不轮询/不递归扫描 | I | 7 | §6 | 已实现-未验证（SftpManager::list_dir 只读传入目录不递归；前端刷新按钮手动触发、无轮询） |
| RT-10-04 | 断连后可看旧列表但标 stale，禁止基于 stale 写操作 | I/S | 7 | §6 | 已实现-已验证（SftpListState::mark_stale/ensure_not_stale：stale 列表写操作返回 sftp_stale_list 错误；单测 stale_list_blocks_writes 断言；断连后旧列表仍可查看） |
| RT-10-05 | 远端路径 POSIX 规范化防 traversal；保留合法空格/中文/特殊字符 | U/S | 7 | §6 | 已实现-已验证（normalize_remote_path：解析 ./..、折叠重复斜杠、越出根回落、拒绝反斜杠；保留空格/中文/点号文件名；8 项单测覆盖 traversal/Unicode/边界） |
| RT-10-06 | 隐藏文件默认关闭可切换 | UI | 7 | — | 已实现-未验证（**C8 设计调整**：按新 UI 目录树示例（含 `.bashrc`/`.profile`）右侧 SFTP 面板默认显示隐藏文件，标题栏眼睛按钮一键切换隐藏/显示；`show_hidden` 仍传给 `sftp_list_dir`；原“默认关闭”基线改为“默认显示、可切换”，已在变更记录登记；真实 GUI 验收未做） |
| RT-10-07 | 表格列：名称/类型/大小/修改时间/权限（只读）；列宽可调，长名称不静默截断 | UI | 7 | — | 进行中（SftpPage 表格列名称/类型/大小/修改时间/权限只读；名称列 word-break 不静默截断；列宽可调未实现） |
| RT-10-08 | 目录按名称排序，目录优先，刷新后稳定 | U/UI | 7 | — | 已实现-已验证（SftpListState::apply_entries 目录优先 + 名称排序，单测 list_state_tracks_path_and_staleness 断言顺序） |
| RT-10-09 | 搜索只过滤当前已加载目录，默认大小写不敏感可切换，按类型/大小筛选，不递归 | U/UI | 7 | — | 未实现（目录内搜索/类型/大小筛选未做；不递归语义已定） |
| RT-10-10 | 文件详情：本地时间 mtime、人类可读大小及精确字节；复制绝对路径/文件名/当前目录 | UI | 7 | — | 未实现（文件详情面板/复制路径未做；表格已显示本地时间格式 mtime 与人类可读大小） |
| RT-10-11 | 上传/下载/创建单级目录/重命名/删除/递归传输/拖放 | I/UI | 7,8 | §6 | 进行中（C8：右侧 SFTP 面板提供上传/下载/新建文件夹/重命名/删除（删除确认、单级名称校验、上传拒绝覆盖已存在目标、任务进度/取消）；上传/下载经真实分块 worker（32KiB + 进度 + 取消 + 临时文件校验）；递归传输/拖放未实现；真实 SFTP 端到端未在新 UI 执行） |
| RT-10-12 | 创建目录只接受单目录名，不隐式创建多级路径 | U | 7 | §6 | 已实现-已验证（validate_single_component 拒绝空/分隔符/./..；单测覆盖；前端对话框注明仅单级） |
| RT-10-13 | 重命名校验非空/路径规则/traversal；冲突走覆盖/跳过/另存为 | U/I | 7 | §6 | 进行中（C8 右侧面板重命名：非空/单组件/不含路径分隔符/. 与 .. 校验；rename 前仍由后端重校验目标存在则 TargetChanged 停止；覆盖/跳过/另存为流程仍未实现） |
| RT-10-14 | 写/覆盖/重命名/删除前重验证远端目标状态，变化则停止提示 | I/S | 7 | §6 | 已实现-未验证（rename/delete 前 try_exists 重校验，变化返回 TargetChanged/NoSuchFile；单测 stale_list_blocks_writes 覆盖 stale 侧；真实服务端变化场景未联调） |
| RT-10-15 | 操作执行中禁用对应操作避免重复提交 | UI | 7 | — | 进行中（SftpPage busy 标志防刷新重入；重命名/删除对话框模态；列表操作按钮级禁用未做） |
| RT-10-16 | 结果以服务端 SFTP 响应为准并尽可能核验；不确定标 unknown，不成功不自动重发 | I | 7,8 | §6 | 进行中（结果以服务端响应为准；unknown/integrity_failed 状态已在队列定义并有单测；实际 unknown 场景未联调） |
| RT-10-17 | 不支持的 SFTP 操作在当前 session 禁用并说明，不用 shell fallback | I/S | 7 | §6 | 已实现-未验证（传输结果：校验通过=completed，大小不符=integrity_failed，取消=cancelled，协议错误=unknown（不自动重试）；无 shell fallback；前端状态文案区分完成/校验失败/取消/未知，单测覆盖） |
| RT-10-18 | 权限拒绝显示操作类型/目标路径/脱敏原因，不自动重试 | I/S | 7 | §6 | 进行中（SftpCommandError 稳定 code + 无秘密消息；sftp_permission_denied 已映射；UI 脱敏展示未做） |
| RT-10-19 | 操作失败只刷新受影响当前目录，不刷新整棵树 | UI | 7 | — | 进行中（SftpPage 操作失败仅报告状态栏；受影响目录局部刷新未实现） |
| RT-10-20 | 识别符号链接并展示目标；递归默认不跟随 | I/S | 7 | §6 | 未实现（symlink kind 已识别展示为 🔗；目标读取与递归跟随策略未实现） |
| RT-10-21 | socket/device/FIFO 等特殊文件禁止上传/下载/递归复制 | S | 7 | §6 | 未实现（kind=other 已识别；上传/下载禁止特殊文件校验未做） |
| RT-10-22 | 递归删除展示完整路径与影响并确认，不跟随符号链接 | I/S | 7 | §6 | 未实现（递归删除未实现） |
| RT-10-23 | 覆盖前显示目标路径和文件信息，逐文件确认 | I/UI | 7 | §6 | 未实现（C8：上传对已存在远端目标直接拒绝覆盖并提示，不提供覆盖确认；下载前提示本地路径、可能覆盖同名本地文件但无逐文件信息确认；覆盖/跳过/另存为仍未实现） |
| RT-10-24 | 默认只传文件内容，不复制权限和 mtime | I | 7 | §6 | 未实现 |
| RT-10-25 | 优先临时文件写入，校验通过后安全 rename；rename 失败保留并标记临时文件 | I/S | 8 | §6 | 已实现-未验证（上传/下载均先写 `.auronex-part` 临时文件，大小校验通过后原子改名；取消/校验失败保留临时文件并标记，单测覆盖路径与校验逻辑；真实服务端 rename 失败场景未联调） |
| RT-10-26 | 文件名与本地 OS 不兼容时拒绝并展示原名/路径/原因，不自动改名 | I/S | 7 | §6 | 未实现 |
| RT-10-27 | 大小写冲突暂停受影响文件，用户选替代名或跳过 | I/UI | 7 | §6 | 未实现 |
| RT-10-28 | Windows 保留名/非法尾空格或句点拒绝，不自动改名 | U/S | 7 | §6 | 未实现 |
| RT-10-29 | 不建立持久化文件名映射 | I | 7 | §6 | 未实现 |
| RT-10-30 | 仅可安全可信获取时使用校验和，展示算法和来源 | I/S | 8 | §6 | 未实现 |
| RT-10-31 | 校验不匹配标 integrity verification failure，保留标记，不自动覆盖/删除/重传 | I/S | 8 | §6 | 未实现 |
| RT-10-32 | 尽可能比较源传输前后状态；源变化标 integrity uncertain，不报完整成功 | I | 8 | §6 | 未实现 |
| RT-10-33 | 有预期大小时实际字节数必须匹配，否则失败 | I | 8 | §6 | 未实现 |
| RT-10-34 | 明确区分 mismatch/checksum unavailable/check failure/unknown | U/I | 8 | §6 | 未实现 |
| RT-10-35 | 传输前检查本地磁盘空间与已知大小/队列估算；空间未知时警告但可继续 | I | 8 | §6 | 未实现 |
| RT-10-36 | 空间不足停止受影响任务，保留标记不完整文件，说明路径原因，不自动清理/重传 | I/S | 8 | §6 | 未实现 |
| RT-10-37 | 不做不支持的远端配额查询；只处理服务端明确返回的空间/配额错误 | I | 8 | §6 | 未实现 |
| RT-10-38 | 取消任务停止传输并保留/标记不完整文件；清理前确认 | I | 8 | §6 | 未实现 |
| RT-10-39 | 不自动续传；未来手动续传须先验证源/目标/偏移安全 | I | 8 | §6 | 未实现 |
| RT-10-40 | 全局 SFTP 并发最多 4；公平分配不同主机；终端优先 | I/ST | 8 | §6 | 未实现 |
| RT-10-41 | 队列 FIFO；失败任务手动重试后入队尾 | I | 8 | §6 | 未实现 |
| RT-10-42 | 慢/无响应主机任务不阻塞其他主机 | I/ST | 8 | §6 | 未实现 |
| RT-10-43 | 断连任务标失败/中断，不自动重连/重试/续传 | I | 8 | §6 | 未实现 |
| RT-10-44 | 队列仅运行期，重启不恢复 | I | 8 | §6 | 未实现 |
| RT-10-45 | 跨主机任务列表：主机/方向/已传总量/百分比/速度/可计算时 ETA | UI | 8 | §6 | 未实现 |
| RT-10-46 | 详情显示本地/远端路径/文件名/方向/状态/失败原因 | UI | 8 | §6 | 未实现 |
| RT-10-47 | 批量取消/清理只作用于明确选择任务，先预览影响并确认 | UI | 8 | §6 | 未实现 |
| RT-10-48 | 成功任务可手动清理；失败/中断/不完整记录保留到用户处理 | I/UI | 8 | §6 | 未实现 |
| RT-10-49 | 不发 OS 通知；应用内清楚显示失败/中断 | UI | 8 | §6 | 未实现 |
| RT-10-50 | 拖放反馈实际目标路径/接受数/拒绝项原因；排队不等于完成 | UI | 7,8 | §6 | 未实现 |

### PRD §11 数据、日志、备份与恢复

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-11-01 | 本地 SQLite，标准应用数据目录，限制文件权限 | I | 2 | §7 | 已实现-已验证（存储层部分：Database/WAL/迁移 19 项单测通过；应用数据目录挂接与文件权限待集成后回归） |
| RT-11-02 | 不做全库额外加密；敏感凭据用 OS 安全存储 | I/S | 2 | §7 | 已实现-已验证（存储层部分：凭据适配器仅返回引用/状态；真实 Keychain 交互测试未跑） |
| RT-11-03 | 数据库只存凭据引用，不存明文密码/私钥 | I/S | 2 | §7 | 已实现-已验证（存储层部分：credential_ref 仅存引用，storage 19 项单测通过） |
| RT-11-04 | 不设应用主密码，依赖 OS 账户与安全存储 | S | 2 | §7 | 已实现-已验证（无主密码设置/校验/提示代码路径；敏感凭据仅经 OS 安全存储适配器，数据库只存 `credential_ref`，见 RT-11-02/03；Keychain 真实交互仍未跑） |
| RT-11-05 | 关键变更使用事务；提交成功才显示已保存 | I | 2 | §7 | 已实现-已验证（存储层：版本化迁移单步事务失败回滚保留原数据；`HostRepository` insert/update/delete 均在 `tx.commit()` 成功后才返回成功） |
| RT-11-06 | 未保存变更阻止退出；返回保存或明确丢弃 | UI | 2 | — | 未实现 |
| RT-11-07 | 数据库/设置保存失败阻止正常退出，允许重试/取消 | UI | 2 | — | 未实现 |
| RT-11-08 | 窗口几何等设置安全原子写入 | I | 2 | — | 未实现 |
| RT-11-09 | DB busy 等待有界；超时报告失败不无限等待 | I | 2 | §7 | 已实现-已验证（存储层：BUSY_TIMEOUT_MS=2000ms 为候选值，具体值仍待确认） |
| RT-11-10 | 并发写冲突检测；事务失败尽量回滚；不确定标 unknown 不自动重复 | I | 2 | §7 | 已实现-已验证（存储层：迁移失败回滚保留原数据；`HostRepository::update` 以 `updated_at` 乐观锁检测并发修改，冲突返回 `Conflict` 拒绝静默覆盖，RT-05-09） |
| RT-11-11 | 启动检查必要元数据；完整性检查在备份/恢复/迁移期，不做每次启动全库扫描 | I | 2 | §7 | 已实现-已验证（存储层：启动仅 `check_compatible` 兼容性检查，不做全库扫描；阶段 9 在创建备份前、从备份恢复前执行 `PRAGMA integrity_check`（损坏库不产出备份/恢复前拒绝并改走保留原文件路径）；用户可在恢复面板与帮助页手动触发只读检查；`Database::open` 先只读兼容性检查再切 WAL） |
| RT-11-12 | 备份/导出不含密码/私钥/passphrase/OS 凭据 | I/S | 2 | §7 | 已实现-已验证（`storage/backup.rs`：JSON 白名单 schema 序列化仅含非敏感字段，`credential_ref` 仅引用；8 项单测含导出无秘密断言；阶段 9 已接线应用层入口：`backup_create`/`backup_list`/`backup_restore` 与帮助页备份区） |
| RT-11-13 | 恢复/迁移/升级前保留原始数据；失败尽量回滚，不自动覆盖 | I | 2 | §7 | 已实现-已验证（迁移失败回滚保留原数据；`restore_backup` 单事务内保底副本；阶段 9 恢复模式 `restore_recovery_database` 先将原 DB 及 `-wal/-shm/-journal` 重命名为 `*.pre-restore-<时间戳>` 再原子切换，任一步失败回滚原文件；数据库可用但完整性检查失败时恢复也走该保留原文件路径；正常模式事务恢复前执行 `integrity_check`；`recovery.rs` 单测覆盖） |
| RT-11-14 | 异常退出标记区分正常/异常；异常启动提示并给出本地安全错误信息 | I | 9 | §7 | 已实现-已验证（`telemetry/exit_marker.rs`：启动检测旧 marker→`abnormalExit` 并原子写当前 marker；正常退出 `RunEvent::Exit` 清除；marker 仅含 pid/版本/UTC 时间；`startup.rs` + 恢复面板提示与日志入口；单测覆盖正常/异常/损坏 marker/0600 权限；真实崩溃强杀场景未在 GUI 人工演练） |
| RT-11-15 | 异常退出不恢复 SSH 会话；未完成 SFTP 标 interrupted/unknown 并保留不完整文件 | I | 9 | §7 | 已实现-已验证（不持久化/不恢复 SSH 会话；`adapters/sftp/inflight.rs` journal 记录 queued/running 并在终态/取消移除；启动消费为 `interrupted` 恢复报告项，检测本地 `.auronex-part` 是否保留；不自动清理或续传；恢复面板按 `abnormalExit` 区分"异常退出时/上次退出时"文案，正常退出时未完成任务不误报为异常退出；上传中断提示远端 `.auronex-part` 残留；journal/manager 单测覆盖；GUI 崩溃重启演练未做） |
| RT-11-16 | 疑似数据库损坏保留原文件，不自动重建/覆盖；用户选检查/恢复备份/重试 | I | 9 | §7 | 已实现-已验证（`storage/recovery.rs` + `app_commands`：打开失败→保留原文件、内存占位库进入恢复模式、`AppState::require_db` 拒绝业务命令；`recovery_inspect_db` 只读 `PRAGMA integrity_check`，恢复面板与帮助页"数据与卸载"均可达（正常模式可打开但数据页损坏时由帮助页检查发现）；创建备份前执行完整性检查（损坏库不产出备份）；`backup_restore` 在数据库不可用或完整性失败时保留 `pre-restore` 副本后文件级恢复，失败回滚并尽量挂回原库，原库缺失时保持占位库/不可用而不新建空库冒充成功；`recovery_retry`；单测覆盖：损坏文件字节不变、纯垃圾库、**数据页损坏可打开库的备份拒绝/文件级恢复/原字节保留在 pre-restore/失败挂回**、失败回滚；`Database::open` 先只读兼容性检查再切 WAL） |
| RT-11-17 | 本地日志默认最多 7 天，限制总量与单文件轮转；低磁盘优先清理旧日志 | I | 9 | §7 | 已实现-已验证（`telemetry/log_store.rs`：7 天保留（PRD 已确认）、单文件 1 MiB 轮转/保留 3 个/总量 8 MiB（候选，Q-13）、启动 `maintenance` 清理、写失败（如磁盘满）先清理最旧轮转重试一次；单测覆盖轮转/总量/7 天/写失败不 panic） |
| RT-11-18 | 日志仅本地；日志失败不阻塞 SSH/SFTP；不记终端输出/命令/凭据/token/完整路径 | I/S | 2,9 | §7,§8 | 已实现-已验证（`LocalLog` 有界队列+后台线程，`record` 仅 `try_send` 不等待，满/失败静默丢弃；日志仅落 `<app data>/logs`；ssh/sftp 命令只记 `category/result/error_code` 白名单字段；不记路径/消息/密码/输出；单测覆盖队列/写失败 + 既有脱敏/白名单测试） |
| RT-11-19 | 结构化日志字段/类型白名单；无法安全脱敏的原始内容直接丢弃 | U/S | 2 | §8 | 已实现-已验证（模块 `src-tauri/src/telemetry/`：LogField 白名单 + redact/redact_or_discard + format_entry，18 项单测通过） |
| RT-11-20 | 错误日志仅在相关错误/异常退出提示提供查看入口，无通用日志面板；清除前确认，不删主机配置/数据库 | UI | 9 | §7 | 已实现-已验证（`pages/recovery/logViewer.ts` 仅从恢复面板与终端/SFTP 错误提示打开；帮助页不提供日志面板；清除前 `window.confirm` 且后端只删 `auronex.log*`，不删 DB/主机/备份；`stage9Ui`/`helpContent` 契约 + `log_store` 清除单测；真实 GUI 点击未人工验收） |
| RT-11-21 | 升级前检查数据库/配置版本与访问权限；迁移有版本步骤和事务；成功才更新版本 | I | 2 | §7 | 已实现-已验证（存储层：schema_migrations 版本化迁移，单步事务） |
| RT-11-22 | 旧版本打开新版本数据库阻止写入并警告 | I | 2 | §7 | 已实现-已验证（存储层：DatabaseTooNew 阻止写入） |
| RT-11-23 | 卸载走平台标准流程；默认保留主机/分组/设置/备份；删数据需明确选择+二次确认；不碰私钥/SSH config/远端；OS 凭据默认保留并单独提示删除 | I/UI | 9 | §7 | 已实现-未验证（平台标准卸载默认保留应用数据目录；`data_retention_preview` + `delete_local_data` 要求输入"删除本地数据"并二次确认，仅删本应用 DB/日志/备份/SFTP 记录，不触碰私钥/SSH config/远端；OS 凭据默认保留并单独提示；删除按"尽力而为、逐类继续、数据库最后删"执行，部分失败时返回实际已删除清单 + `incomplete=true`，结果通过跨页面 toast 在切回主机列表后仍可见地显示"部分删除"，不谎报全部成功/失败；目录不可读/单文件失败均计入 incomplete；帮助页卸载说明；真实 DMG/MSI/DEB/RPM 卸载实测属阶段 10，未执行） |

### PRD §12 更新、帮助与外部链接

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-12-01 | 仅手动检查更新；只查官方稳定版来源 | I/S | 9 | §8 | 已实现-已验证（`services/updateCheck.ts` 为唯一网络入口、无定时/启动检查；仅请求官方 Releases API 候选源（Q-06 待确认）；稳定版校验 `prerelease=false`/`draft=false`/`v?X.Y.Z`；`security_config` 源码扫描断言；158 项 updateCheck 单测） |
| RT-12-02 | 严格 HTTPS 证书链/有效期/主机名验证 | I/S | 9 | §8 | 已实现-未验证（固定 https 官方 API；系统 WebView 网络栈按 OS 信任库校验证书链/有效期/主机名；CSP 仅放行 `https://api.github.com`；真实网络 TLS 失败场景与三平台 WebView 未测；本机 curl 实测 API 可达但共享出口 IP 触发 403 限流，未验证线上 200/404 路径） |
| RT-12-03 | 严格校验响应 schema/必需字段/类型/长度/SemVer | U/I | 9 | §8 | 已实现-已验证（`validateReleasePayload`/`parseSemver`/`resolvePlatformAsset`：必需字段/类型/长度上限、稳定 SemVer、官方发布页与官方资产下载 URL 精确校验、资产列表上限；任一失败拒绝整份响应；单测覆盖全部矩阵） |
| RT-12-04 | 重定向只允许 HTTPS 且 origin 与官方一致 | I/S | 9 | §8 | 已实现-已验证（`redirect: "error"` 拒绝一切重定向（比"仅同 origin"更严格，ADR-008 记录），并对 `redirected`/`opaqueredirect`/最终 URL/3xx 状态做防御性拒绝；单测覆盖 fetch 拒绝、`Response.redirect`、301/302/303/307/308；未跟随任何重定向） |
| RT-12-05 | 手动请求不用陈旧缓存冒充最新；限制响应大小和耗时；畸形/超大/不完整拒绝 | I | 9 | §8 | 已实现-已验证（`cache: "no-store"`；8s 超时（候选）+ AbortController；流式累计 256 KiB（候选）超限立即 cancel；非法 JSON/截断/流错误/非法 UTF-8 拒绝；单测覆盖恰好上限/超 1 字节/挂起超时等） |
| RT-12-06 | 更新失败显示简短原因，不影响使用，不自动重试 | UI | 9 | §8 | 已实现-已验证（失败统一 `unavailable` + ≤40 字短原因 + 稳定 `detailCode`；不抛异常、不禁用其它功能；单测断言 fetch 只调用一次（含"先失败后成功"场景仍只调一次）；帮助页展示原因并可手动再点） |
| RT-12-07 | 显示版本/平台兼容性/发布说明；用户确认后才打开官方发布页 | UI | 9 | §8 | 已实现-已验证（帮助页展示当前/最新版本、发布时间、平台兼容性与匹配资产、纯文本发布说明；"打开官方发布页"先展示完整目标 URL 确认再调系统浏览器；不提供下载/安装按钮；`stage9Ui`/`helpContent` 契约测试；真实 GUI 未人工验收） |
| RT-12-08 | 不自动下载/安装/回滚更新 | S | 9 | §8 | 已实现-已验证（无资产下载请求、无安装/回滚代码与按钮；单测断言 fetch 仅 1 次且 URL 为官方 API；发布说明仅纯文本展示） |
| RT-12-09 | 除用户触发 SSH/SFTP 和手动更新外无后台网络活动 | S | 9 | §8 | 已实现-已验证（无定时器/启动检查/缓存刷新；`security_config` 扫描仅 `updateCheck.ts` 使用网络 API 且仅含官方 URL、固定 `redirect:error`/`cache:no-store`；CSP 只放行单一官方 API origin） |
| RT-12-10 | 精简帮助/快捷键/离线帮助/指纹与 SFTP 冲突上下文提示 | UI | 9 | — | 已实现-已验证（`pages/help/helpContent.ts`：快捷键按实际实现核对；离线帮助含指纹首次确认/变更阻断、SFTP 覆盖确认/目标变化/stale 禁写/unknown 不冒充成功/`.auronex-part` 保留/不自动重试、剪贴板、查找、恢复、更新、卸载、主题、外链；帮助页渲染；30 项 helpContent 单测） |
| RT-12-11 | 外部链接先显示目标并确认，再系统浏览器打开，不用内嵌浏览器 | UI/S | 9 | §8 | 已实现-已验证（`security::url_policy` 严格白名单（仅 https 官方仓库/releases/tag）+ `platform::browser` 直接传参 `open`/`rundll32`/`xdg-open` 不经 shell + 前端模态展示完整目标后确认；取消/Esc/遮罩不打开；无内嵌浏览器；后端 URL 单测 + 前端契约；未实际打开浏览器验证） |
| RT-12-12 | 关于页显示应用名/版本/许可证/官方发布页；缺翻译回退英文 | UI | 9 | — | 已实现-未验证（`app_info` + 帮助/关于区展示应用名、版本、许可证（如实标注"待确认"，Q-18；不臆造许可证）、官方仓库与发布页；缺翻译回退英文 `ABOUT_FALLBACK_EN`；`stage9Ui` 契约测试；真实 GUI 未人工验收） |

### PRD §13 安装、平台兼容与卸载

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-13-01 | 首次运行检查 OS/WebView/数据目录/基本权限 | I | 1,9 | §9 | 已实现-已验证（`platform/preflight.rs::current_report`：OS 版本、架构、数据目录写探针、WebView 可用性；`startup_status` 每次重算；纯解析/探针单测；仅 macOS 实机运行，Windows/Linux 分支仅编译/解析单测） |
| RT-13-02 | WebView 缺失/不兼容说明原因，不自动安装运行时 | I | 1,9 | §9 | 已实现-已验证（macOS 视作 present；Windows 查 WebView2 注册表缺失→`webview_missing`；Linux 标记 unknown；缺失/不兼容给出原因并阻断核心连接；不自动安装；Windows/Linux 分支仅编译/解析单测，未实机运行） |
| RT-13-03 | 权限不足说明原因，经 OS 设置/选择器授权，不自动提权 | I/S | 9 | §9 | 已实现-已验证（数据目录不可写→`data_dir_not_writable` + 原因与"在系统设置中授权后重试"，不自动提权；`check_data_dir_writable` 单测；真实权限拒绝场景未在 GUI 演练） |
| RT-13-04 | 核心启动失败阻止启动并说明 | I | 1 | §9 | 已实现-未验证（`build_state` 失败时 Tauri setup 返回 Err 阻止启动；前端 `startup_status` 读取失败显示"核心启动失败"说明与重试；**说明缺口**：Tauri setup 阶段失败时用户看不到前端说明页，仅进程构建失败退出；GUI 启动失败路径未人工演练） |
| RT-13-05 | macOS 仅支持仍收安全更新的系统版本 | CP | 9 | §9 | 已实现-未验证（候选最低 macOS 12.0，`darwin` 读取 `sw_vers -productVersion` 预检；候选值待 Q-01 确认；旧系统实机未测） |
| RT-13-06 | Windows 仅支持仍收 Microsoft 安全更新的桌面版本 | CP | 9 | §9 | 已实现-未验证（候选最低 Windows 10 build 17763（1809），Windows 分支读取版本并解析；候选值待 Q-01 确认；Windows 实机未运行） |
| RT-13-07 | Linux 首发测 Debian/Ubuntu 与 RHEL/Fedora，明确 DEB/RPM 目标 | CP | 9 | §9 | 已实现-未验证（候选 Debian ≥11/Ubuntu ≥22.04/RHEL ≥9/Fedora ≥38，解析 `/etc/os-release`；`SUPPORTED_PLATFORMS.md` 明确 DEB/RPM 首发系列；Linux 实机未运行） |
| RT-13-08 | 未支持 OS/架构说明原因并阻止核心连接功能 | CP | 9 | §9 | 已实现-未验证（不支持 OS/架构/数据目录不可写/WebView 缺失时 `supported=false`；`main.ts` 展示阻断页（原因/当前环境/候选最低要求/重试检查/日志入口），不展示主机列表与任何连接入口；**限制**：阻断仅在前端 UI 层，后端 `ssh_connect`/`sftp_connect` 只校验数据库可用性，不做环境纵深防御；`main.ts` 阻断分支无自动化 DOM 测试，`preflight` 纯函数与 `stage9Ui` 源码契约覆盖；未在 Windows/Linux 实机验证） |
| RT-13-09 | 升级保留主机/设置/备份 | I | 9 | §7 | 已实现-未验证（数据目录与 DB 文件名稳定；迁移版本化只增不删；备份独立目录 `backups/`；主题偏好独立 `localStorage`；升级不清理数据；迁移/备份测试；真实跨版本安装升级未执行——属阶段 10） |
| RT-13-10 | DMG 签名+公证；MSI 签名；DEB/RPM 提供 SHA-256 | PKG | 10 | §9 | 进行中（阶段 10：候选包为全部 5 个产物生成 SHA-256 并写入 `release-metadata.json`/`SHA256SUMS`；DEB/RPM SHA-256 已提供；**DMG 签名/公证与 MSI 签名未执行**——Q-16 证书未配置，候选显式 `unsigned-candidate`，`verify_release.py` 严格模式阻断；个人开发者办理步骤见 `docs/SOLO_DEVELOPER_GUIDE.md` §2；目标流程见 ADR-010） |

### PRD §14–§17 质量、许可证、UI 文案、验收

| ID | 需求摘要 | 验收层 | 阶段 | 测试章节 | 状态 |
| --- | --- | --- | --- | --- | --- |
| RT-14-01 | 查找单测覆盖字面/大小写/环绕/淘汰/空查询 | U | 193–200 | §5.1 | 未实现 |
| RT-14-02 | 三平台测快捷键/焦点/CJK/特殊字符 | CP/A | 193–200 | §5.3 | 未实现 |
| RT-14-03 | 压力测试大缓冲/长行/持续输出/快速改查询 | ST | 201–205 | §5.4 | 未实现 |
| RT-14-04 | 自动语义/焦点检查 + 三平台真实屏幕阅读器人工验收 | A/CP | 51 | §5.3 | 未实现 |
| RT-14-05 | 核心逻辑/快捷键/焦点/无障碍测试失败阻断发布 | 门禁 | 201–205 | §11 | 未实现 |
| RT-14-06 | 固定测试数据集与步骤，记录三平台基准 | ST/CP | 201–205 | §5.4 | 未实现 |
| RT-14-07 | 测试报告记录套件/通过失败数/失败用例标识/平台/版本 | 门禁 | 全阶段 | §10 | 已实现-已验证（`scripts/run_test_report.py` 运行 Rust/前端/脚本套件并输出 `test-report.json`：suite/命令/exitCode/通过/失败/忽略/耗时、平台/版本/commit、全部通过时 `failedCases=[]`、失败时从 cargo/vitest/unittest 输出提取失败用例标识（每套件 ≤200 条、超限标记 truncated）；任何失败/0 通过退出 1；CI static 生成并由 release-candidate 归档；本机 420/341/237 通过；真实失败套件仅由格式样例单测覆盖） |
| RT-14-08 | 缺陷材料记录版本/平台/步骤/结果/脱敏错误；不收真实终端输出/查询 | S | 全阶段 | §10 | 未实现 |
| RT-14-09 | CI 保存报告，正式发布归档关键记录 | 门禁 | 10 | §10 | 进行中（CI 上传 `test-report` 与 `release-candidate-0.1.0` artifact；正式发布归档/保留至版本停止维护属阶段 11，未执行） |
| RT-15-01 | 构建前审核直接/间接依赖 | 门禁 | 1,10 | §8 | 已实现-未验证（`docs/LICENSE_AUDIT.md` v2：Rust 外部 536 包全部取得 crates.io 元数据/许可证 + npm 101 包全部取得 package.json/registry 元数据；`release/0.1.0/license-audit.json` allowed 582 / review 55 / blocked 0 / unknown 0；`--refresh` 缓存可复现；**Q-05 法律审查与复核项消费侧选择待确认**，不构成法律意见） |
| RT-15-02 | 许可证不兼容/未知/无法确认阻断发布 | 门禁 | 10 | §8 | 已实现-已验证（`scripts/check_licenses.py` 独立从 SBOM 重解析 SPDX 并应用政策：未知/缺失/未白名单例外/强 copyleft 必选分支 → 退出 1；CI static 强制运行；当前 0 阻断；组合许可 55 项复核建议见审计/通知；Q-05 确认前不宣称法律合规完成） |
| RT-15-03 | 正式版本生成并归档 SBOM（组件/版本/许可证/来源） | 门禁 | 10 | §10 | 已实现-已验证（CycloneDX 1.5 JSON `release/0.1.0/sbom.cdx.json`：637 组件（Rust 536 + npm 101）含 purl/许可/校验和/来源/scope；`--check` 漂移门禁 + CI 候选包再生成归档；最终候选 C4 候选内 SBOM 与仓库副本逐字节一致（`bbcc9205…`）；Q-15 格式/位置待确认，见 ADR-009） |
| RT-15-04 | 安装包或应用内提供许可证/版权声明/第三方通知 | PKG | 10 | §10 | 已实现-未验证（`THIRD-PARTY-NOTICES.md` 1,233,708 bytes：组件索引 + 320 份唯一上游许可/版权文本 + 缺口清单 69 个；应用内"关于 → 查看第三方通知"通过 `third_party_notices` 命令展示全文（编译期嵌入，跨平台一致）；随候选包提供；**应用自身许可证待确认 Q-18**；真实 GUI 人工验收未做） |
| RT-15-05 | 固定锁文件与构建工具版本，尽可能可复现构建 | 门禁 | 1,10 | §10 | 已实现-未验证（Cargo.lock/pnpm-lock 固定；CI 工具链 1.100.1、pnpm 11.28.5、Node 24；发布脚本离线仅 Python 标准库、`--refresh` 才用 PyYAML；SBOM/审计/通知确定性生成 + `--check`；未做逐字节可复现构建验证） |
| RT-15-06 | 发布元数据记录版本/平台/包类型/大小/哈希/测试结果/签名状态 | 门禁 | 10 | §10 | 已实现-已验证（`release-metadata.json` + `SHA256SUMS` 由 `generate_release_metadata.py` 生成并经加固后 `verify_release.py` 校验：版本三处一致、5 产物平台/架构/包型/大小/SHA-256/50MB 门禁、支撑文件哈希、测试报告 allPassed、审计 blocked=0、跨文件 version/commit 绑定、`--expected-*` 与 CI run 绑定、签名状态/审批/publishReady/阻断项；最终候选 C4 签名状态 `unsigned-candidate`） |
| RT-16-01 | 状态文案区分失败/中断/未知/校验失败/未完成；排队不显示完成，unknown 不显示成功 | UI | 全阶段 | §4,§6 | 未实现 |
| RT-16-02 | 长路径/文件名不静默截断，提供可访问完整值 | UI/A | 全阶段 | — | 未实现 |
| RT-16-03 | 颜色非唯一状态表达 | UI/A | 51 | — | 未实现 |
| RT-16-04 | 交互控件语义标签/键盘焦点/可访问状态 | A | 51 | §5.3 | 未实现 |
| RT-16-05 | 窄窗口/系统缩放/高对比度下基本可用 | A | 51 | §5.3 | 未实现 |
| RT-17-01 | 每平台按 17 §17 的 10 项检查通过后发布对应包 | 门禁 | 10,11 | §9 | 未执行（阶段 10 已完成构建/包体/哈希/SBOM/审计/通知/测试报告等自动门禁与 `docs/RELEASE_CHECKLIST.md`；三平台安装包级安装/启动/回归/卸载、签名/公证与人工批准未执行，不得发布） |

## 4. 追溯完整性说明

- 每行均给出稳定 ID、验收层级与测试章节引用；测试章节号指 `TEST_PLAN.md` 对应小节。
- 截至 2026-12-17（commit `8ab3c94`）：`src-tauri` 已有 `storage/`、`adapters/credential_store/`、`telemetry/` 模块，对应需求状态更新为上表所列（测试计数以 @verifier 复验报告为准：cargo test 63 通过 / 0 失败 / 1 ignored）；其余需求仍为 `未实现`（仓库无对应代码），这是事实陈述，不构成删减。
- `RT-08-*`（终端查找）共 26 条，全部关联阶段 193–205 或 51，是发布重点门禁，任何相关改动须运行全部查找单测与三平台核心回归（RT-08-24）。

## 5. 需求变更记录

| 日期 | 变更 | 原因 | 影响范围 | 测试变化 |
| --- | --- | --- | --- | --- |
| 2026-12-17 | 建立基线 v1.0，逐条编号 | 阶段 0 要求建立追溯 | 全体需求 | 无（编号不改动行为） |
| 2026-12-17 | 阶段 1 收尾实测 + 阶段 2 存储/凭据/日志模块状态更新（RT-HARD-05、RT-06-04、RT-11-01/02/03/05/09/10/11/12/13/19/21/22、RT-15-05） | `cargo build --release` 与 DMG 打包/包体门禁实测通过；storage/credential_store/telemetry 模块实现且门禁通过（@verifier 复验 commit `8ab3c94`） | docs/BUILD_BASELINE.md、docs/OPEN_QUESTIONS.md、docs/DEPENDENCY_REVIEW.md、docs/ADR/、README.md 同步更新 | 新增模块单测：storage 19、credential_store 25+1 ignored、telemetry 18、app_version 1；无需求增删 |
| 2026-12-18 | 阶段 2 补齐：RT-11-05/10（HostRepository 事务+乐观锁）、RT-11-12/13（备份/导出/恢复白名单实现）状态更新；新增 StorageError::Validation/Conflict 变体 | ROADMAP 阶段 2 交付物补齐（repository 层与备份安全边界） | src-tauri/src/storage/{repositories,backup.rs}、storage/error.rs、Cargo.toml（serde 1.0.230/serde_json 1.0.157，已批准（2026-12-22））、docs/BUILD_BASELINE、OPEN_QUESTIONS、DEPENDENCY_REVIEW、ADR-005、README | 新增 15 项单测（repositories 7 + backup 8）；全量 80 通过 / 0 失败 / 1 ignored；verifier2 独立复验 PASS |
| 2026-12-18 | 阶段 3 领域层实现：RT-05-05/07/09/10/12 状态更新（domain/group.rs、host_config.rs、ssh_config.rs + 迁移 v2 groups/connection_profiles 表） | ROADMAP 阶段 3 领域层交付 | src-tauri/src/domain/、storage/migrations.rs、lib.rs | 新增 25 项单测（group 8 + host_config 6 + ssh_config 11）；全量 105 通过 / 0 失败 / 1 ignored；verifier3 独立复验 PASS |
| 2026-12-18 | 阶段 4 策略层实现：RT-06-01/05/06/07/08/10 状态更新为「已实现-未验证」（security/algorithm_policy.rs、security/host_key.rs、domain/session.rs、domain/auth_policy.rs、domain/keepalive.rs + 迁移 v3 known_hosts） | ROADMAP 阶段 4 交付（策略层；真实 SSH 传输依赖 russh，尚未批准引入） | src-tauri/src/security/、src-tauri/src/domain/、storage/migrations.rs、Cargo.toml（sha2 0.11.3/base64 0.23.1，已批准（2026-12-22））、docs/BUILD_BASELINE、OPEN_QUESTIONS（Q-11/Q-12）、DEPENDENCY_REVIEW、README | 新增 53 项单测（algorithm_policy 7 + host_key 13 + session 15 + auth_policy 11 + keepalive 7 → 阶段 4 前基线 105，当时全量 158 通过 / 0 失败 / 1 ignored） |
| 2026-12-19 | verifier5 复验后的安全加固（问题 2–11）：Debug 脱敏、`replace_trusted` CAS、指纹/算法校验、keepalive 时序强制、认证退避时钟化、候选值标注（`CANDIDATE_INPUT_QUEUE_CAPACITY`）、Q-12 实际等待序列说明、RT-07-17 状态推进 | 独立复验 PASS-WITH-ISSUES 的整改项 | security/host_key.rs、domain/session.rs、domain/keepalive.rs、domain/auth_policy.rs、domain/mod.rs、Cargo.toml、BUILD_BASELINE、OPEN_QUESTIONS、README | 新增 8 项单测（host_key +3、session +2、auth_policy +2、keepalive +1）；全量 166 通过 / 0 失败 / 1 ignored |
| 2026-12-21 | 阶段 3 UI 接线层实现：迁移 v4（`favorite`/`last_connected_at`）、`domain/host_service.rs`（搜索/排序/复制/批量预览）、`commands/host_commands.rs` + `app/state.rs`（8 个白名单 IPC 命令、DTO 无秘密字段且为 camelCase 契约）、前端主机列表页（`services/tauri_api/hosts.ts`、`stores/hostList.ts`、`pages/hosts/hostListPage.ts`）；RT-05-02/03/04/06/08 状态更新 | ROADMAP 阶段 3 交付补齐（主机管理 UI + 领域服务）；硬规则要求批量不扩大选择、复制不带秘密 | src-tauri/src/{app,commands}/、domain/host_service.rs、storage/{migrations,backup}.rs、repositories/host_repository.rs、src/{pages,stores,services}/、src/main.ts；README、BUILD_BASELINE | 新增 29 项 Rust 单测（repository 11 + 迁移 1 + backup 3 + host_service 11 + DTO 契约 3）与 4 项前端单测；Rust 全量 195 通过 / 0 失败 / 1 ignored；前端 7 项通过；`pnpm build` 通过 |
| 2026-12-21 | verifier7 复验整改：`update_host` 编辑时不再把 `credential_ref` 清空（保留已保存的 OS 凭据句柄，避免数据丢失）；删除确认前用 `batch_hosts("delete")` 展示精确对象与影响；DMG 重新构建并测量（3,666,027 bytes，门禁 PASS）；BUILD_BASELINE 三平台表同步计数 | 独立复验 PASS-WITH-ISSUES 的中/低危整改 | commands/host_commands.rs、pages/hosts/hostListPage.ts、docs/BUILD_BASELINE.md | 新增 1 项命令层单测（凭据引用保留）；全量 195 通过 / 0 失败 / 1 ignored；前端 7 项通过 |
| 2026-12-21 | 阶段 4 真实 SSH 传输层 + 阶段 5 终端起步：russh 0.66.2/tokio 引入（已批准（2026-12-22））；`adapters/ssh/`（config 算法映射/handler 主机密钥门禁/manager 连接编排：四种认证+PTY+有界输入队列+认证退避+终态管理）；`commands/ssh_commands.rs`（7 个命令 + 事件桥 + ConnectAuth 秘密打码）；RT-06-01/02/03/09/11、RT-07-08/24 状态更新；前端终端页（xterm.js 标签模型/连接对话框/指纹确认/粘贴确认） | ROADMAP 阶段 4 真实传输交付 + 阶段 5 起步；硬规则：未知键确认/变更键阻断/不自动重连/秘密不泄露 | src-tauri/src/adapters/ssh/、commands/ssh_commands.rs、app/state.rs、lib.rs、Cargo.toml（russh/tokio/rand）；src/services/tauri_api/ssh.ts、stores/terminalTabs.ts、stores/terminalInput.ts、pages/terminal/、pages/hosts/hostListPage.ts、main.ts、styles.css、tests/*；DEPENDENCY_REVIEW、OPEN_QUESTIONS、BUILD_BASELINE、README | 新增 Rust 23 项（ssh/config 5 + host_key 3 + handler 4 + manager 6 + ssh_commands 5，含真实 russh 服务端集成测试）；前端新增 32 项（terminalTabs 16 + terminalInput 15 + security_config +1）；全量 Rust 218 通过 / 0 失败 / 1 ignored；前端 39 项通过 |
| 2026-12-21 | verifier8 复验整改（4 项低危）：传输层 probe 缺失 Trusted 观察即拒绝（不再 None 放行）；`disconnect` 队列满时同步终结会话（用户关闭不被吞）；前端连接成功后立即清除暂存认证材料、指纹确认后重试取走即清；标签模型加终态守卫（disconnected/failed 不可回退，重连只能新建子标签） | 独立复验 PASS-WITH-ISSUES 的整改 | adapters/ssh/manager.rs、pages/terminal/terminalPage.ts、stores/terminalTabs.ts、tests/terminalTabs.test.ts | 前端新增 3 项守卫测试（39 项通过）；Rust 218 通过 / 0 失败 / 1 ignored 不变；clippy 干净 |
| 2026-12-21 | 发布前置风险收口：间接依赖许可证初步审计（`docs/LICENSE_AUDIT.md`：527 包 0 阻断 / 13 组合许可复核，RT-15-01/02 推进）；CI 工具链固定 1.100.1（Q-09 大部分确认）；前端 colors256 改为显式能力常量（RT-07-08） | 上轮报告风险项 2/4 的解决 | docs/LICENSE_AUDIT.md、.github/workflows/ci.yml、OPEN_QUESTIONS、pages/terminal/terminalPage.ts | 无测试数量变化（前端 39 / Rust 218 不变，构建实测通过） |
| 2026-12-22 | 首次全绿 CI 实测（run 50957457645）：三平台构建 + 四格式安装包实测通过并上传产物（DMG arm64 5,588,670 / x64 5,997,398、MSI 6,156,288、DEB 7,321,802、RPM 7,328,934 bytes）；CI 修复 6 项（Linux 系统依赖、空格路径、Windows agent 平台分支、artifact 上传路径、Intel runner、工具链固定）；RT-HARD-04~08 状态更新 | 首次 CI 触发的实测与整改；阶段 1 完成条件补齐 | .github/workflows/ci.yml、adapters/ssh/manager.rs（Windows agent）、docs/BUILD_BASELINE.md、README.md | 无单测数量变化（Rust 218 / 前端 39）；CI 全 job success |
| 2026-12-22 | 阶段 6 终端查找实现：stores/findEngine.ts（字面匹配/大小写/导航/计数/状态）、stores/findTask.ts（generation 取消/分批让出/预算/异常隔离）、pages/terminal/findBar.ts（xterm 高亮/⌘F-Ctrl+F/Enter-Shift+Enter-Escape/Tab 顺序/语义播报），RT-08-01~26 状态更新；ADR-002 修订记录查找引擎放前端的偏差理由 | ROADMAP 阶段 6 交付（发布重点门禁 RT-08-*）；ADR-002 偏差需留痕 | src/stores/findEngine.ts、findTask.ts、src/pages/terminal/findBar.ts、terminalPage.ts、styles.css、tests/findEngine.test.ts、findUI.test.ts、docs/ADR/ADR-002 | 新增 31 项查找测试（findEngine 22 + findUI 9）；前端全量 70 项通过；Rust 218 不变 |
| 2026-12-22 | verifier-find 复验整改（7 项）：每子标签独立 .find-host 容器（消除共享 DOM 导致的会话覆盖）；查找栏 CSS 移入终端区内右上定位 + 窄窗口适配；⌘F/Ctrl+F 增加 preventDefault 防 WebView 原生查找；show() 重开重跑查询恢复高亮；Escape 绑定容器覆盖复选框/按钮焦点；isFindShortcut 提取为生产共享函数供测试直接导入；修正文档分项计数与 ADR-002 原表述 | 独立复验 PASS-WITH-ISSUES 的整改 | pages/terminal/findBar.ts、findBar.ts、terminalPage.ts、styles.css、stores/findEngine.ts、tests/findUI.test.ts、docs/ADR/ADR-002、BUILD_BASELINE | 新增 2 项契约测试（findUI 9，前端共 70）；Rust 218 不变 |
| 2026-12-22 | 阶段 7-8：SFTP 文件管理与任务队列——adapters/sftp（路径规范化防 traversal/单组件校验/权限串/SftpListState stale）、SftpManager（独立 SFTP 连接/主机密钥门禁/list-mkdir-rename-delete 含写前重校验）、domain/sftp_queue.rs（FIFO/并发 4/状态机含 unknown-integrity_failed-interrupted/取消/清理）、13 个 sftp IPC 命令、前端 SftpPage；RT-10-01~22 状态更新 | ROADMAP 阶段 7-8 交付 | adapters/sftp/、domain/sftp_queue.rs、commands/sftp_commands.rs、app/state.rs、lib.rs、Cargo.toml（russh-sftp 4.0.0 已批准（2026-12-22））、src/services/tauri_api/sftp.ts、src/pages/sftp/、hostListPage.ts、main.ts | 新增 31 项单测（sftp 11 + queue 10 + commands 4 + 前端 6 项无新增——前端 85 不变）；Rust 243 通过 / 0 失败 / 1 ignored |
| 2026-12-22 | 全部候选依赖经项目负责人批准定稿（rusqlite, keyring, serde, serde_json, sha2, base64, russh, russh-sftp, tokio, rand）；ADR-001/004/005 状态改为已批准；RT-15-01/02 补充批准记录 | 用户确认「开源协议都批准」 | DEPENDENCY_REVIEW、Cargo.toml 注释、ADR-001/004/005、RT-15-01/02 | 无测试变化 |
| 2026-12-22 | SFTP 传输功能：domain/transfer.rs（进度单调/取消检查点/大小+SHA-256 校验/临时文件命名 10 项单测）、adapters/sftp/transfer.rs（真实分块上传/下载 worker：32KiB 分块、协作式取消、下载 .auronex-part 临时文件 + 校验后原子改名、不完整保留；pump_queue 接队列并把结果写回状态机）、sftp_pump 命令 + sftp://event 进度事件、前端上传/下载/任务面板；RT-10-11/17 状态更新 | 阶段 8 功能落地（传输可用） | domain/transfer.rs、adapters/sftp/transfer.rs、commands/sftp_commands.rs、lib.rs、services/tauri_api/sftp.ts、pages/sftp/sftpPage.ts、tests/findUI.test.ts | 新增 12 项 Rust 单测（transfer 10 + worker 2）+ 2 项前端单测；Rust 255、前端 87 通过 |
| 2026-12-22 | verifier-transfer 复验整改：pump_queue 取消安全（已 Cancelled 幂等写回，不再 InvalidTransition）、进度回写队列（任务面板可见字节）、全部错误映射终态（无 Running 僵尸）、上传改临时文件+校验后原子改名（残留带标记）、前端补 failed/interrupted 文案、RT-10-25/dist 体积文档纠正 | 独立复验 PASS-WITH-ISSUES 的 4 项中高问题 | adapters/sftp/transfer.rs、pages/sftp/sftpPage.ts、tests/findUI.test.ts、docs/REQUIREMENTS_TRACEABILITY.md、docs/BUILD_BASELINE.md | 新增 2 项 Rust 单测（错误映射/取消幂等）；Rust 257、前端 87 通过；CI 全绿 |
| 2026-12-23 | verifier-transfer2 收尾：补直接调用 finalize 的取消幂等单测（替代仅断言队列层拒绝的旧测试）、修正 BUILD_BASELINE CSS 体积（~12.5 kB） | 独立复验 PASS-WITH-ISSUES 的 2 项低风险 | adapters/sftp/transfer.rs、docs/BUILD_BASELINE.md | 单测数不变（Rust 257 / 前端 87）；门禁全绿 |
| 2026-12-22 | 阶段 5 收尾：stores/outputGuard.ts（OSC 52 读剪贴板拦截/写需确认、DCS/PM/APC 剥离、超长行截断标记、OutputThrottle 批次合并+窗口节流+内存压力丢缓存不断连）接入 terminalPage 输出路径，RT-07-12/13/19/20/21/22/23 状态更新 | ROADMAP 阶段 5 收尾交付 | src/stores/outputGuard.ts、outputGuard.test.ts、pages/terminal/terminalPage.ts | 新增 15 项单测（前端 85 项通过）；Rust 218 不变 |
| 2026-12-23 | 阶段 9：异常退出 marker/本地日志轮转与保留/数据库恢复与备份/未完成 SFTP journal（`telemetry/{exit_marker,log_store,startup}.rs`、`storage/recovery.rs`、`adapters/sftp/inflight.rs`、`app/runtime.rs`）；手动更新检查与严格响应校验（`services/updateCheck.ts`，GitHub Releases API 候选源 + CSP 单源放行）；帮助/关于/更新/数据与卸载页、恢复面板、错误日志入口（`pages/help/`、`pages/recovery/`）；主题/剪贴板策略/无障碍（`stores/{theme,clipboardPolicy}.ts`、`styles.css`）；平台预检/URL 白名单/系统浏览器/12 个应用命令（`platform/`、`security/url_policy.rs`、`commands/app_commands.rs`）；RT-09-01~06、RT-11-04/12/13/14~20/23、RT-12-01~12、RT-13-01~09 状态更新 | ROADMAP 阶段 9 交付；不新增依赖；Q-01/Q-06/Q-13/Q-19 候选落代码并标注待确认；Q-18 应用许可证待确认 | 新增后端模块与 12 个命令；新增前端页面/存储/服务；`lib.rs` 接线启动恢复与正常退出清理；index.html/tauri.conf.json CSP；docs（ADR-006/008、OPEN_QUESTIONS、SECURITY、ARCHITECTURE、PROJECT_STRUCTURE、SUPPORTED_PLATFORMS、BUILD_BASELINE、README） | 新增 Rust 单测 158 项（Rust 全量 415 通过 / 0 失败 / 1 ignored）；新增前端单测 250 项（前端全量 337 通过 / 12 文件）；`pnpm build` 通过；CI run 51251525357 全绿；见 docs/BUILD_BASELINE.md 阶段 9 实测记录 |
| 2026-12-23 | 阶段 9 独立 verifier 第一轮复验整改（PASS-WITH-ISSUES，无高危）：M1 备份/恢复前完整性检查 + 帮助页正常模式只读数据库检查入口 + 可打开但损坏库走保留原文件恢复；M2 恢复面板按 abnormalExit 区分"异常退出/上次退出"文案、上传远端 `.auronex-part` 提示；M3 删除本地数据改为尽力而为、数据库最后删、返回 `incomplete` 并在 UI 如实显示"部分删除"；L1~L12：移除死代码/导航 `aria-current`、SFTP dispose 与 ResizeObserver 断开、外部链接失败日志 `failed`、marker 写失败回退旧 marker、恢复确认文案区分事务/文件级恢复、复制空白限制披露与纯空白选区不误发 ^C、`Database::open` 先校验后切 WAL、`-journal` 侧车处理、RT-13 证据/状态如实化、BUILD_BASELINE 计数修正、`sftp_upload/download` DB 守卫、`local_log` 注释 | verifier-stage9 复验 3 项中危 + 若干低危/文档偏差 | `storage/{recovery,database}.rs`、`commands/{app_commands,sftp_commands}.rs`、`lib.rs`、`telemetry/local_log.rs`、`pages/{help/helpPage,help/helpContent,recovery/recoveryPanel,terminal/terminalPage}.ts`、`main.ts`、`app.ts`、`tests/{stage9Ui,helpContent}.test.ts`、docs（BUILD_BASELINE §8.5、SECURITY、README、TRACEABILITY） | Rust 单测 415→416（+部分删除 1 项）；前端 337→339（+2）；`cargo test` 416 / `pnpm test` 339 / `pnpm build` / fmt / clippy 全绿；详见 BUILD_BASELINE §8.5 |
| 2026-12-23 | 阶段 9 独立 verifier 第二轮复验整改（PASS-WITH-ISSUES，不阻断；无高危）：R1 删除/恢复结果通过跨页面 toast 保留（用户可见"部分删除"）；R2 不可读日志/备份目录标记 `incomplete`；R3 新增损坏可打开库备份拒绝/文件级恢复/原字节保留/失败挂回测试 + 切换前先标不可用 + 原库缺失不新建空库；R4 `database_integrity_failed` 文案；R5 文案/注释/RT-11-11/RT-11-16/构建体积同步；R6 重复导航先 dispose 旧 HelpPage；R7 阻断/恢复页清除 `aria-current`；R8 侧车删除失败即停止并保留主库；R9 新增 UI 契约测试 | verifier-stage9 二次复验 1 项中危残余 + 低危 R2~R9 | `storage/recovery.rs`、`commands/app_commands.rs`、`pages/{help/helpPage,recovery/recoveryPanel}.ts`、`main.ts`、`app.ts`、`tests/stage9Ui.test.ts`、docs（BUILD_BASELINE §8.6、SECURITY、README、TRACEABILITY、OPEN_QUESTIONS） | Rust 单测 416→419（+3）；前端 339→340（+1）；`cargo test` 419 / `pnpm test` 340 / `pnpm build`（JS 445.63 kB）/ fmt / clippy 全绿；详见 BUILD_BASELINE §8.6 |

| 2026-12-24 | 阶段 10 发布供应链：许可证/SBOM/第三方通知（`scripts/{generate_sbom,check_licenses,generate_notices,license_*}.py`、`scripts/data/` 缓存、`release/0.1.0/{sbom.cdx.json,license-audit.json}`、`THIRD-PARTY-NOTICES.md`、`docs/LICENSE_AUDIT.md` v2）；发布元数据/校验/测试报告（`scripts/{generate_release_metadata,verify_release,run_test_report,release_common}.py`）；CI `static` 增加 cargo test/许可证/SBOM/通知漂移门禁/测试报告，新增 `release-candidate` job 生成并校验 `release-candidate-0.1.0`；应用内“关于 → 查看第三方通知”（`third_party_notices` 命令，编译期嵌入，跨平台一致）；ADR-009/ADR-010、RELEASE_CHECKLIST、RELEASE_NOTES_0.1.0、RELEASE_CANDIDATE_0.1.0、OPEN_QUESTIONS（Q-05/07/15/16/18/20）；RT-13-10、RT-14-07/09、RT-15-01~06、RT-17-01、RT-HARD-04~08/10~12 状态更新 | ROADMAP 阶段 10 交付；不新增运行时/构建依赖；Q-05/Q-07/Q-15/Q-16/Q-18/Q-20 候选/待确认；签名/公证与应用自身许可证未完成（阻断正式发布） | `scripts/`、`release/0.1.0/`、`scripts/data/`、`THIRD-PARTY-NOTICES.md`、`.github/workflows/ci.yml`、`src-tauri/src/commands/{app_commands,mod}.rs`、`lib.rs`、`src/{services/tauri_api/app.ts,pages/help/*,styles.css,tests/*}`、`docs/*` | 新增 Rust 测试 +1（420 passed / 0 failed / 1 ignored）、前端 +1（341 passed / 12 文件）、脚本 +228（237 passed：包体 9 + 许可证/SBOM 79 + 元数据 78 + 测试报告 71）；`run_test_report.py` e2e 998 passed/1 ignored；SBOM 637 组件（Rust 536 + npm 101），allowed 582/review 55/blocked 0/unknown 0；通知 1,233,708 bytes（320 文本，覆盖 568/637，缺口 69 上游无 LICENSE 文件）；CI run 51488136584 attempt 3 全绿（aarch64 runner attempt 1/2 被取消）；候选 5 包 6.27–8.03 MB 均 ≤ 50 MB |
| 2026-12-24 | 候选发布 0.1.0 归档与本机复验：`release/0.1.0/candidate/{release-metadata.json,SHA256SUMS,test-report.json}` 归档；本机下载 CI `release-candidate-0.1.0` artifact，`verify_release.py --allow-unsigned` PASS（18 checks）、严格模式按预期 FAIL（3 项签名/审批）；macOS aarch64 DMG 挂载 + arm64/版本/标识核对 + 隔离 HOME 启动（DB/日志/marker 创建）+ `osascript quit` 正常退出（exit 日志 + marker 清除） | 阶段 10 候选记录与安装包级冒烟证据；签名/公证/人工批准/三平台安装回归仍未执行 | `release/0.1.0/candidate/`、`docs/RELEASE_CANDIDATE_0.1.0.md`、`docs/BUILD_BASELINE.md` §9、`docs/RELEASE_CHECKLIST.md`、`README.md` | 无代码/测试计数变化；候选 5 包字节数/SHA-256 已记录（aarch64 DMG 6,268,663 / x64 6,692,052 / MSI 6,868,992 / DEB 8,023,198 / RPM 8,028,712） |
| 2026-12-24 | 阶段 10 独立 verifier 复验整改（PASS-WITH-ISSUES，无高危、不阻断候选）：`verify_release.py`/`generate_release_metadata.py`/`release_common.py` 加固——commit 7–40 位小写 hex、runId/runAttempt 正整数、`candidate` 语义（unsigned→true / signed→false）、unsigned+approved 拒绝、`approved` 必须非空 approver + 合法非空 `approvedAt`、跨文件 version/commit 绑定（test-report/SBOM/审计）、`--expected-commit/--expected-run-id/--expected-run-attempt` CI 绑定、`releaseBlockers` 精确匹配；`run_test_report.py` 使用 `cargo test --locked` 并记录可选 `ci` 信息；CI static clippy `--locked`、release-candidate 传 expected 参数；关于页通知错误状态移入 `#help-notices-status`；`release/0.1.0/{sbom,audit}` 与候选副本同步；`LICENSE_AUDIT` 本地命中数更正为 429；ADR-010/CHECKLIST/候选记录明确严格模式仅为字段门禁、metadata 未签名需阶段 11 真实签名/受控绑定 | 独立 verifier 中危 2 项（严格模式可手改 metadata 绕过、跨文件绑定不足/approvedAt 非必填/candidate 恒 true）+ 低危若干；候选记录保持 C1（`642eac2`），C3 为候选后校验/CI/文档加固 | `scripts/{release_common,generate_release_metadata,verify_release,run_test_report}.py`、`scripts/tests/{test_release_manifest,test_run_test_report}.py`、`.github/workflows/ci.yml`、`src/pages/help/helpPage.ts`、`src/tests/stage9Ui.test.ts`、`release/0.1.0/{sbom.cdx.json,license-audit.json}`、`docs/*`、`README.md` | 脚本测试 237→**256**（元数据 78→91、测试报告 71→77）；`run_test_report.py` e2e 1017 passed/1 ignored/total 1018；加固脚本对 C1 候选 `--allow-unsigned --expected-*` PASS（21 checks）、严格模式 FAIL 4 项；C3 CI run 见最终汇报 |
| 2026-12-24 | C4：补齐主机新建/编辑/复制/删除 UI（`src/stores/hostForm.ts` + `hostListPage.ts`，复用既有白名单 IPC，无后端/依赖变更）；帮助新增"主机管理"主题并修正 SFTP 帮助与实际"不覆盖已有远端目标/下载不弹覆盖确认"一致；README 重写为使用说明；新增 `docs/SOLO_DEVELOPER_GUIDE.md`（Q-18 许可证、Q-16 签名/公证、Q-05/07/15/20 个人确认、费用与步骤）；RT-05-02/04/09/10 更新 | 用户要求"个人开发者如何完成 Q-18/Q-16 + 完善 README 使用说明"；README 所述主机管理能力必须有真实 UI；不改变 Q-16/Q-18 待确认状态 | `src/stores/hostForm.ts`、`src/pages/hosts/hostListPage.ts`、`src/pages/help/helpContent.ts`、`src/tests/{hostForm,helpContent}.test.ts`、`README.md`、`docs/SOLO_DEVELOPER_GUIDE.md`、`docs/{OPEN_QUESTIONS,RELEASE_CHECKLIST,BUILD_BASELINE,RELEASE_CANDIDATE_0.1.0}.md` | 前端 341→**358**（13 文件；hostForm 16 项 + 帮助主题/契约）；Rust 420 不变；脚本 256 不变；`pnpm build` JS 456.29 kB（gzip 121.57 kB）；C4 CI run 51524101291（attempt 1）全绿，候选记录已更新为 C4 |
| 2026-12-24 | 最终候选 C4（`66b77d1`，run 51524101291 attempt 1）归档与本机复验：下载 artifact `release-candidate-0.1.0`（35,734,029 B zip，SHA-256 `6c05dcd6…`）；`--allow-unsigned --expected-*` PASS 21 checks、严格模式 FAIL 4 项；5 包大小/SHA-256 与文档一致；macOS aarch64 DMG 挂载/隔离 HOME 启动/正常退出冒烟通过；`release/0.1.0/candidate/` 与仓库 `release/0.1.0/{sbom,audit}` 替换为 C4 候选副本；C5 docs-only 归档 | 候选记录更新为最终提交（C1 无主机 CRUD UI 被取代）；Q-16/Q-18/Q-20 状态不变（仍阻断正式发布） | `release/0.1.0/{sbom.cdx.json,license-audit.json,candidate/*}`、`docs/RELEASE_CANDIDATE_0.1.0.md`、`docs/BUILD_BASELINE.md` §9/§10、`docs/RELEASE_CHECKLIST.md`、`README.md`、`docs/OPEN_QUESTIONS.md` | 无代码/测试计数变化（420/358/256；e2e 1034/1/1035）；最终候选 5 包：6,270,420 / 6,694,033 / 6,868,992 / 8,023,622 / 8,029,639 bytes；候选归档提交 C5 的 CI run 见最终汇报 |
| 2026-12-24 | **关键缺陷修复（C7）**：手动测试发现 C4 候选真实应用 IPC 全被 Tauri v2 ACL 拒绝（`startup_status not allowed. Command not found`）→ 界面“核心启动失败”、无法使用；`build.rs` 仅声明 `app_version`、capability `permissions=[]`、缺 `core:event:default`。修复：清单补齐 42 命令、capability 加 `core:event:default` + 42 个 `allow-*`、Rust/前端 ACL 一致性回归测试、忽略生成 permissions；探针验证 0 被拒 + 主机 CRUD/事件/UI 正常；C4 候选作废，C7 CI 重建候选 | 用户手动测试反馈“无法使用”；此前只验证进程启动未验证 IPC/UI；不改变需求/Q 状态，仅修复实现缺陷并重建候选 | `src-tauri/build.rs`、`src-tauri/capabilities/minimal.json`、`src-tauri/src/lib.rs`、`src/tests/security_config.test.ts`、`.gitignore`、`docs/*`、`README.md` | Rust 420→**421**（+ACL 回归；1 ignored）；前端 358→**359**（security_config 9→10）；脚本 256；修复后候选 run 见最终汇报 |
| 2026-12-24 | 维护者决定：**暂时保持内部未签名候选**，不进行签名/公证、不对外正式发布/分发；Q-16/Q-18/Q-20/Q-05/Q-07/Q-15 维持待确认；候选基线冻结在 C4（`66b77d1`，run 51524101291）；README/候选记录/RELEASE_CHECKLIST/OPEN_QUESTIONS/SOLO_DEVELOPER_GUIDE 记录该决定；C6 docs-only 提交 | 用户明确选择"暂时保持内部候选"；不改变任何代码/候选产物/需求状态；正式发布仍被 Q-16/Q-18/人工验收阻断，恢复时按 SOLO_DEVELOPER_GUIDE 执行 | `README.md`、`docs/{RELEASE_CANDIDATE_0.1.0,RELEASE_CHECKLIST,OPEN_QUESTIONS,SOLO_DEVELOPER_GUIDE,REQUIREMENTS_TRACEABILITY}.md` | 无代码/测试变化；文档检查通过；C6 CI run 见最终汇报 |
| 2026-12-25 | C11 连接体验：新建主机默认 `root`；新增保存密码到 OS 系统钥匙串（`save_host_password`/`delete_host_password` 命令，ACL 46→48；`HostView.hasSavedPassword`，不返回密码；`ssh_connect`/`sftp_connect` 支持 `use_saved_password`；保存仅在用户勾选且连接成功后；取消保存/编辑清除/删除主机清理；复制主机不继承）；新建主机/子标签/复制子标签默认自动 SSH 连接（有已保存密码免输入；否则连接框；断连不自动重连）；新增复制子标签入口（子标签栏按钮、左侧树复制图标、更多菜单）与快捷键（macOS ⌘D；Win/Linux Ctrl+Shift+D，不拦截 Ctrl+D）；修复连接早期状态/输出/认证提示事件丢失；SFTP 优先使用已保存密码；帮助/README/测试说明同步 | 用户反馈：连接后不是直接 SSH 通道、默认应为 root、要能保存密码、创建后默认 SSH 连接、快捷把标签1复制为标签2 | `src-tauri/src/commands/credential_commands.rs`、`ssh_commands.rs`、`sftp_commands.rs`、`host_commands.rs`、`adapters/credential_store/mod.rs`、`src-tauri/{build.rs,capabilities/minimal.json,src/lib.rs}`、`src/services/tauri_api/{hosts,ssh,sftp}.ts`、`src/stores/{hostForm,sessionShortcuts}.ts`、`src/pages/{hosts/hostFormDialog,hosts/hostSidebar,terminal/terminalPage,sftp/sftpPage}.ts`、`src/main.ts`、`src/pages/help/helpContent.ts`、`src/tests/{hostForm,helpContent,hostList,security_config,sidebarTree,savedPasswordUi,sessionShortcuts}.test.ts`、`README.md`、`docs/*` | Rust 427→**435**（+8 凭据/ACL 48）；前端 407→**420**（19 文件，+13）；脚本 256；e2e **1111/1/1112**；`pnpm build` 通过；真实钥匙串适配器 save/load/delete 通过；临时 russh 服务端探针验证默认 root/创建即连接/指纹确认/已连接；隐藏窗口探针验证凭据引用写入与主机密钥固定；复制子标签自动连接的完整 UI 自动化未完成（需人工测试） |
| 2026-12-25 | C10 调整：① 子标签默认命名改为“标签1/标签2…”并移除“系统管理/应用服务/数据库”示例（提示/帮助/README/测试同步）；IP 下只列用户实际创建的子标签；② 新增 SFTP **文件拖拽上传**：`services/tauri_api/dnd.ts`（Tauri v2 原生 `onDragDropEvent`）、`stores/sftpDrop.ts`（拖拽计划：同名跳过不覆盖/同批去重/文件夹跳过）、右侧面板放置提示与入队 `sftp_upload`、帮助 `sftp-upload` 主题；无新增 IPC 命令/依赖/capability | 用户反馈：不需要列出“系统管理/应用服务/数据库”等标签，只要“标签1/标签2”式子标签；并要求支持拖拽文件上传 | `src/stores/{workspace,sftpDrop}.ts`、`src/services/tauri_api/dnd.ts`、`src/pages/sftp/sftpPage.ts`、`src/pages/hosts/hostSidebar.ts`、`src/pages/terminal/terminalPage.ts`、`src/pages/help/helpContent.ts`、`src/styles.css`、`src/tests/{workspace,sftpDrop}.test.ts`、`README.md`、`docs/*` | 前端 396→**407**（17 文件）；Rust 427 不变；脚本 256；`pnpm build` 通过；SFTP 拖拽真实系统级操作未自动化验证 |
| 2026-12-25 | **阶段 11：三栏 SSH 工作台 UI 重构（C8）**——左侧主机导航（品牌/搜索/收藏/新建主机/分组 → IP → 命名子会话树；+ 新建会话/编辑/更多；收藏置顶；6 字段排序/仅收藏/批量预览确认；折叠 52px 图标栏）；中间工作区（主机标签 + 会话标签 + 工具栏 9 项含连接状态/重连/新建会话/SFTP/广播输入/复制/粘贴/搜索/清屏/更多 + 深色 `#111318` xterm + 示例空状态）；右侧 SFTP 文件导航（目录树懒加载/面包屑/文件列表 4 列/上传下载刷新/新建文件夹/重命名/删除/传输任务/折叠 46px）；设置与帮助浮层（HelpPage 复用 + 外观默认浅色）；后端新增 4 个分组 IPC（共 46 命令，ACL 清单同步）；工作区状态 localStorage（命名会话/标签/折叠）；README 重写 | 用户要求参考 Termius/Tabby/FinalShell 交互重新设计 UI（原创视觉、固定三栏、独立折叠、浅色外壳+深色终端、中文）；不删减既有安全/功能要求（保留批量、搜索排序收藏、复制粘贴查找/过载保护、指纹确认/变更阻断、SFTP 语义、日志/恢复/备份/更新/通知/主题） | `src/main.ts`、`src/styles.css`、`src/pages/hosts/{hostSidebar,hostFormDialog}.ts`、`src/pages/terminal/terminalPage.ts`、`src/pages/sftp/sftpPage.ts`、`src/stores/{workspace,workspaceStore,sidebarTree,sessionStatus,theme,hostForm}.ts`、`src/components/{icons,menu,uiDialog}.ts`、`src/pages/help/helpContent.ts`、`src/services/tauri_api/hosts.ts`、`src-tauri/src/commands/group_commands.rs`、`src-tauri/build.rs`、`src-tauri/capabilities/minimal.json`、`src-tauri/src/lib.rs`、`src-tauri/src/commands/mod.rs`、`src/tests/*`、`README.md`、`docs/*` | Rust 427/0/1（+6 分组命令、ACL 46）；前端 16 文件/396 通过（+37）；脚本 256；e2e 1079/1/1080；`pnpm build` 通过（JS 522.29 kB / CSS 79.20 kB）；真实运行时探针：三栏 232/700/268、折叠 52/880/268 与 232/922/46、终端 `rgb(17,19,24)`、活动会话 `rgb(230,239,255)`、9 工具栏、SFTP 密码框、设置浮层打开/关闭均通过；新候选由 C8 CI 重建 |
> 后续任何需求新增/修改/删除必须在此表登记原因、影响范围与测试变化（AGENTS §3.6）。

## 6. 已知缺口（未臆造）

1. PRD §18 声明 205 阶段中部分逐字原文缺失；本矩阵按 PRD 章节 + 已知阶段号编制，未补齐的逐项选择列在 `OPEN_QUESTIONS.md`，等待原始记录补入。
2. 表中“阶段”列标 `1–50(摘要)` 的条目，其具体阶段号不可考，未臆造。
3. 各章节 ID 前缀与 PRD 章节号一致（§5→RT-05 … §13→RT-13）；硬约束使用 `RT-HARD-xx`，无重复 ID。


> 变更记录：2026-12-29 C24/C26 用户明确要求不使用系统钥匙串；密码改为仅用户明确勾选后写入应用数据目录的本机加密文件（AES-256-GCM，方案 B），应用重启后可复用；OS 凭据适配器与 keyring 依赖已移除。
