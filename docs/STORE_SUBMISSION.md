# Microsoft Store 提交材料（零费用个人开发者路线）

> 账号动作需维护者本人完成；本文件提供可复制的描述、截图清单与隐私政策链接，不含账号/验证码/凭据。

## 1. 基本信息

- 应用名称：Auronex Remote Access Studio
- 发布者：Wylnexus（个人开发者注册，免费）
- 版本：0.1.0（内部候选；**Store 提交前须完成 Q-20 分平台人工验收并把候选标记改为正式发布**）
- 分类： Productivity / Developer Tools
- 包格式：**MSIX**（Store 提供签名；MSI 进 Store 仍需自有付费证书，故不使用）

## 2. Store 描述（中文）

Auronex SSH 工作台是一款跨平台 SSH 桌面客户端，采用三栏布局：左侧主机与分组导航（仅列 IP 地址，支持收藏、搜索与排序；命名子标签仅在中间工作区管理）、中间深色终端工作区（多主机/多会话标签、工具栏与广播输入）、右侧 SFTP 文件面板（当前路径文件列表、拖拽上传与传输任务）。支持密码、私钥、SSH Agent 与 MFA；主机指纹首次确认与变更阻断；密码可选择保存到本机加密文件（不使用系统钥匙串）；全程无遥测、无广告、无后台联网。

## 3. 截图清单（需在 Windows 真机截取，待维护者执行）

1. 三栏工作台主界面（含主机导航、标签、终端、SFTP 面板）
2. 新建 SSH 主机表单（默认 root、保存密码选项）
3. 连接对话框（指纹确认/认证方式）
4. SFTP 文件列表与拖拽上传提示
5. 设置与帮助浮层（外观、关于、第三方通知）

## 4. 隐私政策链接

- 随仓库 GitHub Pages 免费托管：`https://wylnexus.github.io/auronex-remote-access-studio/PRIVACY`（或 `docs/PRIVACY.md` 对应页面）
- 内容：无遥测、凭据只存本机加密文件（不使用系统钥匙串）、更新检查仅手动（见 `docs/PRIVACY.md`）

## 5. 提交前检查

- [ ] `scripts/package_msix.sh` 在 Windows SDK 环境生成 MSIX 且 `makeappx validate` 通过
- [ ] `AppxManifest.xml` Publisher 与 Partner Center 一致
- [ ] SHA256SUMS/SBOM/第三方通知/测试报告随版本归档
- [ ] Q-20 分平台真机人工验收通过（Store 签名≠自有证书签名；候选状态如实记录）
