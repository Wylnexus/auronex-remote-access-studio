# SSH 桌面客户端技术架构设计

-   文档版本：1.0
-   对应需求：SSH 桌面客户端 PRD 1.0
-   技术基线：Rust + Tauri + 系统 WebView
-   平台：macOS、Windows、Linux
-   设计原则：安全边界清晰、会话隔离、资源有界、故障不扩散、构建可追溯
-   说明：本文是基于已确认产品需求提出的工程设计建议。依赖库的最终选型与版本应在实施前核验兼容性、维护状态、许可证及包体影响。

## 1. 架构目标

1.  将 UI、业务逻辑、网络会话、持久化和操作系统集成分层。
2.  终端交互优先，查找和 SFTP 任务不得长时间阻塞 UI 或 SSH 数据接收。
3.  每个终端/SFTP session 具有独立状态和生命周期。
4.  不让不可信远端输出获得任意系统命令、文件或剪贴板权限。
5.  以实际发布包为对象执行测试、签名、哈希和大小检查。
6.  控制依赖和运行时，满足四种安装包各自不超过 50 MB 的硬门槛。

## 2. 系统上下文

``` mermaid
flowchart TB
    User[用户]
    UI[前端 UI / 系统 WebView]
    Tauri[Tauri IPC 命令白名单]
    App[Rust 应用服务层]
    Host[主机与连接配置]
    SSH[SSH 会话管理]
    Terminal[终端 PTY 与模拟器适配]
    Find[终端查找引擎]
    SFTP[SFTP 服务与任务调度]
    Store[SQLite 数据层]
    Cred[OS 安全凭据存储]
    OS[操作系统 API]
    RemoteSSH[远端 SSH/SFTP 服务]
    Release[CI/CD 与发布门禁]

    User --> UI
    UI <--> Tauri
    Tauri <--> App
    App --> Host
    App --> SSH
    SSH --> Terminal
    Terminal --> Find
    SSH --> SFTP
    App <--> Store
    App <--> Cred
    App --> OS
    SSH <--> RemoteSSH
    SFTP <--> RemoteSSH
    Release -.验证构建产物.-> App
```

## 3. 技术栈建议

  ----------------------------------------------------------------------------------------------------------------------
  层                      选型方向                              约束
  ----------------------- ------------------------------------- --------------------------------------------------------
  桌面容器                Tauri                                 生产环境关闭开发调试能力，限制命令权限

  后端                    Rust                                  核心状态、连接、存储、校验和调度在后端管理

  UI                      Web 技术 + 系统 WebView               不捆绑独立浏览器运行时；控制前端依赖体积

  终端显示                终端模拟器组件 + Rust PTY/SSH 后端    需要验证 Unicode、ANSI、鼠标、回流和安全控制序列行为

  SSH/SFTP                经审查的 Rust SSH/SFTP 库             核验协议能力、主机密钥验证、算法支持、许可证和维护状态

  本地数据                SQLite                                事务、迁移、忙等待上限、冲突检测

  凭据                    应用数据目录内的本机加密文件（AES-256-GCM，不使用 OS 钥匙串）   不可用时不降级明文保存

  测试                    Rust 单元/集成测试、前端测试、跨平台  三平台实际执行
                          UI 测试、人工无障碍验收               

  发布                    三平台                                测试产物必须与发布产物一致
                          CI、签名/公证、SBOM、哈希和包体检查   
  ----------------------------------------------------------------------------------------------------------------------

库名和版本不在未核验前写死；正式选型必须完成许可证、维护状态、漏洞情况、目标平台兼容性和体积评估。

## 4. 模块划分

``` text
src-tauri/
  src/
    main.rs
    app/
      lifecycle.rs
      error.rs
      permissions.rs
    commands/
      host_commands.rs
      connection_commands.rs
      terminal_commands.rs
      search_commands.rs
      sftp_commands.rs
      task_commands.rs
      settings_commands.rs
      update_commands.rs
    domain/
      host.rs
      connection_profile.rs
      session.rs
      terminal.rs
      search.rs
      sftp.rs
      task.rs
      release.rs
    services/
      host_service.rs
      connection_service.rs
      fingerprint_service.rs
      terminal_service.rs
      search_service.rs
      sftp_service.rs
      transfer_scheduler.rs
      backup_service.rs
      migration_service.rs
      update_service.rs
      license_service.rs
    adapters/
      ssh/
      sftp/
      terminal_emulator/
      filesystem/
      platform/
      clock/
    storage/
      database.rs
      migrations/
      repositories/
      transaction.rs
    security/
      redaction.rs
      validation.rs
      url_policy.rs
      host_key.rs
      secret_lifetime.rs
    telemetry/
      local_log.rs
      crash_marker.rs
    tests/
      fixtures/
      integration/
      cross_platform/

frontend/
  src/
    app/
    pages/
      hosts/
      terminal/
      sftp/
      tasks/
      settings/
      about/
    components/
    stores/
    services/
      tauri_api/
    accessibility/
    styles/
    tests/

docs/
  PRD.md
  ARCHITECTURE.md
  TEST_PLAN.md
  RELEASE.md
  SECURITY.md
  ADR/
```

目录只是建议；最终命名可以调整，但模块职责与依赖方向应保持。

实现说明（C24/C26）：实际核心代码位于 `src-tauri/auronex-core` workspace 成员；操作系统凭据库适配器已移除，保存密码由外壳 `app/credentials.rs` 以应用自管理的本机加密文件（AES-256-GCM，不使用 OS 钥匙串）实现。

## 5. 分层和依赖方向

-   **UI
    层**：展示状态、采集用户操作、管理焦点与无障碍；不直接访问网络、文件系统或系统凭据。
-   **Tauri
    命令层**：定义可调用命令、校验输入、检查调用权限、调用服务层；不承载长时间业务逻辑。
-   **应用服务层**：编排连接、主机管理、传输、查找、备份和更新流程。
-   **领域层**：定义
    Host、ConnectionProfile、Session、SearchTask、TransferTask
    等状态和规则。
-   **适配器层**：对接
    SSH/SFTP、PTY、终端模拟器、操作系统安全存储和文件系统。
-   **存储层**：统一 SQLite 事务、迁移和 repository 访问。
-   **安全层**：输入校验、主机密钥验证、日志脱敏、URL
    策略和敏感数据生命周期。
-   **发布层**：独立于运行时，负责依赖审核、SBOM、构建、签名、测试、哈希和包体门禁。

不允许 UI 绕过服务层直接调用系统命令；不允许业务层通过拼接 shell
命令实现 SFTP 文件操作。

## 6. 核心状态模型

### 6.1 主机和连接

``` rust
struct Host {
    id: HostId,
    name: String,
    group_id: Option<GroupId>,
    address: HostAddress,
    tags: Vec<String>,
    connection_profile_id: ProfileId,
}

struct ConnectionProfile {
    id: ProfileId,
    port: u16,
    username: String,
    auth_method: AuthMethod,
    timeout: Duration,
    // 仅存安全存储引用，不存秘密本身
    credential_ref: Option<CredentialRef>,
}
```

示例仅用于说明概念，实际字段必须经 schema
设计和输入校验确定。连接建立时创建不可变配置快照，后续配置编辑不改变活动连接。

### 6.2 会话隔离

``` text
TerminalSession
  ├── session_id
  ├── host_id / connection_snapshot
  ├── SSH connection handle
  ├── PTY state
  ├── bounded scrollback buffer
  ├── terminal render state
  └── SearchState
       ├── query / case option
       ├── task generation
       ├── current match / total
       └── bounded result state

SftpSession
  ├── sftp_session_id
  ├── independent SSH/SFTP connection
  ├── current remote path
  ├── directory listing + stale flag
  ├── selection
  └── session-scoped cache
```

每个 session 独立维护连接、路径、列表、选择和查找状态。不同 session
不共享可变查询结果或目录选择。

## 7. Tauri IPC 设计

### 7.1 原则

-   命令按业务域分组，采用 allowlist。
-   每个命令严格校验参数长度、类型、枚举和值域。
-   连接 ID、session ID 和任务 ID 由后端验证所有权，不能仅信任前端传入的
    ID。
-   通过事件或订阅发送进度和状态，避免长时间阻塞单次 IPC 调用。
-   不向前端暴露秘密值；凭据写入由专用命令执行且返回非敏感状态。
-   不提供任意命令执行、任意路径访问或任意 URL 打开命令。
-   对外部 URL 先校验目标并要求用户确认，再交给系统浏览器。

### 7.2 命令类别示例

  类别       示例命令职责
  ---------- --------------------------------------------------
  主机管理   列表、创建、编辑、复制、分组、导入、导出
  连接       建立连接、断开、读取状态、验证指纹
  终端       创建会话、发送输入、调整 PTY 尺寸、清屏
  查找       设置查询、导航匹配、关闭查找、读取状态
  SFTP       列目录、刷新、上传、下载、重命名、创建目录、删除
  任务       读取任务、取消任务、清理已完成任务
  数据       备份、恢复、检查、迁移状态
  更新       用户触发检查、展示结果、打开已确认的官方发布页

这些是接口职责示例，不是最终固定 API 名称。

## 8. SSH 连接和主机密钥

1.  解析并校验连接配置。
2.  获取或建立独立 SSH 连接。
3.  在认证前验证服务器主机密钥。
4.  首次连接展示 SHA-256 指纹和算法，用户确认后保存信任记录。
5.  已信任指纹变化时中止连接，展示旧值和新值，等待用户完成外部验证后明确更新。
6.  认证凭据只在需要时从本机加密文件或本次运行内存读取；运行期间尽量缩短秘密生命周期。
7.  网络断开时更新会话状态，保留终端显示缓冲区，不自动重连或重放输入。
8.  每个终端会话有自己的连接句柄和错误状态，单会话失败不应破坏其他会话。

不得通过不安全算法自动降级；不允许将用户确认过的旧指纹自动替换为新指纹。

## 9. 终端数据通路和背压

``` mermaid
flowchart LR
    Remote[SSH 远端字节流] --> Rx[有界接收队列]
    Rx --> Parser[终端协议解析]
    Parser --> Buffer[有界 scrollback]
    Buffer --> Render[批量渲染调度]
    Render --> UI[终端 UI]
    Buffer --> Search[分批查找任务]
    Search --> Result[匹配结果状态]
    Result --> UI
```

-   网络接收、协议解析、缓冲区写入、渲染和查找不能全部放在同一长时间阻塞任务中。
-   所有队列和缓存都有明确上限；队列满时按既定策略背压、丢弃显示缓存或报告不完整状态，不静默丢弃用户输入。
-   渲染采用有界批次，终端输入和数据接收优先。
-   搜索使用会话内快照或有界缓冲区读取；对超预算工作分批执行并让出资源。
-   长行必须在资源边界内完整搜索；未处理完时显示"搜索中"或不完整状态，不报告无匹配。
-   搜索任务使用递增 generation/token 标记。查询变化后旧 token
    失效；旧任务即使晚完成，也不得提交结果。
-   取消应协作式、尽快生效；不可取消的底层操作不得阻塞
    UI，结果也必须丢弃。
-   搜索错误仅影响当前会话，并保留查询文本与终端内容。

## 10. SFTP 任务调度

### 10.1 调度

-   全局同时运行的 SFTP 任务最多 4 个。
-   以 FIFO 排队，并公平分配主机任务；终端交互优先。
-   每个任务拥有明确状态机，例如
    queued、running、completed、failed、cancelled、interrupted、unknown、integrity_failed。
-   状态转换由后端单一权威管理，前端仅呈现。
-   取消后停止后续写入，保留不完整文件并标记；清理需用户确认。
-   断连时不自动重试、重连或续传。
-   慢主机超时/故障不阻塞其他主机任务。

### 10.2 安全写入流程

1.  重新校验 session、目标路径和目标文件状态。
2.  校验本地路径合法性、目标文件类型和本地磁盘空间。
3.  对覆盖目标展示路径和信息，逐文件等待确认。
4.  尽可能写入同目录临时文件。
5.  比较预期大小；有可信校验和时执行校验。
6.  比较源文件状态前后是否变化（可行时）。
7.  校验通过后尝试安全 rename。
8.  rename 失败时保留临时文件并标记原因。
9.  若结果无法确定，标记 unknown，不自动重发。

远端目录列表一旦因断连变为
stale，禁止基于旧列表直接写入；必须重新连接并重新验证。

## 11. 数据存储与事务

### 11.1 存储边界

-   SQLite 数据库存储主机、分组、连接
    profile、用户设置、受控的任务记录、版本迁移信息及最小本地日志。
-   密码不写入数据库、日志或 localStorage；仅在用户明确勾选后写入应用数据目录的本机加密文件（不使用 OS 钥匙串）。
-   终端输出、命令文本、搜索查询和完整用户路径不写入常规日志。
-   终端缓冲区、搜索结果和 SFTP
    目录缓存只存在于运行内存，不在重启后恢复。

### 11.2 事务与并发

-   所有关键多字段更新使用事务。
-   只有 commit 成功后 UI 才显示"已保存"。
-   对并发编辑使用版本号或更新时间戳检测冲突，拒绝静默覆盖。
-   DB busy 使用有界等待；超时后报告失败。
-   写入结果不确定时标记 unknown，不自动重放操作。
-   备份、恢复和迁移前验证目标与来源；保留原始文件，成功验证后才切换。
-   启动不进行全库扫描；在备份、恢复和迁移时做完整性检查。

## 12. 日志、隐私和异常恢复

-   日志采用字段白名单与集中脱敏。
-   日志只记录必要时间、类别、结果和安全错误代码。
-   不记录密码、token、私钥、验证码、终端输出、命令、查询文本或完整路径。
-   不能安全脱敏的原始错误内容直接丢弃。
-   日志本地保存，默认最多 7 天，并实施总量限制和轮转。
-   日志失败不得影响连接、终端或 SFTP。
-   异常退出 marker
    在正常退出时清除；异常启动时提示用户查看本地安全错误信息。
-   异常退出后不恢复 SSH 会话；未完成任务标记中断/未知并保留不完整文件。
-   数据库疑似损坏时保留原数据，不自动覆盖或重建，提供用户触发的检查与恢复路径。

**阶段 9 实现落点**：异常退出 marker 与日志轮转/保留在 `telemetry/{exit_marker,log_store}.rs`；
启动恢复报告与运行期路径在 `app/runtime.rs` 与 `telemetry/startup.rs`；数据库只读检查、
备份/恢复（含恢复模式与原文件 pre-restore 保留）在 `storage/recovery.rs`；未完成 SFTP
传输 journal 在 `adapters/sftp/inflight.rs`；恢复/备份/数据/日志/外部链接命令在
`commands/app_commands.rs`；前端恢复面板与错误日志查看器在 `pages/recovery/`。数据库
不可用时 `AppState::require_db` 拒绝业务命令，占位内存库只服务恢复界面（RT-11-16）。

## 13. 更新和 URL 安全

-   更新检查仅由用户手动触发。
-   官方更新源 URL 固定并使用严格 HTTPS 验证。
-   解析响应前限制大小和超时；严格校验 schema、字段类型/长度、SemVer
    和必需字段。
-   重定向仅允许同官方 origin 的 HTTPS 地址。
-   不以旧缓存结果冒充最新检查结果。
-   不自动重试；失败只显示简短原因。
-   仅在用户确认后打开官方发布页；使用系统浏览器。
-   不自动下载、安装或回滚更新。
-   除用户触发的 SSH/SFTP 和手动更新检查外，不进行后台网络活动。

**阶段 9 实现落点（候选，ADR-008 / Q-06）**：更新检查在系统 WebView 中经系统网络栈
`fetch` 官方 Releases API；两处 CSP 的 `connect-src` 仅放行 `https://api.github.com`；
`redirect: "error"` 拒绝一切重定向、`cache: "no-store"`、8s 超时、256 KiB 流式上限；
schema/长度/SemVer/官方 URL 校验与失败原因映射在 `src/services/updateCheck.ts`；
外部链接白名单在 `security/url_policy.rs`，确认后经 `platform/browser.rs` 交给系统
浏览器（不经 shell、不使用内嵌浏览器）；不自动下载/安装/回滚。

## 14. 跨平台适配

建立独立的 platform adapter，封装： - 安全凭据存储。 -
系统浏览器打开链接。 - 应用数据目录和文件权限。 -
文件选择器和拖放权限。 - 系统 WebView 预检。 - 窗口状态和系统主题。 -
平台签名、公证和安装包生成流程。

不要在业务逻辑中散布大量平台条件判断。平台差异应通过适配器和平台测试覆盖。

## 15. 安全边界与威胁控制

  ----------------------------------------------------------------------------------------
  威胁                                控制
  ----------------------------------- ----------------------------------------------------
  主机中间人攻击                      首次指纹确认、已信任密钥变更阻断、SHA-256 展示

  凭据泄漏                            本机加密存储、秘密短生命周期、日志脱敏、导出排除凭据

  远端输出注入                        过滤危险控制序列、限制 OSC 行为、禁止任意命令执行

  恶意文件名/路径                     POSIX 路径规则、traversal 防护、OS
                                      文件名校验、操作前重验证

  Tauri IPC 滥用                      命令白名单、参数校验、session 所有权检查、CSP
                                      和最小权限

  更新源被劫持                        严格 TLS、固定官方 origin、严格 schema 与重定向校验

  数据库损坏                          事务、原数据保留、版本化迁移、用户控制恢复

  资源耗尽                            有界缓冲区、队列、并发数、查找预算和渲染批次

  发布供应链风险                      锁文件、许可证审核、SBOM、签名、哈希、测试产物追溯
  ----------------------------------------------------------------------------------------

## 16. CI/CD 与发布流水线

``` mermaid
flowchart TD
    Commit[源码提交] --> Static[格式、静态检查和单元测试]
    Static --> License[依赖许可证审核]
    License --> SBOM[生成 SBOM]
    SBOM --> Build[三平台隔离构建]
    Build --> Tests[平台测试与核心回归]
    Tests --> Package[生成正式安装包]
    Package --> Size[四种包分别检查 ≤ 50 MB]
    Size --> Sign[签名/公证或生成校验值]
    Sign --> Verify[对实际产物执行验收与哈希核验]
    Verify --> Report[归档报告和发布元数据]
    Report --> Human[人工核对并批准]
    Human --> Publish[发布官方稳定版]
```

### 16.1 关键规则

-   macOS、Windows、Linux 在隔离环境构建。
-   固定 Rust 工具链、Cargo.lock、前端锁文件及构建工具版本。
-   为每个平台、每种安装包生成独立构建编号和发布元数据。
-   记录版本、源码提交、平台、包类型、文件大小、SHA-256、签名状态、测试结果和
    SBOM 位置。
-   测试与发布必须使用相同产物；若因签名导致文件变化，签名后的最终产物必须重新计算哈希并验证，必要时执行安装包级冒烟测试。
-   任一包超过 50
    MB、签名失败、报告缺失、哈希不匹配、许可证审核未通过或关键测试失败，阻断该平台包发布。
-   人工批准前，展示验收清单和待发布文件的版本、大小、哈希与签名状态。
-   只发布稳定正式版；保留上一稳定版和校验值。

## 17. 依赖和安装包体积控制

-   在引入每个依赖前评估体积、平台支持、许可证、维护状态和漏洞记录。
-   避免不必要的运行时、字体、浏览器二进制和重复资源。
-   对前端依赖使用锁文件和生产构建裁剪。
-   不以关闭 TLS/主机密钥验证、减少安全检查或移除必需功能来缩小体积。
-   四种正式包各自独立测量；在 CI 中将 50 MB 作为硬失败条件。
-   体积超限时输出主要占用项和构建差异，供工程人员处理；不自动删减未经评审的功能。

## 18. 测试架构

### 18.1 层次

-   Rust 单元测试：域逻辑、状态机、路径校验、脱敏、查询匹配。
-   集成测试：SQLite 事务、迁移、连接状态、SFTP
    任务状态、取消和未知结果。
-   前端测试：焦点、快捷键、状态显示、查找栏交互和无障碍语义。
-   跨平台测试：macOS、Windows、Linux 对应
    WebView、快捷键、系统凭据、打包和安装。
-   压力测试：大缓冲区、长行、持续输出、快速查询变化、多会话并发、慢主机和资源上限。
-   安全测试：指纹变化、认证失败、恶意文件名、路径
    traversal、更新响应畸形、日志脱敏和 IPC 参数验证。
-   发布测试：安装包安装/启动、签名、哈希、包体大小、SBOM 和第三方声明。

### 18.2 终端查找专项

-   每次代码修改执行全部查找单元测试和三平台核心查找回归测试。
-   固定数据集、缓冲区规模、长行和持续输出场景，重复测量中位数及高分位耗时。
-   测试过期任务不能覆盖最新查询，任务取消不能阻塞终端。
-   测试一个 session 的异常不影响其他 session。
-   自动化无障碍检查与三平台屏幕阅读器人工验收均纳入发布门禁。

## 19. 关键架构决策（ADR）清单

正式编码前应为下列事项形成短小的架构决策记录： 1. SSH/SFTP
库及许可证、算法和平台支持评估。 2. 终端模拟器组件及其与 Rust PTY/SSH
数据通路的接口。 3. Tauri 主版本、前端 UI 技术和依赖体积预算。 4. SQLite
schema、迁移工具与数据库版本策略。 5. macOS/Windows/Linux
安全凭据存储具体实现。 6. 三平台最低支持 OS 与系统 WebView 版本。 7.
终端缓冲区、行长、查找工作预算、缓存和内存上限的具体数值。 8.
官方更新源域名、响应 schema 和发布元数据格式。 9. SBOM
格式、依赖许可证政策和归档位置。 10. 各平台签名、公证、证书保管与 CI
权限管理。

## 20. 建议实施顺序

1.  固定工具链、仓库结构、Tauri 安全配置、跨平台 CI 和包体基线。
2.  实现 SQLite、配置校验、备份和本机加密凭据存储。
3.  实现 SSH 连接、主机指纹验证、认证与会话生命周期。
4.  实现终端数据通路、PTY、缓冲区上限、渲染节流和基础无障碍。
5.  实现终端查找、会话隔离、取消、性能基准和三平台测试。
6.  实现 SFTP 独立 session、目录浏览、传输队列、完整性和异常处理。
7.  实现日志、异常恢复、升级迁移、手动更新和帮助页面。
8.  完成许可证审核、SBOM、签名、公证、包体检查、安装测试和人工发布批准。

每个阶段都必须先满足对应验收条件，再进入后续阶段；不得以开发进度为由跳过安全或发布门禁。
