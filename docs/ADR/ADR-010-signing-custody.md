# ADR-010：签名、公证、证书保管与 CI 权限

- 状态：**已定版（2026-12-25，Q-16：零费用签名方案）**；证书未配置，候选为 unsigned-candidate（见 OPEN_QUESTIONS Q-16）
- 日期：2026-12-24
- 关联：PRD §13、RELEASE §5/§9、RT-13-10、RT-HARD-05~12、ROADMAP 阶段 10/11

## 背景（Context）

PRD §13 与 RELEASE §5 要求：
- macOS DMG 必须签名和公证后才可发布；
- Windows MSI 必须使用受控签名流程并验证签名状态；
- Linux DEB/RPM 必须提供 SHA-256；
- 证书、签名密钥与发布凭据不得写入仓库、普通日志或构建产物；
- 签名会改变文件内容，必须对最终签名后的文件重新计算 SHA-256，并重新做必要的安装包级测试。

当前仓库与 CI **没有任何签名/公证凭据**（Q-16 待确认），CI 只产出未签名安装包。因此阶段 10 只能产出"未签名候选发布包"，不能产出可正式发布的签名包。

## 备选方案（Options）

1. **在仓库/CI 配置中写入证书内容**：违反 RELEASE §5（凭据不得入库/日志/产物），且泄露风险高。**禁止**。
2. **在 CI 中使用 GitHub Actions Secrets 注入证书与口令（采用，待 Q-16）**：secrets 仅在受保护分支/受控 workflow 中可用；日志不打印内容；签名在构建 job 内完成后重新计算哈希并上传产物；PR 不暴露 secrets。
3. **仅本地离线签名**：产物需从 CI 下载后由持有证书的维护者在本机签名/公证并重新上传；可追溯性较弱、跨平台操作复杂，作为备选。
4. **不签名直接发布**：违反 PRD §13/RELEASE §5。**禁止**。

## 决定（Decision，候选）

### 当前状态（阶段 10，未配置证书）
- CI 不执行签名/公证；`release-candidate` job 产出的包显式标记 `signature.status = "unsigned-candidate"`、`signed=false`、`notarized=false`、`publishReady=false`，`releaseBlockers` 含 `signing-notarization-pending`、`human-approval-pending`。
- `scripts/verify_release.py` **默认严格模式**要求 `signed-notarized` + `publishReady=true` + `approval.status="approved"`；只有显式 `--allow-unsigned` 才允许候选包通过（且强制 unsigned 字段一致、`publishReady=false`）。
- 未签名候选包**不得**作为正式稳定版发布；仅用于内部候选验收。
- **严格模式的边界（重要，阶段 10 复验后补充）**：当前 `verify_release.py` 严格模式是**字段/一致性门禁**，不是密码学签名验证：它校验 metadata 字段自洽（签名状态、审批人/批准时间非空合法、`releaseBlockers` 为空、`candidate=false`、版本/commit/run 一致）、产物与支撑文件大小/SHA-256、`SHA256SUMS`、跨文件版本与 commit 绑定（`test-report`、SBOM、审计），并可接受 CI 传入的 `--expected-commit/--expected-run-id/--expected-run-attempt` 绑定真实 run；但它**不调用** `codesign`/`spctl`/`notarytool`/`signtool`，也不对 `release-metadata.json` 自身做签名（metadata 与 `SHA256SUMS` 互不包含）。因此手改 metadata（把状态改成 signed/approved 等）可以绕过字段门禁（已在隔离副本中验证）。正式发布前必须：(a) 真实签名/公证并由阶段 11 增加真实签名校验（`codesign --verify --deep --strict`、`spctl -a -vv`、`stapler validate`、`signtool verify /pa`）；(b) metadata/审批记录由受控签名流程生成或纳入受保护归档（如签名/公证/CI artifact digest 与人工批准记录），不以可手改的本地 JSON 作为唯一信任根；(c) 人工批准核对证书指纹、公证 ID 与 CI artifact digest。阶段 10 仅将其作为候选/字段门禁，不宣称已完成密码学签名验证。

### 目标方案（Q-16 确认后实施，阶段 11 前）
- 凭据仅存于 GitHub Actions Secrets（受保护环境 + 审批），不入库、不入日志/产物、不出现在 PR 触发的 workflow：
  - macOS：Developer ID Application 证书（base64 `.p12`）与密码、Apple ID / Team ID / app-specific password（或 App Store Connect API key）。构建 job 内导入临时 keychain → `codesign`（hardened runtime、时间戳）→ 打包 DMG → `xcrun notarytool submit --wait` → `stapler staple`；随后 `codesign --verify --deep --strict`、`spctl -a -vv`、`stapler validate` 记录结果，并对最终 DMG 重新计算 SHA-256。
  - Windows：受控代码签名证书（`.pfx` 或云 KMS/HSM 签名服务）→ `signtool sign`（含时间戳）→ `signtool verify /pa`；若使用云签名需记录签名服务与证书指纹；随后对最终 MSI 重新计算 SHA-256。
  - Linux：DEB/RPM 不做代码签名；发布 SHA-256；DEB 可附 `debsigs`/仓库签名（Q-16 确认是否需要）。
- 发布元数据增加：`signature.status="signed-notarized"`、`signed/notarized=true`、证书指纹/签名时间/公证提交 ID（不含私钥）、最终产物哈希；`approval` 由人工批准后填写 `approver/approvedAt` 并更新元数据。
- 阶段 11 发布流程应把 `release-metadata.json` 本身纳入受控归档/签名（或以 CI OIDC attestation/受保护 artifact digest 绑定），使严格模式校验的元数据不可被本地手改伪造；在此之前不得把严格模式 PASS 当作签名真实性证明。
- CI 权限：`permissions: contents: read` 保持最小；签名 job 仅在 tag/受保护分支运行，使用 environment 保护与 required reviewers；上传产物前执行 `verify_release.py`（严格模式）；发布（创建 GitHub Release/上传）使用单独受控 job 与最小权限 token，避免 PR 可写。
- 签名后必须重跑 `verify_release.py` 与安装包级冒烟（macOS 挂载/启动、Windows 安装/启动、Linux 安装/启动）并归档证据；"测试产物与发布产物一致"以最终签名文件哈希为准。

### 影响（Consequences）
- 在 Q-16 确认且证书配置前，阶段 10 只能关闭"候选发布"部分；**正式发布门禁（签名/公证）不满足**，阶段 10 不得整体标记为完成，阶段 11 也不能发布。
- 未签名候选包不可对外发布；若误用严格校验会被 `verify_release.py` 阻断。
- 证书续期/轮换、签名服务故障、公证失败需人工介入；失败时按 RELEASE §11 停止发布，不静默替换产物。
- 本 ADR 不记录任何秘密值；密钥轮换与保管流程由项目负责人另行确认（Q-16）。

## 迁移办法（Migration）
无数据迁移。证书配置后，从下一次候选构建起生效；旧候选元数据保留 `unsigned-candidate` 状态与原始哈希，不重写历史记录。
