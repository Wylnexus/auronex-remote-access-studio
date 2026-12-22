# 待确认技术参数与信息缺口（阶段 0）

- 版本：1.1
- 依据：PRD §19、ARCHITECTURE §19、RELEASE §4、TEST_PLAN §5.4
- 原则：以下参数**不得由实现者默默假设**；必须先提出候选并经确认/基准验证后固化（AGENTS §3.5、AI_AGENT_RULES §2.4）。

## 1. PRD §19 明确待定

| # | 参数 | 当前已知约束 | 状态 | 处理阶段 |
| --- | --- | --- | --- | --- |
| Q-01 | 最低支持 OS 版本 + 系统 WebView 版本 | macOS/Windows 仅支持仍收安全更新的版本（PRD §13）；Linux 测 Debian/Ubuntu 与 RHEL/Fedora | 待确认 | ADR-006 / 阶段 1、9 |
| Q-02 | 性能测试具体毫秒目标、内存预算、允许退化比例 | 查找需记录三平台中位数与高分位（PRD §8.3）；"具体响应目标需在实施阶段设定并经基准验证，不得臆造为已确认指标"（TEST_PLAN §5.4） | 待确认 | ADR-007 / 阶段 6 |
| Q-03 | 最终 UI 设计稿与精确尺寸 | 查找栏在终端右上、窄窗适配（PRD §8.2） | 待确认 | 阶段 6/9 UI 设计 |
| Q-04 | SQLite schema 字段与迁移版本 | 只存引用不存秘密；事务；版本化迁移（PRD §11） | 部分确认：候选 schema 与 busy_timeout=2000ms 已实现（storage 模块），具体值仍待确认 | ADR-005 / 阶段 2 |
| Q-05 | 依赖许可证批准清单与法律审查规则 | 未知/不兼容阻断发布（PRD §15） | 待确认 | 阶段 1/10，见 DEPENDENCY_REVIEW |
| Q-06 | 官方更新源 URL、发布站域名与证书部署 | 严格 HTTPS、同 origin 重定向（PRD §12） | 待确认 | ADR-008 / 阶段 9 |

## 2. 其他需确认参数

| # | 参数 | 候选/约束 | 状态 | 处理阶段 |
| --- | --- | --- | --- | --- |
| Q-07 | 50 MB 单位口径 | RELEASE §4：若按十进制 MB 则门槛 50,000,000 bytes；若按 MiB 须在规范中明确；首个正式版前固定，不能超限时临时更改 | 待确认（建议默认十进制 MB，须确认） | ADR-011 / 阶段 1 之前 |
| Q-08 | 前端 UI 技术（React vs 原生 TS）与构建工具 | Tauri 2 方向确定；前端框架待定（ADR-003） | 待确认 | 阶段 1 |
| Q-09 | Rust 工具链版本、目标 triple、CI 构建矩阵 | 本机已装 cargo/rustc 1.100.1；russh 0.66.2 需 MSRV 1.89（实测本机 1.100.1 编译通过） | 大部分确认：本机实测 1.100.1，CI 已固定 `dtolnay/rust-toolchain@1.100.1`（2026-12-21）；目标 triple 矩阵已定（aarch64/x86_64-darwin、x86_64-windows-msvc、x86_64-linux-gnu）；剩余：正式版前复核 CI 稳定性后是否锁死 | 阶段 1 |
| Q-10 | 终端缓冲区/行长/查找工作预算/缓存/内存上限数值 | 默认 scrollback 10,000 行已确认（PRD §7.3）；其余数值待定。**代码内已落候选值**：会话输入队列容量 1024 条（`domain::session::CANDIDATE_INPUT_QUEUE_CAPACITY`，PRD §7 仅要求有界） | 待确认（输入队列容量候选已实现并被测试引用；确认后改常量） | ADR-007 / 阶段 5、6 |
| Q-11 | 连接超时默认值与 keepalive 间隔 | PRD §6：有合理默认值且可配置 / 固定合理间隔，无具体数值。**代码内已落候选值**：连接超时默认 30s（范围 1–300s，用户可配置，`domain::host_config`）；keepalive 固定 30s 间隔、连续 3 次未应答判定断线（`domain::keepalive`，`CANDIDATE_KEEPALIVE_INTERVAL_SECS` / `CANDIDATE_KEEPALIVE_MAX_MISSED`） | 待确认（候选值已实现并被测试引用；确认后改常量一行） | 阶段 4 |
| Q-12 | 认证尝试次数上限与等待时间 | PRD §6：有上限，无具体数值。**代码内已落候选值**：每会话最多 5 次失败尝试，退避 1s 起按 2 的幂增长、封顶 30s，预算耗尽须开新会话（`domain::auth_policy`，`CANDIDATE_MAX_AUTH_ATTEMPTS` / `CANDIDATE_AUTH_BASE_DELAY_MS` / `CANDIDATE_AUTH_MAX_DELAY_MS`）。**注意**：默认 5 次上限下实际等待为 1s/2s/4s/8s（最大 8s）；30s 为公式上限，仅当策略允许 ≥6 次时生效） | 待确认（候选值已实现并被测试引用；确认后改常量一行） | 阶段 4 |
| Q-13 | 日志总量上限与单文件大小（默认 7 天已确认） | PRD §11：限制总量与单文件轮转，无具体数值 | 待确认 | 阶段 2/9 |
| Q-14 | 高风险命令分类的具体规则 | PRD §7.2：删除/提权/系统/磁盘/网络；不依赖简单字符串匹配 | 待确认（需设计解析策略） | 阶段 5 |
| Q-15 | SBOM 格式、许可证政策、归档位置 | PRD §15：正式版本生成并归档 | 待确认 | ADR-009 / 阶段 10 |
| Q-16 | 签名/公证证书保管与 CI 权限 | PRD §13、RELEASE §5：凭据不得入库 | 待确认 | ADR-010 / 阶段 10 |
| Q-17 | 205 阶段中缺失的逐字原始确认记录 | PRD §18：当前记录只有摘要，部分中间阶段逐项选择缺失 | 待用户提供原始记录 | 追溯补录（不改变当前基线） |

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
