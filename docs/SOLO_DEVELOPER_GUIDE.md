# 个人开发者发布指南：Q-18 应用许可证与 Q-16 签名/公证

面向**个人开发者/单人维护**的 Auronex Remote Access Studio 发布前操作手册。目标：把阶段 10 遗留的 Q-18（应用自身许可证）与 Q-16（签名/公证）从"待确认/未执行"推进到可正式发布状态，并说明哪些可以免费先做、哪些必须花钱、哪些不能省。

> **当前决定（2026-12-24）**：维护者选择**暂时保持内部未签名候选**，不申请签名/公证、不对外正式发布。本指南保留为恢复正式发布时的操作路径；在此之前只需保持候选声明、不对外分发，并注意 GitHub Actions artifact 保留期限（过期前如需继续内部使用，请自行下载保存候选包或从源码构建）。

> 本文是操作建议与检查表，不构成法律意见；涉及商业分发/雇主作品/第三方代码归属时请咨询律师或确认雇佣合同。费用、证书政策与云服务资格会变动，办理前以 Apple/微软/CA 当前官方页面为准。
>
> 当前仓库状态：**0.1.0 仍是未签名候选**（`unsigned-candidate`、`publishReady=false`）；正式发布被 Q-16/Q-18/人工验收阻断，见 `docs/RELEASE_CANDIDATE_0.1.0.md` 与 `docs/RELEASE_CHECKLIST.md`。

---

## 0. 先做决策：哪些能立刻关闭、哪些要花钱

| 项目 | 个人开发者怎么做 | 成本/周期 | 是否阻断正式发布 |
| --- | --- | --- | --- |
| **Q-18 应用自身许可证** | 选定一个许可证 → 加根 `LICENSE`、更新项目/关于页/通知/文档（§1） | 免费，半天内可完成 | **是** |
| **Q-07 包体单位** | 确认 `50 MB = 50,000,000 bytes`（十进制）口径（当前候选按此） | 免费，一句话确认 | 是（确认项） |
| **Q-15 SBOM 格式/归档** | 确认 CycloneDX 1.5 JSON + `release/0.1.0/` + CI artifact 归档（当前候选） | 免费，确认即可 | 是（确认项） |
| **Q-05 许可证政策/复核项** | 自己逐条确认 55 个 review 项的消费侧选择；商业分发建议律师/法务复核 MPL-2.0 与 NOTICE 义务 | 免费～数千元（如需律师） | 是（确认项） |
| **Q-20 审批人/渠道/回退** | 个人项目：审批人=你本人（记录姓名/日期）；官方渠道=GitHub Releases；0.1.0 无上一稳定版，发布后保留上一版 | 免费 | 是（确认项） |
| **Q-16 macOS 签名+公证** | 加入 Apple Developer Program（个人），Developer ID Application 证书 + notarytool + stapler | **US$99/年**；1–3 天 | **是** |
| **Q-16 Windows 签名** | Azure Trusted Signing（如个人资格可用）或 OV 代码签名证书 + signtool | 约 **US$10/月** 或 **US$200–500/年**；1 天–2 周 | **是** |
| **Q-16 Linux** | 无强制签名；DEB/RPM 的 SHA-256 已生成；可选 debsigs/rpmsign | 免费 | 否（已有 SHA-256） |
| **三平台安装验收** | 找真机/虚拟机（Windows、Linux）按 `RELEASE_CHECKLIST` 走安装/启动/回归/卸载 | 免费～云主机费用 | **是** |
| **人工批准** | 按清单逐项核对签名、哈希、公证、测试报告，填写 `approval` 并留存记录 | 免费 | **是** |

**结论**：不花钱能先关闭 Q-18、Q-07、Q-15、Q-05（自审）、Q-20 与大部分文档/验收准备；要正式对外发布 0.1.0，macOS 的 Apple Developer 会员与 Windows 代码签名基本不可省。若暂时不想花这笔钱，可以继续把 0.1.0 作为**内部未签名候选**使用/自测，但不要对外发布或声称稳定版（PRD 要求正式版签名+公证，且不得发布预览版）。

---

## 1. Q-18：应用自身许可证（免费，建议先做）

### 1.1 先做归属确认（个人开发者最容易踩的坑）

在选许可证前确认三件事：

1. **代码归属**：是否全部由你个人在业余时间独立编写？若使用公司设备/工作时间、或与前雇主/客户有 IP 条款，先确认权利归属；否则"个人 MIT"可能无权授权。
2. **是否含第三方代码**：当前仓库为自写代码 + 开源依赖（无拷贝进仓库的第三方源码）；第三方依赖许可见 `THIRD-PARTY-NOTICES.md` 与 `docs/LICENSE_AUDIT.md`。你只能对自己的代码授权，不能改变第三方依赖的许可证。
3. **署名/年份**：决定版权行，例如 `Copyright (c) 2026 <你的姓名或 ID>`；可用昵称/网名，但需与发布账号一致、可追溯。

### 1.2 选一个许可证（个人项目推荐）

| 方案 | 适用场景 | 你要承担的义务 | 备注 |
| --- | --- | --- | --- |
| **MIT**（推荐给个人开源） | 希望代码被广泛使用、最简许可 | 保留版权与许可声明 | 与 Rust 生态/大多数依赖兼容；专利条款缺失（一般个人项目可接受） |
| **Apache-2.0** | 希望含明确专利授权/贡献条款 | 保留版权/许可/NOTICE，修改文件需声明 | 与 MIT 依赖兼容，但与 GPLv2-only 不兼容（当前依赖无 GPL） |
| **MIT OR Apache-2.0**（Rust 生态常用，推荐） | 想同时给用户两种选择（Rust 官方 crate 常用双许可） | 按所选分支履行；保留两份许可证文本 | 对个人开发者最省事：根目录放 `LICENSE-MIT` + `LICENSE-APACHE`，文档说明 dual-licensed |
| **专有/All rights reserved** | 不想开源、只发二进制 | 不授予他人复制/修改权；仍需遵守第三方依赖许可 | 根 `LICENSE` 写专有声明；关于页显示 `Proprietary`；不发布源码或仅发布二进制 |

> **推荐**：个人开源选 **MIT OR Apache-2.0**（或只选 MIT）；想保留商业/闭源可能选专有。**不要**随手写 "MIT" 却把第三方代码当作自己的，也**不要**在未选许可证时发布正式版（当前关于页/通知会如实显示"待确认"）。

### 1.3 选定后要改的位置（清单）

以 `MIT OR Apache-2.0` 为例；若只选一个许可证，相应删减：

1. **根目录许可证文件**：新增 `LICENSE-MIT`（MIT 全文，版权行你的名字/2026）与 `LICENSE-APACHE`（Apache-2.0 全文，可从 https://www.apache.org/licenses/LICENSE-2.0.txt 获取）；或单 `LICENSE`。GitHub 会自动识别。仓库根当前**没有** `LICENSE`，`THIRD-PARTY-NOTICES.md` 与关于页因此标注"待确认"。
2. **`src-tauri/Cargo.toml`**：`license = "MIT OR Apache-2.0"`（当前无此字段；Cargo 元数据会进入 SBOM 的应用组件）。
3. **`package.json`**：`"license": "MIT"` 或 `"MIT OR Apache-2.0"`（若包标记 `private` 也建议写；避免 npm 工具链警告）。
4. **应用内关于/许可证说明**：
   - `src-tauri/src/commands/app_commands.rs`：`APP_LICENSE`（当前"待确认…"）与 `app_info.license_pending`（当前 `true`）→ 改成你的许可证与 `false`；相关 Rust 测试同步（搜索 `license_pending`、`待确认`）。
   - `src/pages/help/helpContent.ts`：`LICENSE_NOTE`（当前"应用自身许可证待确认（Q-18）…"）→ 改成"应用自身以 MIT OR Apache-2.0 许可；第三方组件许可见…"；保留测试关键字（`helpContent.test.ts` 断言"版权通知/第三方/发布/THIRD-PARTY-NOTICES.md/查看第三方通知"等，按需同步）。
   - `src/pages/help/helpPage.ts`：关于页 `licensePending` 徽标与 `showThirdPartyNotices()` 文案（"应用自身许可证仍待确认（Q-18）"）→ 改为已确认表述；`about` 回退文案 `ABOUT_FALLBACK_EN` 同步。
   - `src/styles.css` 可保留样式；`status-badge status-pending` 不再显示。
5. **通知与审计**：
   - `scripts/generate_notices.py` 头部当前写"应用自身许可证与版权声明：待确认（Q-18）…"→ 改成你的许可证/版权行；重新执行 `python3 scripts/generate_sbom.py`（应用组件 licenses 若从 Cargo.toml 读取会自动更新，需按脚本实际行为检查/必要时调整 `license_common` 的应用组件元数据）与 `python3 scripts/generate_notices.py`；提交更新后的 `release/0.1.0/sbom.cdx.json`、`license-audit.json`、`THIRD-PARTY-NOTICES.md` 与 `docs/LICENSE_AUDIT.md`。改完跑 `generate_sbom.py --check`、`check_licenses.py`、`generate_notices.py --check`。
   - **不要**只改 `LICENSE` 文件而忘了通知/关于页：它们会立刻与仓库不一致（verifier 会查一致性）。
6. **文档**：`docs/OPEN_QUESTIONS.md` Q-18 标记"已确认（日期，许可证 X）"并保留变更记录；`docs/RELEASE_CHECKLIST.md`、`docs/RELEASE_CANDIDATE_0.1.0.md`、`README.md`、`docs/REQUIREMENTS_TRACEABILITY.md`（RT-15-04、变更记录）同步；`docs/LICENSE_AUDIT.md` 头部"应用自身许可证待确认"改掉。
7. **重新构建候选**：许可证/关于页改动会改变二进制与 JS，需重新构建、重算哈希、重跑测试、重新生成元数据/候选包（新提交 + 新 CI run）；不能只改文档沿用旧候选。

> 若选择**专有**：根 `LICENSE` 写 `Copyright (c) 2026 <你> — All rights reserved.`；`Cargo.toml` 可用 `license = "LicenseRef-Proprietary"` 或按 Cargo 规范使用 `license-file = "LICENSE"`（推荐后者，避免未知 SPDX 触发审计 unknown；需同步 `license_policy.py`/应用组件解析）；关于页显示 `Proprietary — All rights reserved`；第三方通知与依赖许可义务不变。

### 1.4 Q-05 / Q-15 / Q-07 / Q-20 的个人确认方式

- **Q-05**：逐条看 `docs/LICENSE_AUDIT.md` §5 与 `license-audit.json` 的 55 个 review 项（MPL-2.0 18 个、多 OR 分支、WITH LLVM-exception、aws-lc AND、r-efi 可选 LGPL 等）。个人自审可记录：`docs/OPEN_QUESTIONS.md` Q-05 写"已由项目负责人（个人）于 YYYY-MM-DD 复核候选政策与 55 项建议，接受 …；不构成法律意见"；若商业分发/担心 MPL-2.0 义务，再找律师。不要删除复核项或放宽策略来"清零"。
- **Q-15**：确认"CycloneDX 1.5 JSON + 随版本提交 `release/<version>/` + 候选包归档 + CI artifact"即可；如要做外部 schema 校验，可另加 `cyclonedx-cli validate`（当前未执行，如实记录）。
- **Q-07**：确认 50 MB = 50,000,000 bytes（十进制）；当前候选 5 包最大 8,029,639 bytes（RPM），远低于上限。若改为 MiB 需同步脚本 `--unit`/`--limit` 与文档。
- **Q-20**：个人项目通常审批人=你本人、官方渠道=GitHub Releases、回退策略=保留上一稳定版安装包与 SHA-256；在 `release-metadata.json` 用 `--approval-status approved --approver "<姓名>" --approved-at "<ISO>"` 生成，人工批准记录（日期/核对项/签名指纹/公证 ID/CI artifact digest）留档；0.1.0 首次发布无上一稳定版，发布前在发布说明补一句。

---

## 2. Q-16：签名与公证（要花钱，按平台办理）

### 2.1 macOS：Apple Developer + Developer ID + 公证（必须）

**为什么必须**：macOS 对下载的 DMG/App 启用 Gatekeeper；未签名/未公证的 app 默认被拦截（用户需右键打开/系统设置放行），且 PRD/RELEASE 要求 DMG 签名+公证。自签名证书不能替代 Developer ID（用户仍会被警告且无法公证）。

**费用与资格**：Apple Developer Program **个人（Individual）US$99/年**（需 Apple ID、双重认证、真实身份验证；个人账号以个人法定姓名发布，不能像公司账号那样显示公司名；可在 App Store Connect 查看当前价格/协议）。个人开发者**可以**申请 Developer ID Application 证书并公证非 App Store 分发的 DMG。

**步骤**：

1. 加入 Apple Developer Program（Apple Developer 网站/Developer App；个人身份验证通常 1–2 天）。
2. 在 Apple Developer 后台 Certificates 创建 **Developer ID Application** 证书：用 Keychain Access 生成 CSR（`Certificate Assistant → Request a Certificate from a Certificate Authority`，保存到磁盘），上传 CSR，下载 `.cer`；在 Keychain 导入 `.cer` 与私钥，导出 `.p12`（设强密码）。记录 Team ID（Membership 页）与证书 Common Name（如 `Developer ID Application: Your Name (TEAMID)`）。
3. 公证凭据（二选一，推荐 App Store Connect API Key）：
   - **Apple ID + App 专用密码**：在 appleid.apple.com 生成 app-specific password；CI 用 `xcrun notarytool store-credentials` 或 Tauri 环境变量 `APPLE_ID`/`APPLE_PASSWORD`/`APPLE_TEAM_ID`。
   - **App Store Connect API Key**：Users and Access → Integrations → App Store Connect API 新建 Key（App Manager 权限），下载 `.p8`（只能下一次）；记录 Issuer ID、Key ID；CI 用 `APPLE_API_ISSUER`/`APPLE_API_KEY`/`APPLE_API_KEY_PATH`（或 `notarytool --key ...`）。**`.p8` 私钥与 `.p12` 不入库、不进日志/artifact**。
4. 本地先验证一次签名/公证，再上 CI：
   ```bash
   # 签名（Tauri 构建产物路径示例；实际 app 名以产物为准）
   codesign --force --deep --options runtime --timestamp \
     --sign "Developer ID Application: Your Name (TEAMID)" \
     "src-tauri/target/aarch64-apple-darwin/release/bundle/macos/Auronex Remote Access Studio.app"
   # 公证（zip 或 dmg 均可；推荐对最终签名后的 dmg 提交）
   xcrun notarytool submit "…/Auronex Remote Access Studio_0.1.0_aarch64.dmg" \
     --keychain-profile "AC_PASSWORD" --wait
   # 装订（staple）到 dmg/app，供离线校验
   xcrun stapler staple "…/Auronex Remote Access Studio_0.1.0_aarch64.dmg"
   # 校验
   codesign --verify --deep --strict --verbose=2 "…/Auronex Remote Access Studio.app"
   spctl -a -vv --type open --context context:primary-signature "…dmg"
   xcrun stapler validate "…dmg"
   ```
   > Tauri v2 支持通过环境变量自动签名/公证（常见：`APPLE_CERTIFICATE`（base64 p12）、`APPLE_CERTIFICATE_PASSWORD`、`APPLE_SIGNING_IDENTITY`、`APPLE_ID`、`APPLE_PASSWORD`、`APPLE_TEAM_ID`，或 API Key 变量）；具体变量名/是否启用自动公证以你使用的 Tauri CLI 版本文档与 `pnpm tauri build --help` 为准。**在证书到位前，仓库 CI 不启用签名步骤，也不应把未验证的签名脚本当成已通过。**
5. **签名顺序很重要**：先签名/公证/装订 → 再计算最终 SHA-256 写入 `release-metadata.json`/`SHA256SUMS`。任何签名后的重打包都会改变哈希；**不要**对未签名包先算哈希再补签名。

### 2.2 Windows：MSI 代码签名

**为什么必须**：PRD 要求 MSI 签名；未签名 MSI 会触发 SmartScreen "未知发布者"，企业环境可能直接拦截。自签名证书不被 SmartScreen 信任。

**个人可选路径（办理前向服务商确认个人资格与价格）**：

| 方案 | 大致成本 | 个人可行性 | 说明 |
| --- | --- | --- | --- |
| **Azure Trusted Signing**（微软云签名） | 约 **US$9.99/月**（Basic） | 需满足微软资格/身份验证（以 Azure 页面为准；部分地区/个人可能受限） | 无需自购硬件 token；CI 通过 Azure 凭据/`trusted-signing-action` 调用；证书由微软托管 |
| **OV 代码签名证书**（Sectigo/DigiCert/GlobalSign/SSL.com 等） | 约 **US$200–500/年** | 个人/个体经营者通常可申请（需身份/地址验证） | 证书文件/云 HSM；可用 `signtool` 或 CA 云签名工具；SmartScreen 信誉需积累 |
| **EV 代码签名证书** | 约 **US$300–700/年** | 个人可申请但验证更严，常需硬件 token/云 HSM | SmartScreen 即时信誉较好，但成本/流程更高；PRD 未强制 EV |
| 自签名证书 | 免费 | — | **不可用于正式发布**：用户/企业仍不信任，无法满足签名要求 |

**步骤（以证书 `.pfx` + signtool 为例；Azure Trusted Signing 用其官方 action/CLI）**：

1. 向 CA/微软购买并完成身份验证，取得代码签名证书（`.pfx`/`.p12` 或云签名凭据）。设置强密码；离线备份；开启 2FA。
2. 本地签名并验证（或配置 Tauri `bundle.windows` 的 `certificateThumbprint`/`digestAlgorithm`/`timestampUrl`，具体字段以 Tauri v2 文档为准）：
   ```powershell
   signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f cert.pfx /p "$env:WIN_CERT_PASSWORD" `
     "src-tauri\target\x86_64-pc-windows-msvc\release\bundle\msi\Auronex Remote Access Studio_0.1.0_x64_en-US.msi"
   signtool verify /pa /v "…msi"
   ```
   > 时间戳服务器用 CA 推荐地址；如用 Azure Trusted Signing，则按其 `trusted-signing-action` / `sign.exe` 签名并验证。云签名/硬件 token 不导出私钥，安全性更好。
3. 签名后**重新计算 MSI SHA-256**，更新元数据/候选包。
4. 注意：Tauri 默认先打 MSI 再签名；若对 MSI 内 exe 也要签名，需在打包前签 exe（或使用 Tauri 内置签名配置），避免"只签外层、内部 exe 未签"的不完整状态；以 `signtool verify /pa /v` 对关键二进制逐一验证。

### 2.3 Linux：DEB/RPM 的 SHA-256

- 当前候选已生成 DEB/RPM 的 SHA-256（`release-metadata.json`、`SHA256SUMS`），满足 Q-16 的 Linux 部分；**无需代码签名**。
- 可选增强（不阻断）：`debsigs`/`rpmsign` 包签名或仓库签名；若做，需在发布页提供公钥；当前未执行，如实记录。

### 2.4 GitHub Actions Secrets 与保护配置（个人也建议做）

在仓库 **Settings → Environments** 建 `release` 环境（启用 **Required reviewers**，只允许你自己的账号批准），把签名/审批任务绑定到该环境；Secrets 放 **Environment secrets** 而不是普通 repo secrets，降低误用风险。建议名称（按最终 CI 实现调整）：

| Secret | 用途 |
| --- | --- |
| `APPLE_CERTIFICATE` | base64 编码的 Developer ID Application `.p12`（`base64 -i cert.p12`） |
| `APPLE_CERTIFICATE_PASSWORD` | `.p12` 密码 |
| `APPLE_SIGNING_IDENTITY` | 证书 Common Name（`Developer ID Application: … (TEAMID)`） |
| `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID` | 公证（Apple ID + App 专用密码 + Team ID） |
| 或 `APPLE_API_ISSUER` / `APPLE_API_KEY` / `APPLE_API_KEY_PATH` | 公证（App Store Connect API Key；`.p8` 内容/路径） |
| `WIN_CERTIFICATE` / `WIN_CERTIFICATE_PASSWORD` | base64 `.pfx` 与密码（若用证书文件） |
| 或 `AZURE_TENANT_ID` / `AZURE_CLIENT_ID` / `AZURE_CLIENT_SECRET` / `AZURE_TRUSTED_SIGNING_ENDPOINT` / `AZURE_CODE_SIGNING_ACCOUNT` / `AZURE_CERTIFICATE_PROFILE` | Azure Trusted Signing |

安全规则：Secrets 只通过 `${{ secrets.* }}` 注入、不 `echo`/不写文件到持久路径/不上传 artifact；CI 步骤关闭 `set -x`；不使用 `pull_request_target` 暴露 Secrets；PR 来自 fork 时禁止签名；证书/密码/API Key 轮换与离线备份；泄露后立即在 Apple/CA/Azure 吊销并重签。

### 2.5 签名到位后需要改的 CI 与发布流程（当前仓库尚未启用）

当前 `.github/workflows/ci.yml` 只有**未签名候选**流程（`--signature-status unsigned-candidate`、`--allow-unsigned`、不签名）。证书到位后建议按以下顺序改造并**先在受保护分支/手动触发验证**：

1. 构建 job 注入签名环境变量（仅 `main`/tag + 受保护环境）；macOS 导入证书到临时 keychain、构建、签名/公证/装订、`codesign/spctl/stapler` 校验；Windows 用 signtool/Azure 签名并 `signtool verify /pa` 校验。
2. 构建产物上传时确保是**签名后**的最终产物；计算最终 SHA-256。
3. `release-candidate` job 改用严格流程：
   ```bash
   python3 scripts/generate_release_metadata.py ... \
     --signature-status signed-notarized \
     --approval-status approved --approver "<姓名>" --approved-at "<ISO8601>" \
     ...（其余参数不变）
   python3 scripts/verify_release.py --release-dir candidate \
     --expected-commit "${{ github.sha }}" \
     --expected-run-id "${{ github.run_id }}" \
     --expected-run-attempt "${{ github.run_attempt }}"
   ```
   此时元数据 `candidate=false`、`publishReady=true`、`releaseBlockers=[]`；若任一校验失败必须阻断发布。
4. 增加**真实签名验证**步骤（阶段 11 要求）：`codesign --verify --deep --strict`、`spctl -a -vv`、`stapler validate`、`signtool verify /pa /v`；并把 `release-metadata.json` 纳入受签名/受保护归档（或 CI OIDC attestation / 受保护 artifact digest），避免"手改 metadata 绕过严格模式"——当前阶段 10 的 `verify_release.py` 严格模式**只是字段/一致性门禁**（见 ADR-010 与 BUILD_BASELINE §9.5）。
5. 人工批准：核对签名指纹、公证 ID、CI artifact digest、5 包哈希/大小、测试报告、SBOM/审计/通知后，在 `docs/RELEASE_CANDIDATE_<version>.md`（或正式发布记录）留档；更新 `docs/RELEASE_CHECKLIST.md` 逐项打勾；发布到官方渠道并保留上一稳定版。
6. **不要**改动已签名产物（会破坏签名/哈希）；任何重建都要重新签名/公证/重算哈希/重新复验。

### 2.6 费用/时间现实评估（个人）

- 只做开源/自用、暂不对外正式发布：保留候选即可（免费），但 README/关于页必须继续标注"未签名候选、未发布"。
- 要正式发布 0.1.0：**Apple US$99/年 + Windows 约 US$10/月或 US$200+/年**；加上 Windows/Linux 真机验收时间（1–2 天）与公证等待（通常数分钟–数小时）；总周期约 1–3 周（取决于证书审核/个人资格验证）。
- 可先关闭 Q-18/Q-07/Q-15/Q-05/Q-20（免费），同时启动 Apple/Windows 证书申请；证书下来后按 §2.5 改造 CI、重建、验收、发布。

---

## 3. 推荐执行顺序（个人开发者检查表）

**第 1 周（免费，先做）**
- [ ] 确认代码归属/署名；选定许可证（建议 MIT OR Apache-2.0）→ 按 §1.3 改根 `LICENSE*`、`Cargo.toml`、`package.json`、关于页/帮助/通知/审计/文档；重生成 SBOM/审计/通知；跑全部门禁与测试。
- [ ] 确认 Q-07（十进制 MB）、Q-15（CycloneDX 1.5 + 归档）、Q-05（逐条复核 55 项并记录）、Q-20（审批人=本人、GitHub Releases、回退策略）。
- [ ] 在 Windows/Linux 真机/虚拟机完成安装、启动、核心回归、卸载验收并记录（可用签名前的未签名候选先做功能验收，但正式发布仍需签名后复验）。
- [ ] 配置 GitHub `release` Environment + 审批人；准备签名材料（见第 2 周）。

**第 2–3 周（付费/证书）**
- [ ] 加入 Apple Developer Program，创建 Developer ID Application 证书与公证 API Key/专用密码；本地验证签名/公证/装订/校验。
- [ ] 办理 Windows 代码签名（Azure Trusted Signing 或 OV 证书）；本地验证 signtool/verify。
- [ ] 把签名/公证/校验步骤接入 CI（受保护环境）；用**新提交**重建 5 包；生成 `signed-notarized` + `approved` 元数据；严格 `verify_release.py --expected-*` 通过；增加真实签名校验与 metadata 受控绑定。
- [ ] 按 `docs/RELEASE_CHECKLIST.md` 逐项验收；人工批准并留档（approver/approvedAt/指纹/公证 ID/artifact digest）。
- [ ] 发布 GitHub Releases：5 包 + `SHA256SUMS` + 发布说明 + SBOM/审计/通知 + 验收记录；保留上一稳定版；更新 README 状态为正式版（若仍为候选则保持候选声明）。

**不要做的事**
- 不要为了"看起来完成"而编造许可证、签名、公证 ID、哈希或测试结果。
- 不要把未签名/未公证包标成正式稳定版，或用 `--allow-unsigned` 当发布门禁。
- 不要把证书/密码/API Key 提交进仓库、日志、artifact；不要把 `release-metadata.json` 手改成 `signed-notarized` 当作真实签名。
- 不要删除 55 项复核或 69 个文本缺口记录来"清零"；如需补齐，按 Q-05 逐项处理并保留记录。

---

## 4. 相关文档

- 许可证审计与 55 项复核：`docs/LICENSE_AUDIT.md`、`release/0.1.0/license-audit.json`、`THIRD-PARTY-NOTICES.md`
- 发布要求与清单：`docs/RELEASE.md`、`docs/RELEASE_CHECKLIST.md`、`docs/RELEASE_CANDIDATE_0.1.0.md`、`docs/BUILD_BASELINE.md`
- 签名方案与边界：`docs/ADR/ADR-010-signing-custody.md`
- 待确认项：`docs/OPEN_QUESTIONS.md`（Q-05/Q-07/Q-15/Q-16/Q-18/Q-20）
- 需求追溯：`docs/REQUIREMENTS_TRACEABILITY.md`
- 使用说明：`README.md`
