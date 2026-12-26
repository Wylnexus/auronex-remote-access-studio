# 个人开发者零费用发布指南（Q-18 / Q-16 定版）

> 定版日期：2026-12-25。本指南取代此前“MIT/Apache-2.0 + 付费 Apple Developer/Windows 代码签名证书”的旧路线；**付费签名路线已放弃**。全程零费用：不购买 Apple Developer、不购买 Windows 代码签名证书（OV/EV/Azure）、不买域名/服务器/商标注册、不接入任何付费或绑卡服务。
> 授权结构：应用 = Auronex Proprietary License（免费专有授权，见根 `LICENSE`）；核心/SDK = 私有源码 + 二进制商用 EULA 预留（见 `docs/SDK_EULA_DRAFT.md`）。

## 1. 零费用路线一览

| 目标 | 旧路线（已放弃） | 定版零费用路线 |
| --- | --- | --- |
| 应用许可证 | MIT / Apache-2.0 | **Auronex Proprietary License**（免费专有授权，根 `LICENSE`） |
| 核心源码 | 随公开仓开源 | **私有仓 `Wylnexus/auronex-core`**；公开仓只留外壳；不合并无 CLA 外部贡献 |
| Windows 签名 | OV/EV 证书（付费） | **Microsoft Store + MSIX**（个人开发者注册免费、Store 签名）；GitHub Releases 另附未签名 MSI/NSIS + SHA-256 + SmartScreen 说明 |
| macOS 签名/公证 | Apple Developer 99 USD/年 | **ad-hoc 签名（`codesign -s -`）+ 未公证 DMG** + GitHub Releases + 自有 Homebrew tap；README 写明右键打开/系统设置放行/xattr 备选 |
| Linux 分发 | — | DEB/RPM + SHA-256；Flathub 提交（账号类动作需维护者本人） |
| 更新源 | 自建域名/HTTPS 服务器 | GitHub Releases API（免费，无域名） |
| 完整性证明 | 付费证书链 | SHA256SUMS + SBOM（CycloneDX 1.5）+ 第三方通知 + 测试报告 + GitHub Artifact Attestations（公开仓免费） |

## 2. Q-18 落地（已完成）

1. 根 `LICENSE`：Auronex Proprietary License（免费专有授权；Copyright (c) 2026 Wylnexus）；允许免费使用（含商业环境内部使用）与免费原样转发安装包（附许可证），禁止转售/收费再分发/反编译做竞品/抽取核心当 SDK 出售；修改版必须改名；商标保留（`TRADEMARK.md`）；无担保、责任限制、违规终止。
2. `CLA.md`：无 CLA 不合并；永久、全球、免版税、可转授权/再许可（含商用闭源）与贡献者权利保证；DCO 不足。
3. `Cargo.toml` 用 `license-file = "LICENSE"`、`package.json` 用 `SEE LICENSE IN LICENSE`；应用关于页、第三方通知、SBOM、README 已去掉“待确认 Q-18”。
4. 第三方依赖声明完整保留（`THIRD-PARTY-NOTICES.md`、`release/0.1.0/license-audit.json`）；55 个 review 项按 Q-05 消费侧选择记录，**不放宽、不删缺口**。

## 3. 私有核心与外壳 CI

- 私有仓 `Wylnexus/auronex-core` 保存核心历史（由公开仓 `git filter-repo` 提取，仅 `src-tauri/auronex-core` → 根），打 tag `core-v0.1.0`，上传预编译静态库 + `SHA256SUMS` 到私有 Release。
- 公开外壳仓 CI 通过**只读细粒度 token**（仅能读 `Wylnexus/auronex-core` 的 Release 资产，token 仅放 GitHub Actions Secrets）拉取核心预编译库，三平台构建；不在公开仓提交核心源码。
- 本地开发：`./scripts/dev-run.sh`（`docs/LOCAL_RUN.md`）直接命令启动；fork 者可构建外壳与前端，但完整应用需要核心授权/预编译库。

## 4. 渠道步骤（账号类动作需维护者本人）

1. **Windows Microsoft Store**：注册个人开发者账号（免费）→ 用 `scripts/package_msix.sh` 生成 MSIX 与 AppxManifest（Store 签名）→ 提交 Store 审核；描述、截图清单、隐私政策见 `docs/DISTRIBUTION.md`。
2. **macOS**：`scripts/package_macos.sh` 产出 ad-hoc 签名 + 未公证 universal DMG；上传 GitHub Releases；自有 Homebrew tap cask（caveats 写明未公证与放行步骤）。
3. **Linux**：`scripts/package_linux.sh` 产出 DEB/RPM；Flathub manifest 见 `docs/DISTRIBUTION.md` §3.4；提交需维护者账号。
4. **每版必附**：`SHA256SUMS`、SBOM（CycloneDX 1.5）、`license-audit.json`、`THIRD-PARTY-NOTICES.md`、测试报告；公开仓启用 Artifact Attestations。

## 5. 零费用边界与禁止事项

- 任何步骤若要求付费或绑卡：立即停止并报告，改用零费用替代；不伪造签名/公证/验收/测试/哈希；不把未签名候选写成正式稳定版。
- 凭据安全：密码、私钥、token、License 签名私钥不进仓库、不进日志、不进 CI 明文；验证码不要发到聊天。
- 0.1.0 仍是内部候选（未签名/未公证/未人工批准），正式发布前需维护者完成账号动作与分平台真机人工验收（Q-20）。
