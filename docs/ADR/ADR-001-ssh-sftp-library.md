# ADR-001：SSH/SFTP 库选型

- 状态：已批准（2026-12-22，项目负责人批准 russh 0.66.2 + russh-sftp 4.0.0 及 tokio 运行时）
- 日期：2026-12-17
- 关联需求：RT-06-01/02、RT-08（会话）、RT-10-01/16、RT-HARD-01

## 背景

需要经审查的 Rust SSH-2 与 SFTP 库，支持密码、私钥引用、SSH Agent、keyboard-interactive/MFA；必须允许实现首次主机指纹确认与变更阻断，且拒绝不安全算法自动降级；不使用 shell fallback。ARCHITECTURE §3 要求核验协议能力、主机密钥验证、算法支持、许可证与维护状态。

## 备选方案

1. **russh + russh-sftp**（候选）
   - 证据：russh 0.66.2，Apache-2.0，MSRV 1.89，crate 287 KB，活跃维护；russh-sftp 4.0.0，Apache-2.0，SFTP v3，crate 63 KB（见 DEPENDENCY_REVIEW §2/§3.1/§3.2）。
   - 优点：纯 Rust，许可证宽松，社区活跃，主机密钥回调可自定义，SFTP 与 SSH 数据流天然对接。
2. 其他 Rust SSH 库：需另行核验后再列入；当前无证据，不臆造。

## 决定（候选）

候选决定：采用 russh + russh-sftp，具体版本在阶段 1 生成 Cargo.lock 时固定，并以实际编译验证 API 兼容。

## 影响

- 需实现 `Handler` 回调完成首次指纹展示/确认、已信任密钥变更阻断（RT-06-05），禁止静默关闭校验。
- 需显式配置算法策略，拒绝过时/不安全算法（RT-06-01），不提供一键降级。
- russh 0.66 MSRV 1.89 与 edition 2024；工具链版本需在阶段 1 固定并写入 CI。
- 默认 feature 包含 aws-lc-rs；间接依赖许可证与体积须在阶段 1 审计，不得声称已通过。

## 迁移办法

若编译或许可证审计不通过，回退到备选库需重新评估并新增 ADR 修订本记录；不得为通过而关闭主机密钥校验。

## 待确认

- russh 0.66.2 与 russh-sftp 4.0.0 的实际 API 兼容性（待 cargo 编译验证）。
- 异步运行时（tokio 等）配套选型。
- MSRV 与 CI 工具链固定版本。
- 版本锁定（2026-12-22 更新）：russh 0.66.2 / russh-sftp 4.0.0 已引入并经项目负责人批准；rusqlite 0.44.0 / keyring 4.2.0 / serde / serde_json / sha2 / base64 / tokio 同批批准。
