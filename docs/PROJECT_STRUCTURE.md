# 工程目录结构与模块接口规范

-   版本：1.0
-   依据：PRD.md、ARCHITECTURE.md
-   技术约束：Rust + Tauri，使用系统 WebView；macOS、Windows、Linux
-   状态：工程实施基线，具体依赖版本须经许可证、维护状态、平台支持与包体评估后固定

## 1. 目标

统一仓库结构、模块边界、接口风格、错误处理和测试位置，避免 UI
直接访问系统能力、业务模块相互绕过或安全规则分散实现。

## 2. 推荐仓库结构

``` text
ssh-desktop-client/
├── README.md
├── LICENSE
├── THIRD-PARTY-NOTICES.md
├── Cargo.toml
├── Cargo.lock
├── package.json
├── <frontend-lockfile>
├── src/
│   ├── app/
│   ├── pages/
│   │   ├── hosts/
│   │   ├── terminal/
│   │   ├── sftp/
│   │   ├── tasks/
│   │   ├── settings/
│   │   └── about/
│   ├── components/
│   ├── stores/
│   ├── services/tauri_api/
│   ├── accessibility/
│   ├── styles/
│   └── tests/
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── capabilities/
│   ├── permissions/
│   ├── icons/
│   ├── resources/
│   └── src/
│       ├── main.rs
│       ├── lib.rs
│       ├── app/
│       ├── commands/
│       ├── domain/
│       ├── services/
│       ├── adapters/
│       ├── storage/
│       ├── security/
│       ├── telemetry/
│       └── tests/
├── migrations/
├── docs/
│   ├── PRD.md
│   ├── ARCHITECTURE.md
│   ├── PROJECT_STRUCTURE.md
│   ├── TEST_PLAN.md
│   ├── RELEASE.md
│   ├── ROADMAP.md
│   ├── AI_AGENT_RULES.md
│   ├── SECURITY.md
│   └── ADR/
├── scripts/
│   ├── check-package-size.*
│   ├── verify-artifacts.*
│   └── generate-release-metadata.*
└── .github/ or equivalent CI configuration
```

`<frontend-lockfile>`
应由最终选择的前端包管理器决定。仓库中只能保留实际采用的锁文件，不得使用占位文件进行构建。

## 3. Rust 模块职责

  -----------------------------------------------------------------------------------------------------------------------
  模块                            职责                                           禁止事项
  ------------------------------- ---------------------------------------------- ----------------------------------------
  `commands/`                     Tauri 命令入口、参数校验、权限检查、调用服务   不承载长时间业务流程，不直接拼接 shell
                                                                                 命令

  `domain/`                       领域类型、状态机、值对象和业务规则             不依赖 UI 或具体系统 API

  `services/`                     编排主机、连接、终端、查找、SFTP、更新等业务   不绕过安全层和存储事务

  `adapters/ssh/`                 SSH 连接、认证、主机密钥和连接生命周期适配     不自动降级算法、不自动重连

  `adapters/sftp/`                SFTP 协议操作适配                              不以 shell fallback 替代不支持的 SFTP
                                                                                 操作

  `adapters/terminal_emulator/`   PTY、终端协议和模拟器集成                      不允许远端输出任意调用系统能力

  `storage/`                      SQLite repository、事务、迁移和版本检查        不将秘密写入普通配置或日志

  `security/`                     输入校验、脱敏、URL                            不允许业务模块自行实现不一致的脱敏逻辑
                                  策略、主机密钥和秘密生命周期                   

  `telemetry/`                    本地日志、异常退出标记                         不上传遥测，不记录终端输出或查询内容
  -----------------------------------------------------------------------------------------------------------------------

> 实现说明（C24/C26）：`adapters/credential_store/` 已移除；保存密码由外壳 `src-tauri/src/app/credentials.rs` 以应用自管理的本机加密文件（AES-256-GCM）实现。实际核心代码位于 `src-tauri/auronex-core` workspace 成员。

## 4. 前端模块职责

-   `pages/`：页面组合和页面级状态。
-   `components/`：可复用 UI，不直接执行网络、数据库或凭据操作。
-   `stores/`：仅维护前端展示状态；后端是连接、任务和持久化状态的权威来源。
-   `services/tauri_api/`：集中封装 IPC 调用和类型化响应。
-   `accessibility/`：可访问名称、状态播报和焦点辅助逻辑。
-   `tests/`：组件交互、键盘焦点、查找栏和无障碍测试。

## 5. 接口约定

### 5.1 命令输入与返回

-   所有输入必须进行类型、长度、范围和枚举校验。
-   返回结构应区分业务结果与传输层/系统错误。
-   不向前端返回密码、私钥、passphrase、token 或其他秘密值。
-   所有 session/task/host ID 都要由后端检查其存在性和归属关系。
-   长任务通过任务 ID 和状态事件返回进度，不能占用单次命令直到任务结束。
-   对 unknown 结果必须明确返回 unknown，不得映射为 success。

建议统一结果概念：

``` rust
enum OperationOutcome<T> {
    Success(T),
    Failed(SafeError),
    Unknown(SafeError),
}
```

该代码为示意类型；实现时应考虑序列化、错误类别和 Rust 版本兼容性。

### 5.2 错误类别

建议至少定义： - `Validation` - `PermissionDenied` - `Unsupported` -
`AuthenticationFailed` - `HostKeyChanged` - `ConnectionLost` -
`Timeout` - `Conflict` - `InsufficientSpace` - `IntegrityMismatch` -
`IntegrityUnavailable` - `IntegrityCheckFailed` - `Cancelled` -
`Interrupted` - `UnknownOutcome` - `StorageFailure` -
`InternalSafeError`

错误中不得包含未经脱敏的秘密或完整敏感上下文。UI
可以显示操作类型、必要目标路径和简短原因；日志遵循更严格的字段白名单。

## 6. 状态机要求

### 6.1 查找任务

``` text
Idle -> Running -> Completed
             ├-> Cancelled
             ├-> Failed
             └-> Incomplete
```

每次查询更新递增 generation。只有与当前 generation
匹配的任务可更新结果。取消或过期任务不得提交高亮、计数或滚动请求。

### 6.2 SFTP 任务

至少区分
`queued`、`running`、`completed`、`failed`、`cancelled`、`interrupted`、`unknown`
和
`integrity_failed`。状态转换由后端集中管理，前端不得自行把排队/未知状态改成完成。

## 7. 数据库接口原则

-   Repository 只提供明确的领域操作，不暴露任意 SQL 执行接口给 UI。
-   关键变更使用事务，提交成功后才返回已保存。
-   并发修改通过版本号或等价机制检测冲突。
-   迁移按版本顺序执行，失败时保留原数据并阻止不安全写入。
-   备份/导出排除凭据和秘密材料。

## 8. 测试位置和命名

-   Rust 单元测试与对应模块相邻或放在 `tests/`。
-   跨模块集成测试放在 `src-tauri/tests/`。
-   前端组件测试放在对应组件目录或 `src/tests/`。
-   跨平台验收脚本放在 `scripts/` 与 CI 配置中。
-   测试名称应说明行为和预期，例如
    `stale_search_result_cannot_replace_latest_query`。

## 9. 架构变更

影响安全边界、数据库格式、会话生命周期、包体、协议库或发布流程的变更，必须新增
ADR，记录背景、备选方案、决定、影响和迁移办法。

## 10. 阶段 9 模块落点（实现记录）

``` text
src-tauri/src/
├── app/runtime.rs                 运行期路径（数据/DB/日志/备份/marker/SFTP journal）、
│                                  非阻塞 LocalLog、启动恢复报告、DB 可用性标记
├── telemetry/
│   ├── exit_marker.rs             正常/异常退出 marker（原子写、正常退出清除）
│   ├── log_store.rs               本地日志轮转/7 天保留/总量上限/低磁盘清理/有界队列
│   └── startup.rs                 AbnormalExitInfo / UnfinishedTransfer / StartupReport
├── storage/recovery.rs            数据库只读检查、备份列表/创建/恢复（正常与恢复模式）、
│                                  删除本地数据、原文件保留（pre-restore 副本）
├── adapters/sftp/inflight.rs      未完成 SFTP 传输 journal（异常退出恢复用）
├── platform/
│   ├── preflight.rs               OS/架构/数据目录权限/WebView 候选预检（ADR-006）
│   └── browser.rs                 系统浏览器打开（macOS open / Windows rundll32 / Linux xdg-open）
├── security/url_policy.rs         外部链接官方白名单（ADR-008）
└── commands/app_commands.rs       12 个阶段 9 命令：app_info/startup_status/inspect_logs/
                                   clear_logs/recovery_inspect_db/recovery_retry/backup_*/
                                   data_retention_preview/delete_local_data/open_external_url
src/
├── services/updateCheck.ts        手动检查更新（系统 WebView fetch + 严格响应校验，ADR-008）
├── stores/theme.ts                主题偏好（跟随系统/浅/深，持久化）
├── stores/clipboardPolicy.ts      复制策略（仅选中、原样保留空白、大选择确认）
├── pages/help/                    离线帮助/快捷键/关于/更新/数据与卸载、外部链接确认
└── pages/recovery/                异常退出与数据库恢复面板、错误日志查看器
```

职责边界：`platform/` 不承载业务规则；`url_policy` 只做 URL 白名单；恢复/备份/删除的
文件操作全部在 `storage/recovery.rs`，命令层只校验参数并编排；日志写入只经
`AppRuntime::record`/`LocalLog`，调用方不等待且不记录路径/秘密。
