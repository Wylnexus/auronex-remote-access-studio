# ADR-008：官方更新源、响应校验与外部链接策略

- 状态：**已定版（2026-12-25，Q-06）**（GitHub Releases API；见 OPEN_QUESTIONS Q-06）
- 日期：2026-12-23
- 关联：PRD §12、SECURITY §7、RT-12-01~12、OPEN_QUESTIONS Q-06/Q-19、ROADMAP 阶段 9

## 背景（Context）

PRD §12 要求：
- 仅手动检查更新；只查询官方稳定版来源；
- 官方源严格 HTTPS 证书链、有效期、主机名验证；重定向只允许 HTTPS 且 origin 与官方一致；
- 严格校验响应 schema、必需字段、类型、长度及 SemVer；拒绝畸形、超大、不完整响应；
- 手动请求不用陈旧缓存冒充最新；限制响应大小和耗时；失败显示简短原因，不自动重试；
- 显示版本、平台兼容性和发布说明；用户确认后才打开官方发布页；不自动下载、安装或回滚；
- 除用户触发的 SSH/SFTP 和手动更新检查外不做后台网络活动；
- 外部链接先显示目标并确认，再由系统浏览器打开，不使用内嵌浏览器。

Q-06（官方更新源域名/发布站/证书部署）在阶段 0 待确认，且项目此前未批准任何 HTTP/TLS 客户端依赖。阶段 9 需要可运行的更新检查，因此先以**项目 GitHub 仓库**作为候选官方源，并在文档/UI 中标注待确认。

## 备选方案（Options）

1. **新增 Rust HTTP/TLS 依赖（如 reqwest + rustls）在 Rust 侧请求**：TLS 与重定向完全可控、可单测策略；但需新增并审批依赖（当前依赖集合已由负责人批准定稿，无 TLS 栈），包体与供应链审计需重做。
2. **在本机监听/代理/系统命令（curl 等）**：引入额外攻击面与跨平台差异，违反"不提供任意命令执行"边界。不采用。
3. **前端 WebView 通过系统网络栈 `fetch` 官方 Releases API（采用）**：无需新增依赖；TLS 证书链/有效期/主机名由系统 WebView 网络栈（OS 信任库）严格校验；CSP `connect-src` 只允许单一官方 API origin，使页面无法访问其他远端；响应 schema/长度/SemVer/平台兼容性在前端纯函数中严格校验并单测；重定向一律拒绝（`redirect: "error"`，比"仅同 origin"更严格）。
4. **暂不接网络，仅做校验脚手架**：无法满足"手动检查更新"的验收。不采用。

## 决定（Decision）

采用方案 3，并约定：

### 官方源（候选，Q-06）
- 官方仓库：`https://github.com/Wylnexus/auronex-remote-access-studio`
- 官方发布页：`https://github.com/Wylnexus/auronex-remote-access-studio/releases`
- 官方更新元数据：`https://api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest`
- CSP：`connect-src 'self' https://api.github.com`（`index.html` 与 `src-tauri/tauri.conf.json` 同步；其余远端来源一律不允许）。

### 请求约束（`src/services/updateCheck.ts`）
- 仅由用户点击"检查更新"触发；无定时器、无启动检查、无后台请求。
- `fetch(..., { method: "GET", redirect: "error", cache: "no-store", signal })`；任何重定向按 `redirect_rejected` 拒绝；不读取 HTTP 缓存。
- 超时 8s（候选，Q-19），用 `AbortController`；超时即中止并显示短原因。
- 响应流式读取，累计超过 256 KiB（候选，Q-19）立即取消并按 `response_too_large` 拒绝；非 JSON/不完整按 `invalid_json` 拒绝。
- 不自动重试；无 token/无凭据、无自定义请求头（仅 CORS 安全列表内的 `Accept`）；不发送本机信息。
- 失败映射为简短中文原因与稳定 `detailCode`，不影响应用其他功能。

### 响应校验（严格白名单）
- 必需/类型/长度：`tag_name`（1–64，稳定版 `v?X.Y.Z`，拒前导零/预发布/构建元数据）、`prerelease === false`、`draft === false`、`html_url` 必须精确等于 `https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/<tag_name>`、`name`/`body`/`published_at` 长度受限、`assets` 数组 ≤100 项且每项 `name` 1–200、`browser_download_url` 必须以官方 releases 下载前缀开头。
- 任一校验失败 → 整份响应拒绝，不展示半截数据。
- SemVer 仅接受稳定版 `MAJOR.MINOR.PATCH`；与当前版本比较：`>` 为可更新，`<=` 为已是最新（官方最新更旧时也按已是最新提示，不诱导降级）。
- 平台兼容性：按 `assets[].name` 的扩展名与架构 token 匹配当前 OS/架构（macOS `.dmg` aarch64/x64、Windows `.msi` x64、Linux `.deb`/`.rpm` x86_64）；不匹配时明确提示"当前平台暂无可用安装包"。**不自动下载**，资产 URL 仅用于校验与展示。
- 发布说明以纯文本插入（不解析 HTML），防远端内容注入。

### 打开外部链接
- `open_external_url` 命令只接受通过 `security::url_policy` 白名单的 https URL：官方仓库页、`/releases`、`/releases/tag/<合法 tag>`；其余（http、其他域、userinfo、端口、query/fragment、`..`、非 ASCII 等）一律拒绝。
- 前端先以模态展示完整目标 URL 并征求确认，确认后才调用命令；命令再次校验后由 `platform::browser` 以 `open`/`rundll32`/`xdg-open` 直接传参（不经 shell）交给系统浏览器；不使用内嵌浏览器。
- 不自动打开链接；不自动下载/安装/回滚更新。

## 影响（Consequences）

- **Q-06 仍为候选**：若确认自有域名/发布站，需要改 `updateCheck.ts` 的 API/页面常量、`security/url_policy.rs` 白名单、两处 CSP 与 `app_info` 的官方发布页，并更新本 ADR 与测试。改动集中、可回归。
- TLS 验证由系统 WebView/OS 信任库执行，本项目单测无法覆盖真实证书链（人工/平台测试项；未执行前不宣称已验证）。自签/错误证书由系统 WebView 拒绝；CSP 阻断向非官方域发送请求。
- 依赖 GitHub Releases API：未认证请求受 GitHub 速率限制（403/429 时显示"更新服务暂时不可用"）；仓库尚无稳定 Release 时返回 404，显示"官方尚未发布稳定版本"。发布流程须在 GitHub 发布稳定版并上传四种安装包，更新检查才能返回可更新结果。
- 不新增 Rust/npm 依赖；`LICENSE_AUDIT` 范围不变；CSP 增加一个远端 `connect-src` 来源，需在安全测试中固定断言。
- 若未来改为 Rust 侧请求、或需要下载校验与安装，须另立 ADR 并重新评估依赖/签名/回滚策略（PRD 当前明确不自动下载安装回滚）。

## 迁移办法（Migration）

无数据迁移。旧版本无此功能；升级后首次点击"检查更新"才发起请求。若 Q-06 变更，旧版本仍指向旧官方源，需随新版本发布；旧版本检查结果会因 404/校验失败显示短原因，不影响使用。
