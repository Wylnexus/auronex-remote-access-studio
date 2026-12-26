# 零费用分发与渠道准备（阶段 12 / C12 定版）

> 全程零费用：不购买 Apple Developer、不购买 Windows 代码签名证书、不买域名/服务器/商标注册、不接入付费或绑卡服务。
> 应用授权：Auronex Proprietary License（免费专有授权；根 `LICENSE`）；核心私有（`Wylnexus/auronex-core`）；商标保留（`TRADEMARK.md`）；外部贡献须签 `CLA.md`。

## 1. 每版必附发布材料

| 文件 | 来源 |
| --- | --- |
| `SHA256SUMS` | 对全部安装包计算 SHA-256；`shasum -a 256` / `Get-FileHash` 核对 |
| `sbom.cdx.json` | `python3 scripts/generate_sbom.py`（CycloneDX 1.5，637 组件） |
| `license-audit.json` | `python3 scripts/check_licenses.py`（allowed 582 / review 55 / blocked 0 / unknown 0） |
| `THIRD-PARTY-NOTICES.md` | `python3 scripts/generate_notices.py`（含全部第三方版权/许可文本与 69 缺口） |
| `test-report.json` | `python3 scripts/run_test_report.py`（Rust + 前端 + 脚本） |
| `release-metadata.json` | `python3 scripts/generate_release_metadata.py`（含 `signed=false`、`notarized=false`、`publishReady=false` 候选标记） |

公开仓启用 **GitHub Artifact Attestations**（Settings → Actions → Attestations，免费；发布 workflow 使用 `actions/attest-build-provenance@v2`），不伪造签名状态。

## 2. Windows：Microsoft Store + MSIX（Store 签名）

- **为何 MSIX**：个人开发者注册 Microsoft Store 免费，Store 对 MSIX 进行签名；MSI 进 Store 仍需自有代码签名证书（付费），故走 MSIX。
- **脚本**：`scripts/package_msix.sh`（需 Windows SDK `makeappx.exe`/`signtool.exe`；在 Windows 环境或安装 Windows SDK 的构建机执行；本 macOS 主机仅生成清单与脚本，未执行 packaging）。
- **清单**：`scripts/data/AppxManifest.xml`（Application/Identity/Publisher 占位为 `CN=Wylnexus`，实际 Store 发布时由 Partner Center 提供的 Publisher 替换；不写死任何账号/验证码）。
- **Store 提交材料**：`docs/STORE_SUBMISSION.md`（描述、截图清单、隐私政策链接、分级与能力声明）。
- **GitHub Releases**：另附未签名 MSI/NSIS + SHA-256 + SmartScreen 说明（右键属性/更多信息→仍要运行；核对 SHA-256）。
- **Scoop manifest**：`scripts/data/auronex.json`（需维护者在自有 scoop bucket 中发布）。

## 3. macOS：未公证 DMG + Homebrew tap

- **脚本**：`scripts/package_macos.sh`（ad-hoc 签名 `codesign -s - --deep --force` + `hdiutil create`；不调用 Apple 公证服务）。
- **打开方式**（README/测试说明/tap caveats 同步）：未公证，首次打开右键“打开”→ 仍要打开；或“系统设置 → 隐私与安全性”放行；备选 `xattr -dr com.apple.quarantine "/Applications/Auronex Remote Access Studio.app"`。
- **Homebrew cask**：`scripts/data/auronex.rb`（自有 tap，如 `Wylnexus/homebrew-tap`；caveats 写明未公证与放行步骤；cask 不自动去除隔离属性，需用户知情放行）。
- **universal DMG**：`lipo -create` 合并 arm64/x86_64 二进制（需两架构构建产物；本机已构建两架构核心静态库，外壳两架构构建待执行）。

## 4. Linux：DEB / RPM / Flathub

- **脚本**：`scripts/package_linux.sh`（基于 `src-tauri/target/release/bundle` 的 DEB/RPM 产出 `SHA256SUMS` 与校验报告；不自动签名）。
- **Flathub manifest**：`scripts/data/studio.auronex.remote-access.yml`（flatpak-builder 骨架；提交 Flathub 需维护者账号与审核）。

## 5. 隐私政策页（GitHub Pages 免费）

- 文件：`docs/PRIVACY.md`（GitHub Pages 可直接从 `docs/` 或根启用；零费用、无域名）。
- 内容要点：无遥测；密码仅存系统钥匙串（macOS Keychain / Windows Credential Manager / Linux Secret Service），不写数据库/日志/localStorage；更新检查仅手动触发 GitHub Releases API；本地日志脱敏；无账号、无云同步。

## 6. 分平台验收清单（能自动化的已执行，真机人工项如实标注待维护者）

| 项 | 可自动验证 | 人工/账号动作 |
| --- | --- | --- |
| 安装包结构（DMG 挂载/CRC、DEB/RPM 元数据、MSIX 清单） | `scripts/package_*.sh --check`；`hdiutil verify`（已通过） | Windows `makeappx` 打包需在 Windows 环境执行（未执行） |
| 哈希一致性（SHA256SUMS ↔ 包） | `shasum -a 256`（已通过） | 各渠道上传后复核（待维护者） |
| 启动冒烟（隔离 HOME） | `./scripts/dev-run.sh --clean`（已通过） | 三平台真机启动与核心 SSH/SFTP 人工回归（待维护者） |
| 签名/公证状态 | 如实记录 `signed=false`、`notarized=false`（ad-hoc 仅 macOS） | Microsoft Store 提交与 Store 签名（待维护者）；macOS 未公证放行人工确认（待维护者） |
| 第三方通知/SBOM/审计/测试报告 | 全部 `--check` 与 `run_test_report.py` 全绿 | 无 |
| 渠道发布 | 脚本与说明就绪 | Store 注册与提交、Flathub 提交、GitHub Release 创建、Homebrew tap 推送（均需维护者账号） |

> **严禁**：伪造签名/公证/验收/测试结果；把 unsigned 候选写成正式稳定版；把核心源码推到公开仓库或公开 Release/artifact。
