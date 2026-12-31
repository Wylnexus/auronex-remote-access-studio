# ADR-004：三平台安全凭据存储实现

> **2026-12-29（C26）变更**：用户明确要求“不能保存系统密码/不要系统钥匙串”，并确认“方案 B”：密码仅在用户明确勾选后保存到应用自管理的本机加密文件（AES-256-GCM；密钥与密文位于应用数据目录，Unix 权限 0600），不使用 OS 安全存储；不可用/损坏时不回退明文。原 `keyring` 依赖与 `credential_store` 适配器已在 C24 删除，本 ADR 的 OS 安全存储决定不再适用于当前候选。详见 `docs/BUILD_BASELINE.md` §28。

- 状态：**已被 C24/C26 取代**（原决定：2026-12-22 批准 keyring 4.2.0；现方案：应用自管理本机加密文件 AES-256-GCM，不使用 OS 钥匙串；见上方变更说明与 SECURITY §3）
- 日期：2026-12-17
- 关联需求：RT-06-03/04、RT-11-02/03/04/12、SECURITY §3

## 背景

密码仅在用户明确选择后保存到 OS 安全凭据存储；私钥只用本地引用不导入内容；passphrase 仅运行期短暂保留；数据库只存引用不存秘密；OS 存储不可用/拒绝访问时不得回退明文；备份、导出、日志、崩溃报告不得含秘密。

## 备选方案

1. **keyring 4.2.0（候选）**
   - 证据：MIT OR Apache-2.0，MSRV 1.88，v1 feature 覆盖 macOS Keychain、Windows Credential Manager、Linux zbus Secret Service（见 DEPENDENCY_REVIEW §3.3）。
   - 优点：统一 API 覆盖三平台，许可证宽松，活跃维护。
2. 平台原生分别实现：控制力更高但代码量与平台测试成本显著增加。

## 决定（候选）

候选决定：采用 keyring 的 v1 feature 作为 OS 凭据适配器。适配器接口只暴露"保存/读取/删除引用"的非秘密返回状态；所有失败路径返回错误，**不允许任何明文回退**。

## 影响

- 数据库仅存 `CredentialRef`，不存秘密值（RT-11-03）。
- 写入/读取/删除失败必须向用户显示简短错误，不记录秘密，不自动重试。
- Linux 依赖 D-Bus/Secret Service；CI 与无桌面会话环境需用 mock 测试（集成测试层）。
- passphrase 生命周期由应用层最短持有并尽快清零引用，不写入 keyring 除非用户明确选择保存密码。

## 迁移办法

若 keyring 在某平台不可用，须新增 ADR 决定平台原生回退方案，且仍禁止明文回退；同步更新安全测试。

## 待确认

- 三平台凭据存储的最低系统版本与可用性（ADR-006）。
- Linux 无 Secret Service 环境的用户提示文案与行为（按需求：说明原因，不回退明文）。
- 版本锁定情况（2026-12-17）：keyring 4.2.0 已锁定于 Cargo.lock 并标注 pending approval（russh 候选未引入；rusqlite 0.44.0 同批引入）。适配器模块 `src-tauri/src/adapters/credential_store/` 已实现（Keychain/Mock，无明文回退），真实 Keychain 交互测试未跑。
