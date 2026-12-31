# Auronex Core API v1（冻结草案）

> 状态：**v1 冻结草案**（阶段 12 / C12；核心源码私有，见 `LICENSE`；SDK 预留二进制 + 商用 EULA，见 `docs/SDK_EULA_DRAFT.md`）。当前开发检出中核心以 workspace 成员 `src-tauri/auronex-core` 存在；对外分发不包含核心源码（见 `docs/DISTRIBUTION.md`）。
> 版本策略：SemVer（1.0 起只增不改；0.1.x 为内部候选阶段）。核心 crate 名为 `auronex-core`（`auronex_core`），对外分发由私有仓 `Wylnexus/auronex-core` 发布预编译静态库（当前开发检出为本地 workspace 成员），**无 Tauri / WebView / UI 依赖，无全局变量/单例**；桌面外壳（公开仓）仅通过命令适配层调用核心。

## 1. 模块与稳定 API 面

| 模块 | 公开类型/函数 | 职责 |
| --- | --- | --- |
| `adapters::ssh` | `SshManager`、`ConnectAuth`、`SshEvent`、`SessionEventSink`、`SshError`、`TerminalCapabilities` | SSH 连接/认证、PTY、会话输入/尺寸/断开、主机指纹门禁、MFA 回调 |
| `adapters::sftp` | `SftpManager`、`SftpEntry`、`SftpError`、`inflight`、`transfer` | SFTP 浏览、传输队列、取消/清理/未完成记录 |
| `domain` | `Host`、`Group`、`ConnectionProfile`、`HostQuery`、`SortField`、`BatchAction`、`filter_hosts`、`preview_batch`、`copy_host`、`HostKeyFingerprint`、`AuthAttemptTracker`、`SftpTaskQueue`、`ConnectionSession` | 纯领域规则（无 I/O） |
| `security` | `HostKeyRepository`、`TrustDecision`、`validate_external_url`、`AlgorithmPolicy` | 主机密钥信任策略、URL 白名单、算法策略 |
| `storage` | `Database`、`HostRepository`、`StorageError`、`backup`、`recovery`、`migrations` | SQLite 存储、版本化迁移、备份/恢复与只读检查；只保存非秘密 `credential_ref` |
| `telemetry` | `LocalLog`、`LogPolicy`、`LogView`、`redact`、`StartupReport`、`exit_marker` | 本地脱敏日志、轮转、异常退出标记与启动恢复报告 |
| `runtime` | `RuntimePaths`、`AppRuntime` | 路径布局、数据库可用性状态与日志句柄（由外壳注入，核心不创建全局单例） |

> 变更记录（C24/C26）：操作系统凭据库适配器（Keychain / Credential Manager / Secret Service）已移除；已保存密码由外壳 `src-tauri/src/app/credentials.rs` 以应用自管理的本机加密文件（AES-256-GCM）实现，核心不持有秘密。详见 `docs/SECURITY.md` §3 与 `docs/ADR/ADR-004-credential-store.md`。

## 2. 回调与边界约定（外壳 → 核心注入）

1. **认证/凭据回调**：外壳从本机加密文件或本次运行内存缓存解析密码并通过 `ConnectAuth` 传入；核心不持有密码字符串，不返回密码 DTO，所有错误只含类别文案。
2. **主机指纹回调**：`SessionEventSink` 接收 `SshEvent`（含 `host_key_unknown`/`host_key_changed` 对应错误码与 `HostKeyDetails`）；取消/信任由外壳经 `SshManager::trust_host_key` / `forget_host_key` 显式驱动，绝不自动信任。
3. **MFA/交互式认证回调**：服务器交互式提示经 `SshEvent::AuthPrompt` 送到外壳，外壳通过 `SshManager::respond_auth_prompt` 回传答案。
4. **日志脱敏**：核心日志仅经 `AppRuntime::record(category, result, error_code)` 写固定白名单字段；禁止记录密码、私钥、令牌、终端输出或完整用户路径。
5. **无全局状态**：`SshManager`、`SftpManager`、`Database` 均以 `Arc` 由外壳 Composition Root 持有并注入；核心不读取环境变量或文件系统绝对路径（除显式注入的 `RuntimePaths`）。

## 3. 稳定接口预留（C ABI / UniFFI / napi-rs）

- v1 将先以 Rust crate 形态稳定公开类型与函数；C ABI 头文件骨架见 `docs/SDK_C_ABI.h`，语言绑定示例采用 **UniFFI**（理由：Rust 原生、生成 Swift/Kotlin/Python 绑定，支持 async trait 回调，适配 macOS/Windows/Linux 且无需 Node/npm 运行时；`napi-rs` 仅覆盖 Node 生态，不适合桌面原生 SDK）。
- 所有对外函数只接受/返回简单值或明确标注的 DTO；秘密通过不透明句柄传递（C ABI 中 `char*` 密码在调用后立即释放，不在核心缓存）。
- 0.1.x 候选阶段允许必要调整；**1.0 冻结后只增不改（SemVer）**。

## 4. 构建与分发边界

- 私有仓 `Wylnexus/auronex-core` 在 `core-v0.1.0` 发布预编译静态库（`libauronex_core.a` + `SHA256SUMS`），由外壳 CI 用只读细粒度 token（仅 Actions Secrets）拉取；公开仓不含核心源码。
- 本地开发阶段（公开仓 fork 者）：可构建外壳与前端 UI 骨架，但**完整应用需要核心授权/预编译库**（见 README）。
- 核心依赖红线：仅 MIT/Apache-2.0/BSD/ISC/Zlib/0BSD/Unlicense/CC0；MPL-2.0（cssparser、selectors、option-ext、dtoa-short、lightningcss 系列）不得进核心；55 个 review 项按消费侧选择（OR 选 MIT、不采用 r-efi 的 LGPL 分支、MPL 保留声明不改其文件）。
