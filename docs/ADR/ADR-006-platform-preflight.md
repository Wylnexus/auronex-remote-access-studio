# ADR-006：三平台最低支持 OS 与系统 WebView 预检

- 状态：**已定版（策略式，2026-12-25，Q-01）**；当前预检下限为候选值，正式分发前复核（见 OPEN_QUESTIONS Q-01）
- 日期：2026-12-23
- 关联：PRD §13、RT-13-01/02/05/06/07/08、TEST_PLAN §9、ROADMAP 阶段 9

## 背景（Context）

PRD §13 要求：
- 首次运行检查 OS 支持情况、系统 WebView、数据目录和基本权限；
- 系统 WebView 缺失或不兼容时说明原因，不自动安装运行时；
- 权限不足时说明原因，经 OS 设置或标准文件选择器授权，不自动提权；
- macOS 仅支持仍在接收 Apple 安全更新的系统版本；Windows 仅支持仍在接收 Microsoft 安全更新的桌面版本；
- Linux 首发测试 Debian/Ubuntu 与 RHEL/Fedora 系列；
- 未支持 OS/架构必须说明原因并阻止核心连接功能。

具体最低版本在阶段 0 列为 OPEN_QUESTIONS Q-01「待确认」。阶段 9 需要可运行的预检逻辑，因此先落**候选值**并在 UI/文档中明确"候选、待确认"，不得伪装成已确认承诺。

## 备选方案（Options）

1. **不做预检**：由安装包/构建失败自然暴露。缺点：无法给出原因说明，违反 PRD §13。
2. **只检查架构/OS 名称**：不检查版本与数据目录权限。缺点：旧系统上可能启动后静默异常，无法提示升级或授权。
3. **候选最低版本预检 + 数据目录写探针 + WebView 可用性检查（采用）**：纯解析函数 + 平台读取，失败时给出短原因并阻止核心连接；用户可"重试检查"（如完成系统授权后）。

## 决定（Decision）

采用方案 3。候选最低要求（**全部为候选值，待 Q-01 确认；确认后只需改常量与文档**）：

| 平台 | 候选最低版本 | 依据 |
| --- | --- | --- |
| macOS | 12.0（Monterey） | 仍接收 Apple 安全更新的较旧版本起点；WKWebView 随系统提供 |
| Windows | 10（build 17763 / 1809） | 仍接收 Microsoft 安全更新的起点；WebView2 需存在（缺失给出原因，不自动安装） |
| Linux | Debian ≥ 11、Ubuntu ≥ 22.04、RHEL ≥ 9、Fedora ≥ 38（按 `/etc/os-release` 的 `ID`/`VERSION_ID` 判定） | 首发测试系列；WebKitGTK 在 Linux 运行期标记为 `unknown`（应用能启动即说明 WebView 可加载） |

实现位置与行为：
- `src-tauri/src/platform/preflight.rs`：`current_report(data_dir)` 汇总 `os`、`os_version`、`arch`、`supported`、`reason_code`、`reason`、`data_dir_writable`、`webview`、`minimum_os`。
- 数据目录：`create_dir_all` + 写探针文件后删除；失败 → `data_dir_not_writable`，提示通过系统设置授权后重试，不自动提权。
- WebView：macOS 视作 `present`（WKWebView 随系统）；Windows 查询 WebView2 注册表项，缺失 → `webview_missing`；Linux 标记 `unknown`（不阻止启动；若 WebView 缺失应用无法显示界面，由安装包依赖说明覆盖）。
- 架构：`aarch64`/`x86_64` 支持；其他 → `unsupported_arch`。
- 前端 `main.ts` 在 `supported=false` 时展示环境阻断页（原因、当前环境、候选最低要求、重试检查、查看本地错误日志），不展示主机列表，不提供任何连接入口；帮助/关于仍可访问。
- 不自动安装 WebView/运行时，不自动提权。

## 影响（Consequences）

- 最低版本是候选值；若项目负责人确认不同版本，只需改 `preflight.rs` 常量、`SUPPORTED_PLATFORMS.md` 与本 ADR，并更新单测边界值。
- macOS 为本机唯一实际运行验证的预检分支；Windows/Linux 分支使用 `#[cfg]` 隔离并只通过纯解析单测验证，须在对应平台补做启动冒烟（阶段 10）。
- Linux 发行版判定对滚动发行版/衍生版可能给出 `unsupported_os`；错误信息会说明首发测试系列，用户可选择继续使用其他发行版的风险由发布说明披露（待确认是否放宽）。
- WebView 版本精确下限（如 WebView2 最低版本、WebKitGTK 最低版本）未在本阶段检查，列入 Q-01 待确认项。

## 迁移办法（Migration）

无数据迁移。旧版本升级后首次启动即执行预检；不修改用户数据。若环境不受支持，仅阻止核心连接功能，不删除/不迁移数据。
