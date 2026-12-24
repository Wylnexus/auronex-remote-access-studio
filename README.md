# Auronex Remote Access Studio

Auronex Remote Access Studio 是一款跨平台 SSH 桌面客户端（Rust + Tauri + 系统 WebView），提供主机管理、SSH 终端、终端查找、SFTP 文件传输、本地日志与备份恢复、手动更新检查等能力。所有主机配置、日志与备份都保存在本机；应用不包含遥测、不后台上传数据、不自动更新。

> **当前版本状态：0.1.0 候选（未签名、未公证、未人工批准；候选源码提交 `66b77d1`，CI run 51524101291）**
>
> - 当前 0.1.0 为**内部候选版本**，尚未在官方发布页发布，**不是稳定正式版**；正式发布被以下事项阻断：macOS 签名+公证与 Windows 签名（Q-16，未配置证书）、应用自身许可证（Q-18，仓库暂无根 `LICENSE`）、三平台安装包级验收与人工批准（Q-20）。
> - 候选包为 `unsigned-candidate`：`signed=false`、`notarized=false`、`publishReady=false`。macOS 首次打开需右键“打开”或在“系统设置 → 隐私与安全性”中放行；Windows 会提示“未知发布者”。**不要**将候选包当作正式稳定版分发。
> - 候选构建/哈希/验收记录见 [docs/RELEASE_CANDIDATE_0.1.0.md](docs/RELEASE_CANDIDATE_0.1.0.md)；发布清单见 [docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md)。
> - 个人开发者如何完成 Q-18 许可证与 Q-16 签名/公证：见 [docs/SOLO_DEVELOPER_GUIDE.md](docs/SOLO_DEVELOPER_GUIDE.md)。
> - **维护者决定（2026-12-24）**：项目暂时保持**内部未签名候选**状态——不申请签名/公证、不进行正式发布、不对外分发；Q-16/Q-18/Q-20/Q-05/Q-07/Q-15 维持待确认。需要转为正式发布时，按 [SOLO_DEVELOPER_GUIDE.md](docs/SOLO_DEVELOPER_GUIDE.md) 与 [RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md) 恢复流程。
> - **2026-12-24 修复记录**：最初候选（C4，`66b77d1`）存在 Tauri v2 ACL 未授权缺陷（只放行 `app_version`），真实应用启动时全部 IPC 被拒、显示“核心启动失败”，已作废；C7 已修复（补齐全部 42 个命令的 `allow-*` 与 `core:event:default`，并由 Rust/前端测试锁定），修复后候选包需重新下载/使用（见 [docs/RELEASE_CANDIDATE_0.1.0.md](docs/RELEASE_CANDIDATE_0.1.0.md) 与 [docs/BUILD_BASELINE.md](docs/BUILD_BASELINE.md) §11）。

---

## 目录

- [功能概览](#功能概览)
- [系统要求](#系统要求)
- [获取与安装](#获取与安装)
- [快速上手](#快速上手)
- [主机管理](#主机管理)
- [连接与终端](#连接与终端)
- [SFTP 文件传输](#sftp-文件传输)
- [快捷键](#快捷键)
- [帮助、更新检查与关于](#帮助更新检查与关于)
- [备份、恢复与数据清理](#备份恢复与数据清理)
- [数据位置与隐私](#数据位置与隐私)
- [常见问题与故障排除](#常见问题与故障排除)
- [从源码运行与构建](#从源码运行与构建)
- [当前限制与已知缺口](#当前限制与已知缺口)
- [许可证与第三方通知](#许可证与第三方通知)
- [文档索引](#文档索引)

---

## 功能概览

- **主机管理**：新建/编辑/复制/删除主机，搜索（名称、地址、用户名、标签、端口）、按 6 个字段排序、收藏、批量操作（先预览影响再确认）、乐观并发冲突提示。
- **SSH 连接与认证**：支持密码、私钥文件（可选解锁口令）、SSH Agent、交互式/MFA；首次连接确认主机指纹，指纹变更时阻断连接，绝不自动信任新指纹。
- **终端**：多标签、xterm.js 渲染、自适应尺寸、输出过载保护（节流/丢弃并提示，连接保持）、复制/粘贴安全确认、每个标签独立的查找栏（`⌘F` / `Ctrl+F`）。
- **SFTP**：浏览/进入目录、显示隐藏文件、创建/重命名/删除、上传/下载与任务队列（并发上限 4）、进度与取消、失败/中断/未知结果不冒充成功、不覆盖已存在目标。
- **日志与恢复**：本地日志按大小/保留策略轮转与脱敏；数据库无法打开时进入恢复模式，可只读检查完整性、从本地备份恢复（恢复前保留 pre-restore 副本）、重试打开，不自动重建/覆盖数据库。
- **备份与数据管理**：创建/刷新本地备份、从备份恢复、按确认短语删除本地数据（二次确认）。
- **更新检查**：仅手动点击时访问官方发布源（GitHub Releases），只读检查、不自动下载/安装/回滚/重试；可打开官方发布页。
- **帮助与关于**：离线帮助（主机指纹、SFTP 冲突、复制粘贴、查找、恢复、更新、卸载、主题、外部链接）、快捷键列表、数据与卸载说明、第三方组件许可证与版权通知全文、运行环境与日志入口。
- **平台适配**：启动时做平台预检（系统版本、WebView、数据目录/权限），不支持的平台显示原因并阻止核心连接功能；不自动安装运行时、不自动提权。

## 系统要求

首发目标平台与架构（PRD §3.1）：

| 平台 | 架构 | 正式包 | 当前状态 |
| --- | --- | --- | --- |
| macOS | ARM64（Apple Silicon）、x86_64（Intel） | DMG | 候选已构建；仅 aarch64 DMG 做过挂载/启动/正常退出冒烟 |
| Windows | x86_64 | MSI | 候选已构建；未做安装/启动验收 |
| Linux | x86_64 | DEB、RPM | 候选已构建；未做安装/启动验收 |

最低系统版本为**候选值**（Q-01 待确认，见 [docs/SUPPORTED_PLATFORMS.md](docs/SUPPORTED_PLATFORMS.md)），应用启动时会按此预检并在不满足时给出原因：

- macOS：**12.0+**（候选；仅支持仍在接收 Apple 安全更新的版本）
- Windows：**10 build 17763 / 1809+**（候选；需系统 WebView2）
- Linux Debian/Ubuntu：**Debian 11+ / Ubuntu 22.04+**（候选；需 WebKitGTK）
- Linux RHEL/Fedora：**RHEL 9+ / Fedora 38+**（候选；需 WebKitGTK）

其他架构/发行版未验证、不作支持承诺。系统 WebView 缺失或不兼容时应用会说明原因，不自动安装运行时。

## 获取与安装

### 当前候选（0.1.0）的获取方式

0.1.0 **尚未在 GitHub Releases 发布**。当前只有两种获取途径：

1. **CI 候选产物**：在仓库 GitHub Actions 的候选构建 run 中下载 artifact `release-candidate-0.1.0`（zip 内含 5 个安装包 + SBOM + 许可证审计 + 第三方通知 + 测试报告 + 发布说明 + `release-metadata.json` + `SHA256SUMS`）。需要 GitHub 登录；artifact 有保留期限。
2. **从源码构建**：见 [从源码运行与构建](#从源码运行与构建)。

> 候选包 SHA-256 记录在 [docs/RELEASE_CANDIDATE_0.1.0.md](docs/RELEASE_CANDIDATE_0.1.0.md) 与候选包内 `SHA256SUMS`；下载后请先核对哈希。当前候选对应 commit `66b77d1`、[CI run 51524101291](https://github.com/Wylnexus/auronex-remote-access-studio/actions/runs/51524101291)（attempt 1）；更早的 C1 候选（commit `642eac2`、run 51488136584，不含主机新增/编辑 UI）已被取代。后续纯文档提交会重新生成同源候选；正式发布前会从最终签名提交重建并重新记录。

### 校验下载文件

```bash
# macOS / Linux
shasum -a 256 "Auronex Remote Access Studio_0.1.0_aarch64.dmg"
sha256sum "Auronex Remote Access Studio_0.1.0_amd64.deb"

# Windows PowerShell
Get-FileHash ".\\Auronex Remote Access Studio_0.1.0_x64_en-US.msi" -Algorithm SHA256
```

哈希应与候选包内 `SHA256SUMS` 及 `release-metadata.json` 一致，否则不要安装。

### macOS（DMG）

1. 打开 DMG，将 **Auronex Remote Access Studio.app** 拖入“应用程序”（Applications）。
2. **候选未签名/未公证**：首次打开若被 Gatekeeper 拦截，请在“应用程序”中**右键 → 打开**，或到“系统设置 → 隐私与安全性”点击“仍要打开”；不要绕过公司/学校的安全策略。
3. 启动后先看环境预检；若提示系统版本/WebView/数据目录问题，按提示处理后重试。
4. 卸载：退出应用，将 `.app` 从“应用程序”移到废纸篓；如需同时清除数据，见 [数据位置与隐私](#数据位置与隐私) 与 [备份、恢复与数据清理](#备份恢复与数据清理)。

### Windows（MSI）

1. 双击 `Auronex Remote Access Studio_0.1.0_x64_en-US.msi` 安装（需要 x64 Windows 10 1809+ 与 WebView2；Windows 11 自带 WebView2）。
2. **候选未签名**：SmartScreen 可能提示“Windows 已保护你的电脑/未知发布者”，仅在核对 SHA-256 后选择“更多信息 → 仍要运行”。正式版将使用代码签名证书。
3. 卸载：设置 → 应用 → 已安装的应用 → Auronex Remote Access Studio → 卸载。数据默认保留在 `%APPDATA%\studio.auronex.remote-access`，需要时手动删除。

### Linux（DEB / RPM）

```bash
# Debian / Ubuntu（DEB）
sudo apt install "./Auronex Remote Access Studio_0.1.0_amd64.deb"
# 或：sudo dpkg -i "./Auronex Remote Access Studio_0.1.0_amd64.deb" && sudo apt -f install

# RHEL / Fedora（RPM）
sudo dnf install "./Auronex Remote Access Studio-0.1.0-1.x86_64.rpm"
# 或：sudo rpm -Uvh "./Auronex Remote Access Studio-0.1.0-1.x86_64.rpm"
```

Linux 需系统提供 WebKitGTK 与图形会话（Wayland/X11）。卸载用包管理器（`sudo apt remove` / `sudo dnf remove` 或 `sudo rpm -e`）；用户数据在 `~/.local/share/studio.auronex.remote-access`（见下）。

## 快速上手

1. **启动应用**：首次启动会检查运行环境与数据目录，初始化本地数据库（`auronex.sqlite`）。若数据库无法打开，会进入恢复面板而不是清空数据。
2. **新建主机**：在“主机”页点击 **+ 新建主机**，填写名称、地址（主机名或 IP）、端口（默认 22）、用户名，可选标签（如 `prod, web`）与收藏，点击“创建”。
3. **连接**：在主机行点击“连接”，选择认证方式并填写凭据；首次连接会展示主机 SHA-256 指纹，核对后点击“信任并连接”。
4. **使用终端**：连接成功后进入终端；可开多个标签，按 `⌘F` / `Ctrl+F` 查找，按需使用复制/粘贴规则。
5. **SFTP**：回到主机列表（或从终端返回主机列表），在主机行点击“SFTP”，按提示输入主机密码后进入文件管理。
6. **帮助**：顶部“帮助与关于”页提供离线帮助、快捷键、数据/卸载说明、更新检查与第三方通知。

> 主机密码、私钥口令等只在连接对话框内存中使用，不写入日志、`localStorage` 或数据库；应用也不保存“记住密码”。

## 主机管理

### 新建与编辑

- **+ 新建主机**：打开新建表单。字段：
  - **名称**：必填，≤255 字符（显示名，可重复）。
  - **地址（主机名或 IP）**：必填，≤255 字符；支持域名/IPv4/IPv6 文本。
  - **端口**：必填，1–65535 的整数，默认 22。
  - **用户名**：必填，≤255 字符。
  - **标签（可选，逗号分隔）**：中英文逗号均可，自动去空白、去重；用于搜索；总存储长度 ≤4096 字节。
  - **收藏该主机**：勾选后可在列表按“仅收藏”筛选。
- **编辑**：点击行内“编辑”修改上述字段（ID 保持不变）；保存时若该主机已被其他操作修改，会提示**并发冲突**并刷新列表，不会静默覆盖——请重新打开编辑后再保存。
- **复制**：点击“复制”，输入新名称（默认“原名 副本”）；新主机使用新 ID，**不继承凭据引用与连接历史**，仅复制非敏感配置。
- **删除**：点击行内“删除”并确认；或勾选多台后使用“删除所选”（先显示对象与影响，二次确认）。删除只移除本地配置，不会删除远端文件；已建立的会话不会自动重连。

### 搜索、排序、筛选与批量

- **搜索**：工具栏输入关键词，按名称、地址、用户名、标签、端口做不区分大小写的子串匹配。
- **排序**：可按名称/地址/端口/用户名/最近连接/收藏排序，点击“降序”切换升降序（稳定排序）。
- **仅收藏**：勾选后只显示收藏主机。
- **选择与批量**：勾选行或“选择当前页全部”；批量操作只作用于**显式勾选**的主机，不会因为搜索/筛选而扩大范围。选择栏提供“预览批量操作”（显示对象与影响）与“删除所选”（需二次确认）。批量操作中若某台主机版本已变化，整批中止并提示，不会部分静默覆盖。
- **最近连接**：连接成功后会更新“最近连接”时间；未连接过显示“—”。

> **当前缺口**：主机分组（groups）与连接配置 profile 的界面尚未接线；SSH config 导入/导出、测试连接按钮也尚未接线（后端已具备部分能力）。见 [当前限制与已知缺口](#当前限制与已知缺口)。

## 连接与终端

### 认证方式

点击“连接”后在对话框选择：

| 方式 | 需要填写 | 说明 |
| --- | --- | --- |
| 密码 | 密码 | 仅在本次连接内存中使用，不保存、不写日志 |
| 私钥文件 | 私钥路径、解锁口令（可选） | 路径为本机文件路径；应用只保存/使用路径，不读取私钥内容写入数据库或日志 |
| SSH Agent | 无 | 使用本机 SSH Agent（macOS/Linux 的 `SSH_AUTH_SOCK`；Windows 的 Pageant）中已加载的密钥 |
| 交互式 / MFA | 按服务器提示回答 | 服务器发送的交互式提示（如验证码）逐条回答 |

- 认证失败/连接失败会在对话框或状态区显示原因，并提供“查看本地错误日志”入口；错误信息不回显密码或私钥。
- 重试次数与超时受后端限制；连接失败不会自动重试或循环重连。

### 主机指纹确认

- **首次连接**：无法自动验证主机身份时，应用展示服务器 SHA-256 指纹，请通过可信渠道核对后点击“信任并连接”；取消则不保存、不连接。
- **指纹变更**：已信任的主机若指纹发生变化，连接会被**阻断**并提示；应用不会自动替换为新指纹。若确认是服务器重装/轮换，请按提示显式处理；未确认前不要继续输入凭据。

### 终端操作

- 每个主机可打开多个终端标签；终端区域自适应窗口大小；连接中/断开/失败状态在标签与状态栏显示。
- **输出过载**：输出过快时应用节流或丢弃待显示块并提示，连接保持；不会让界面卡死。
- **复制**：`⌘C` / `Ctrl+C`——有选中文本时复制所选（不做额外 trim/合并，大选择先确认）；**没有选中文本时**不复制全屏，而是向终端发送中断 `^C`。
- **粘贴**：`⌘V` / `Ctrl+V`——读取剪贴板文本；多行或超长文本会先显示行数/字符数并请求确认；不自动清空/覆盖剪贴板。
- **粘贴确认**：多行/超长粘贴在确认前不会写入远程会话；取消则丢弃本次粘贴。
- **关闭标签**：点击标签上的 `×`（无键盘快捷键）；连接中的标签会先确认；关闭最后一个标签后回到主机列表，应用不退出。
- **断线/失败**：显示原因与退出状态；不会自动重连。可返回主机列表重新连接。
- 终端输入、显示优先于后台任务；会话/查找状态按标签隔离。

## SFTP 文件传输

在主机列表点击某台主机的“SFTP”，按提示输入**主机密码**（当前候选 SFTP 仅支持密码认证；取消/留空则不进入）后打开文件管理页。

- **浏览**：显示当前路径；支持“刷新”“↑ 上级”“进入”目录、显示隐藏文件；目录过期（stale）时禁止写操作，请先刷新。
- **目录/文件操作**：
  - **+ 目录**：在当前目录创建单级目录。
  - **改名**：对选中项输入新名称。
  - **删除**：删除文件/空目录前确认；不可撤销；删除非空目录会被拒绝（请先清空）。
- **上传**：点击“↑ 上传”，依次输入**本地文件路径**与**远端文件名**（默认取本地文件名，留在当前目录）。
- **下载**：点击“↓ 下载”，输入**远端文件名**（当前目录）与**本地保存路径**（默认 `/tmp/<文件名>`）。
  > 当前候选未接入系统文件选择器，上传/下载通过输入路径的提示框完成；请填写本机可访问的绝对路径。
- **传输任务**：任务列表显示类型、远端路径、状态、已传输/总量与“取消”；队列并发上限 4；可取消排队中/进行中任务（取消后结果不标记为完成）。
- **不覆盖已有目标**：上传时若远端目标文件已存在，会拒绝并提示目标冲突/已变化（不覆盖）；请改名或先删除远端文件后重试。下载先写本地临时文件（`.auronex-part`），校验通过后再落盘；失败/中断不会把临时文件冒充完整文件。
- **失败/中断/未知**：传输失败、被中断、结果未知（如连接中断）会如实显示相应状态；**不会自动重试或自动续传**。
- **传输中目标变化**：若目标在传输过程中被其他程序修改或目录状态过期，应用会中止并标记冲突，避免旧内容覆盖新内容；请刷新目录、核对目标后重新发起。

## 快捷键

| 按键 | 作用域 | 说明 |
| --- | --- | --- |
| `⌘F` / `Ctrl+F` | 终端 | 打开/聚焦当前标签的查找栏（每个标签独立，不阻塞终端输入与输出） |
| `Enter` | 查找栏 | 跳到下一个匹配；到末尾后环绕 |
| `Shift+Enter` | 查找栏 | 跳到上一个匹配；到开头后环绕 |
| `Escape` | 查找栏 | 关闭查找栏并清除高亮（保留查询文本与区分大小写选项） |
| `⌘C` / `Ctrl+C` | 终端 | 有选中文本：复制选择；无选择：发送 `^C` 中断；大选择先确认 |
| `⌘V` / `Ctrl+V` | 终端 | 粘贴；多行/超长先确认；不自动清空剪贴板 |
| 点击标签 `×` | 终端标签 | 关闭标签（无键盘快捷键）；连接中先确认 |

> 快捷键按平台显示（macOS 用 `⌘`，Windows/Linux 用 `Ctrl`）。查找栏的具体按钮与匹配计数见终端页与帮助页。

## 帮助、更新检查与关于

顶部“帮助与关于”页包含：

- **离线帮助**：主机指纹、SFTP 覆盖/目标变化/中断、终端复制粘贴、查找、服务器恢复、更新检查、主题、外部链接、卸载与数据清理等主题。
- **快捷键**：上表内容的应用内版本。
- **检查更新**（手动）：点击“检查更新”才访问官方发布源（当前候选配置为 GitHub Releases 仓库 `Wylnexus/auronex-remote-access-studio`，Q-06 候选）；只读查询、展示是否有更新/版本/发布说明入口；**不自动下载、不自动安装、不自动回滚、不自动重试**；失败会显示原因且不影响其他功能。只允许打开官方发布页/发布包下载地址，不打开任意 URL。
  > 当前 0.1.0 候选尚未在 Releases 发布正式版本；真实网络/TLS/200/404 场景尚未人工验证。
- **数据与卸载**：创建备份、刷新备份列表、从备份恢复；按确认短语（输入“删除本地数据”）删除本地数据并二次确认；显示数据目录位置与卸载说明。
- **关于**：应用名、版本、许可证（当前 Q-18 待确认）、官方仓库/发布页链接、运行环境/平台兼容性、日志入口，以及 **“查看第三方通知”**（展示应用内嵌的 `THIRD-PARTY-NOTICES.md` 全文：组件索引、许可证与版权文本、文本缺口、复核项）。
- 错误状态下的“查看本地错误日志”入口会打开本地日志视图（脱敏后的最近日志）；正常状态不显示该入口。

## 备份、恢复与数据清理

### 备份与恢复

- **创建备份**：在“帮助与关于 → 数据与卸载”点击“创建备份”；备份保存在数据目录的 `backups/` 子目录，独立于主数据库。
- **从备份恢复**：在备份列表选择目标备份，点击“从备份恢复”，按提示确认。恢复前会保留恢复前的数据库副本（pre-restore）；数据库可用且完整时以事务恢复，失败自动回滚，不会替换文件。
- **数据库损坏/无法打开**：应用进入恢复面板并保留原数据库文件，不自动重建或覆盖；可：
  - **只读检查完整性**：不修改文件，展示检查结果；
  - **从本地备份恢复**：按提示选择备份文件；
  - **重试打开**；
  - 恢复模式下主机列表与连接/SFTP 等写操作被禁用，直到数据库恢复可用。
- **删除本地数据**：在帮助页输入确认短语后启用删除按钮；删除前二次确认；会删除本地数据库/日志/备份等数据，**不可撤销**；如需保留请先创建备份并复制到其他位置。

### 日志

- 日志位于数据目录 `logs/auronex.log`（权限 0600），按大小/保留策略轮转；内容经过白名单/脱敏，不记录密码、私钥内容、passphrase、认证材料、终端输出/查询内容或完整文件内容。
- 连接/认证/输入/复制等错误状态提供“查看本地错误日志”入口；日志默认只保存在本机，不后台上传。

## 数据位置与隐私

| 平台 | 数据目录（Tauri app data） |
| --- | --- |
| macOS | `~/Library/Application Support/studio.auronex.remote-access/` |
| Windows | `%APPDATA%\studio.auronex.remote-access\` |
| Linux | `~/.local/share/studio.auronex.remote-access/`（或 `$XDG_DATA_HOME/studio.auronex.remote-access/`） |

目录内主要文件：`auronex.sqlite`（主机配置、分组、连接配置、备份记录等）、`logs/auronex.log`、`backups/`、`runtime.marker`（运行中标记，用于异常退出恢复；正常退出会清除）。

- **不保存密码/私钥**：密码、私钥口令只在连接对话框内存中使用；应用不把认证秘密写入数据库、日志或 `localStorage`。私钥仅以路径引用方式使用。
- **OS 凭据库**：后端提供系统凭据存储适配能力，但当前连接对话框不提供“记住密码/保存到钥匙串”的勾选；实际以界面为准（不要把密码写进主机名称/标签/备注）。
- **无遥测/无自动联网**：除你主动点击“检查更新”或“打开外部链接”外，应用不发起后台网络请求；不上传主机、凭据、日志或终端内容。
- **剪贴板**：只在粘贴时读取；不后台读取、不清空/覆盖系统剪贴板。
- **外部链接**：仅允许打开官方发布页/发布包下载地址与帮助页列出的仓库/许可链接，打开前校验 URL。

## 常见问题与故障排除

| 现象 | 可能原因与处理 |
| --- | --- |
| 启动后被“环境不支持/平台预检”阻断 | 系统版本低于候选最低要求、架构不支持、WebView 缺失/不可用、数据目录不可写。按页面给出的原因处理；应用不会自动安装运行时或提权。 |
| 连接失败 / 认证失败 | 核对地址、端口、用户名与认证方式；密码/口令大小写与键盘布局；私钥路径是否为本机可读文件、口令是否正确；SSH Agent 是否已加载对应密钥；服务器是否允许该认证方式；查看“查看本地错误日志”中的脱敏原因。 |
| 首次连接要求确认指纹 | 正常安全流程：通过服务器控制台/管理员提供的可信渠道核对 SHA-256 指纹后再“信任并连接”。 |
| 指纹变更被阻断 | 服务器重装/密钥轮换/中间人攻击均可能导致；**不要**在未确认的情况下继续输入凭据。确认是合法变更后，再按界面显式处理（当前版本不自动替换指纹）。 |
| 连接中/终端卡住或输出过多 | 应用会对过快输出做节流/丢弃并提示，连接保持；可等待输出减少或重新连接。终端输入/显示优先于后台查找任务。 |
| 应注意的复制/粘贴行为 | 无选中文本时 `⌘C`/`Ctrl+C` 会向远端发送 `^C`（中断），不会复制全屏；粘贴多行/超长文本会先确认。 |
| SFTP 无法上传/提示目标冲突 | 上传不覆盖已存在的远端文件；请改名或先删除远端目标再上传。目录过期（stale）时先点“刷新”。“Task”失败/中断/未知不会自动重试或续传。 |
| SFTP 上传/下载要输入本地路径 | 当前候选未接系统文件选择器；请填本机绝对路径，并确认应用进程有读写权限。 |
| SFTP 连接提示密码 | 当前 SFTP 仅支持主机密码认证；取消/留空不会进入。密码不保存。 |
| 数据库无法打开/启动进入恢复面板 | 原数据库会保留、不会自动重建。可先“只读检查完整性”，或“从备份恢复”（恢复前自动保留 pre-restore 副本）、或“重试打开”。恢复模式下连接/SFTP 等写操作不可用。 |
| 应用异常退出后再次启动提示恢复 | 若检测到上次运行未正常退出，会走恢复/提示流程；检查数据库完整性并从备份恢复（如需要）。正常退出会清除 `runtime.marker`。 |
| 检查更新失败 | 仅在手动点击时联网；失败可能因无网络、GitHub 限流、证书/DNS、发布源暂无发布等。失败不影响其他功能，不会自动重试；可稍后再点或直接在浏览器打开官方发布页。注意当前 0.1.0 尚无正式 Release。 |
| macOS 提示“无法验证开发者/已损坏” | 候选未签名/未公证：核对 SHA-256 后右键“打开”/系统设置放行；正式版将签名+公证。若下载损坏请重新下载并核对哈希。 |
| Windows SmartScreen 提示未知发布者 | 候选未签名：核对 SHA-256 后“更多信息 → 仍要运行”；正式版将签名。 |
| 界面样式/主题异常 | 在顶部主题选择切换“跟随系统/浅色/深色”；Linux 需系统 WebKitGTK 正常。 |
| 日志在哪里 | “帮助与关于”页提供本地日志入口；文件位于数据目录 `logs/auronex.log`（macOS/Linux/Windows 路径见上）。 |
| 想彻底卸载并清除数据 | 先退出应用；卸载程序；如不再需要数据，备份后删除数据目录（见 [数据位置与隐私](#数据位置与隐私)）。 |

## 从源码运行与构建

前置工具（与 CI 基线一致）：Rust **1.100.1**、Node **24.22.3**、pnpm **11.28.5**、Python 3（仅发布脚本/测试用；`--refresh` 另需 PyYAML）；系统 WebView 与 Tauri 构建依赖（macOS Xcode CLT；Linux `libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf`；Windows MSVC + WebView2）。

```bash
# 安装前端依赖
pnpm install --frozen-lockfile

# 开发模式运行桌面应用（需要 Tauri CLI，已随 devDependencies 安装）
pnpm tauri dev

# 仅前端构建/预览
pnpm build
pnpm preview

# 测试
cargo test --locked --manifest-path src-tauri/Cargo.toml     # Rust 单测
pnpm test                                                    # 前端单测（Vitest）
python3 -m unittest discover -s scripts/tests                # 发布脚本单测

# 格式/静态检查
cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --all-targets --locked --manifest-path src-tauri/Cargo.toml -- -D warnings

# 发布脚本离线校验
python3 scripts/generate_sbom.py --check
python3 scripts/check_licenses.py
python3 scripts/generate_notices.py --check

# 构建安装包（未签名；产物在 src-tauri/target/<target>/release/bundle/）
pnpm tauri build --target aarch64-apple-darwin     # macOS ARM64
pnpm tauri build --target x86_64-apple-darwin      # macOS Intel
pnpm tauri build                                   # 当前平台默认 target（Windows MSI / Linux DEB+RPM）
```

- 详细构建/测试/发布记录见 [docs/BUILD_BASELINE.md](docs/BUILD_BASELINE.md)、[docs/RELEASE.md](docs/RELEASE.md)、[docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md)。
- 发布脚本与 CI 说明：`scripts/generate_sbom.py`（SBOM/审计；`--refresh` 维护者联网刷新缓存，需 PyYAML；离线/CI 只用标准库）、`scripts/check_licenses.py`、`scripts/generate_notices.py`、`scripts/generate_release_metadata.py`、`scripts/verify_release.py`、`scripts/run_test_report.py`。
- 依赖/工具链/发布流程变更请同步更新 `docs/DEPENDENCY_REVIEW.md`、`docs/OPEN_QUESTIONS.md`、`docs/REQUIREMENTS_TRACEABILITY.md` 与相关 ADR。

## 当前限制与已知缺口

候选 0.1.0 已可用，但**不是完整最终产品**；以下限制/缺口如实列出（不把未验证项说成已通过）：

**功能/界面缺口**
- 主机**分组**（groups）与连接配置 profile 的界面尚未接线；SSH config 导入/导出、连接“测试”按钮尚未接线（后端已有部分领域实现）。
- 主机详情不展示实时连接状态；标签/收藏/搜索/排序/最近连接已实现。
- SFTP 仅支持**密码**认证；上传/下载通过输入本地路径完成（未接系统文件选择器）；不自动续传/重试；不覆盖已有目标。
- 更新检查尚未接入真实已发布版本；官方渠道/发布源为 Q-06/Q-20 候选；真实 GitHub API/TLS/限流环境未人工验证。
- 应用内第三方通知与“查看本地错误日志”等入口已实现，但真实 GUI 点击、屏幕阅读器/缩放/高对比度人工验收未做。
- 系统凭据库适配器后端已实现，但连接对话框未提供“保存密码到钥匙串”入口（密码不持久化）。

**发布/验收缺口（阻断正式发布）**
- **未签名/未公证**：Q-16 证书未配置；候选 `unsigned-candidate`、`publishReady=false`；macOS 签名+公证与 Windows MSI 签名均未执行；当前 `verify_release.py` 严格模式仅为字段/一致性门禁，不执行真实签名验证（ADR-010）。
- **应用自身许可证未确认**：Q-18，仓库无根 `LICENSE`；关于页/通知显示“待确认”。
- **安装包级验收未完成**：仅 macOS aarch64 DMG 做过挂载/启动/正常退出冒烟；macOS x64、Windows MSI、Linux DEB/RPM 的安装/启动/核心回归/卸载未执行；三平台真实屏幕阅读器人工验收未执行。
- **55 项复核许可**的消费侧选择/法律确认（Q-05）、SBOM 格式/归档确认（Q-15）、包体单位确认（Q-07）、审批人/渠道/回退策略（Q-20）均待确认。
- 第三方许可文本缺口 69 个（Rust 42 + npm 27，均为上游发布包未附 LICENSE 文件），已如实列在通知与审计中；若需要全文，需从上游源码仓库核对补充。
- 逐字节可复现构建未验证；CI 的 macOS ARM64 托管 runner 偶发排队超时（需重跑）。
- 上一稳定版/回退说明、正式发布页归档与长期保留策略属阶段 11。

**已实现但未跨平台实测**
- 单元测试/前端测试/脚本测试已在 Linux CI 与 macOS 本机通过；Windows/Linux 运行期行为（WebView2/WebKitGTK、平台预检、SFTP/终端、恢复路径、DPI/字体/CJK/快捷键）未做完整人工验收。
- Stage 9 遗留：恢复/备份/日志/帮助/主题已实现；部分 UI 自动化（DOM 级）未覆盖，见 `docs/REQUIREMENTS_TRACEABILITY.md` 与 `docs/BUILD_BASELINE.md`。

## 许可证与第三方通知

- **应用自身许可证：待确认（Q-18）**。仓库当前没有根 `LICENSE`，本 README/关于页/第三方通知均如实标注；在确认前不对外宣称具体许可条款。个人开发者如何选择与完成：见 [docs/SOLO_DEVELOPER_GUIDE.md](docs/SOLO_DEVELOPER_GUIDE.md) §1。
- **第三方组件**：应用内“帮助与关于 → 关于 → 查看第三方通知”可阅读全文（与仓库根 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) 同源，编译期嵌入）；随安装包/候选包提供 `THIRD-PARTY-NOTICES.md`。
- **审计摘要**：Rust 外部依赖 536 个 + npm 101 个（runtime 3 / build 98）共 637 个组件；`allowed 582 / review 55 / blocked 0 / unknown 0`；唯一许可/版权文本 320 份，覆盖 568/637（89.2%），缺口 69 个均如实列清单。详见 [docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md)、[release/0.1.0/sbom.cdx.json](release/0.1.0/sbom.cdx.json)、[release/0.1.0/license-audit.json](release/0.1.0/license-audit.json) 与 [docs/ADR/ADR-009-sbom-license-policy.md](docs/ADR/ADR-009-sbom-license-policy.md)。
- 55 项复核项（MPL-2.0、≥3 OR 分支、WITH LLVM-exception、aws-lc AND、r-efi 可选 LGPL 等）不阻断当前政策，但需 Q-05 消费侧确认；不要删除/弱化复核项或编造缺失文本。
- 正式发布前需完成 Q-05/Q-18/Q-15/Q-16/Q-20 与人工验收，详见 [docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md)。

## 文档索引

**使用与发布**
- 候选发布记录：[docs/RELEASE_CANDIDATE_0.1.0.md](docs/RELEASE_CANDIDATE_0.1.0.md)
- 发布要求/清单/说明：[docs/RELEASE.md](docs/RELEASE.md)、[docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md)、[docs/RELEASE_NOTES_0.1.0.md](docs/RELEASE_NOTES_0.1.0.md)
- 个人开发者 Q-18/Q-16 操作指南：[docs/SOLO_DEVELOPER_GUIDE.md](docs/SOLO_DEVELOPER_GUIDE.md)
- 签名托管 ADR：[docs/ADR/ADR-010-signing-custody.md](docs/ADR/ADR-010-signing-custody.md)；SBOM/许可证 ADR：[docs/ADR/ADR-009-sbom-license-policy.md](docs/ADR/ADR-009-sbom-license-policy.md)
- 许可证审计：[docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md)、[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)
- 支持平台：[docs/SUPPORTED_PLATFORMS.md](docs/SUPPORTED_PLATFORMS.md)

**产品与工程**
- 产品需求：[docs/PRD.md](docs/PRD.md)
- 架构与目录：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)、[docs/PROJECT_STRUCTURE.md](docs/PROJECT_STRUCTURE.md)
- 安全：[docs/SECURITY.md](docs/SECURITY.md)
- 测试计划与基线：[docs/TEST_PLAN.md](docs/TEST_PLAN.md)、[docs/BUILD_BASELINE.md](docs/BUILD_BASELINE.md)
- 路线图：[docs/ROADMAP.md](docs/ROADMAP.md)
- 待确认事项：[docs/OPEN_QUESTIONS.md](docs/OPEN_QUESTIONS.md)
- 需求追溯：[docs/REQUIREMENTS_TRACEABILITY.md](docs/REQUIREMENTS_TRACEABILITY.md)
- 依赖评审：[docs/DEPENDENCY_REVIEW.md](docs/DEPENDENCY_REVIEW.md)
- ADR 索引：[docs/ADR/README.md](docs/ADR/README.md)
- 协作与规则：[AGENTS.md](AGENTS.md)、[docs/AI_AGENT_RULES.md](docs/AI_AGENT_RULES.md)

---

**安全提示**：不要把密码、私钥、passphrase、访问令牌写进主机名称/标签/日志或提交到仓库；发现安全问题请通过仓库 Issue/私下渠道联系维护者，不要在公开 Issue 中粘贴凭据或完整日志。
