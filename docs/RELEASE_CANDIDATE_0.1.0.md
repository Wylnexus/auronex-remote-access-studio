# 候选发布记录：0.1.0（未签名、未公证、未批准）

> **当前状态（C36）**：本文件归档的候选产物/元数据仍对应 C4 `66b77d1`（run 51524101291，已因 ACL 缺陷作废）；当前 HEAD 已更新到 C36（见 `docs/BUILD_BASELINE.md` §38），**尚无与当前 HEAD 对应的 CI 候选产物**。正式发布前必须由 CI 针对当前 HEAD 重新构建、复验并重新归档候选记录、哈希与测试报告；本机 `~/Desktop/AI/auronex-0.1.0-test/` 仅作内部测试。

- 状态：**候选发布（candidate）**，不是正式稳定版，不得对外发布。
- 产品：Auronex Remote Access Studio 0.1.0
- 平台/包型：macOS aarch64 DMG、macOS x86_64 DMG、Windows x86_64 MSI、Linux x86_64 DEB、Linux x86_64 RPM
- 源码提交：**`66b77d1ef89ce9487cbfda95192e91627b42da4f`**（短 `66b77d1`，`feat(hosts,docs): add host create/edit/duplicate/delete UI, rewrite README as user guide and add solo developer release guide`）
- CI run：[**51524101291**](https://github.com/Wylnexus/auronex-remote-access-studio/actions/runs/51524101291)（**attempt 1**；`Static checks` + 5 个构建 job + `Release candidate bundle (unsigned)` 全部 success）
- 签名/公证：**未执行**（Q-16 证书未配置）；`signature.status = "unsigned-candidate"`、`signed=false`、`notarized=false`、`publishReady=false`
- 人工批准：**未批准**（`approval.status = "pending"`；`releaseBlockers = ["signing-notarization-pending", "human-approval-pending"]`）
- 维护者决定（2026-12-24）：**暂时保持内部未签名候选**，不申请签名/公证、不对外正式发布/分发；本记录与候选包（CI artifact `release-candidate-0.1.0`，run 51524101291）作为内部候选基线冻结；Q-16/Q-18/Q-20 等仍待确认。转为正式发布前按 `docs/SOLO_DEVELOPER_GUIDE.md`、`docs/RELEASE_CHECKLIST.md` 重新构建、签名/公证、验收与批准。

> **C11 更新（2026-12-25）**：新增默认 root、保存密码到系统钥匙串、创建/新建/复制子标签自动 SSH 连接与复制快捷键（⌘D / Ctrl+Shift+D）；本地测试包已更新为 C11 构建（7,122,813 bytes，SHA-256 `450b644c…`）；命令总数 48。CI 候选需由 C11 提交重新构建/归档。

> **C10 更新（2026-12-25）**：子标签默认命名改为“标签1/标签2…”并新增 SFTP 拖拽上传；内部测试包已更新为 C10 构建（7,071,074 bytes，SHA-256 `67740cc5…`）。CI：C9（`48c48c0`，run 51710963127 attempt 1）**已全绿**并产出新 UI 候选 artifact `release-candidate-0.1.0`（36,086,916 bytes，含三栏 UI；未含 C10 拖拽/标签命名）；C10（`4bb479b`）CI 重建中，完成后再归档 C10 候选记录。

> **C8 更新（2026-12-25）**：三栏 SSH 工作台 UI 重构后，C4 候选的界面已过时；新 UI 由 C8 的 CI run 重新构建候选包（见 `docs/BUILD_BASELINE.md` §12 与最终汇报）；本文件 C4 产物表仅作历史记录，内部测试请使用最新构建（`~/Desktop/AI/auronex-0.1.0-test/` 或 C8 CI artifact）。

> **⚠️ C4 候选（`66b77d1`，run 51524101291）已作废（2026-12-24 手动测试发现）**：真实应用启动后所有 IPC 被 Tauri v2 ACL 拒绝（`startup_status not allowed. Command not found`），界面显示“核心启动失败”，**无法使用**。根因：`src-tauri/build.rs` 的 `AppManifest::commands` 只声明了 `app_version`，`capabilities/minimal.json` 为 `permissions: []`；此前验证仅检查进程启动/正常退出，未验证 IPC/UI。修复提交 C7 已补齐 42 个命令的 ACL 授权与 `core:event:default`，并用临时探针验证全部命令可用；**本文件的提交/run/产物表将在 C7 的 CI run 完成后更新为修复后的候选**；C4 安装包不要再使用。
- 归档提交：本文件、`release/0.1.0/candidate/{release-metadata.json,SHA256SUMS,test-report.json}` 由候选 CI run 完成后的 docs-only 提交归档（候选产物绑定源码提交 `66b77d1` 与其 CI run 51524101291）；安装包二进制不提交仓库（避免大二进制入库），以 CI artifact `release-candidate-0.1.0`（zip 35,734,029 bytes，SHA-256 `6c05dcd629447712818e754eafff6d4bcb8598dc587e248ea3cd20333d4c1022`）与 `SHA256SUMS` 为准，保留期遵循 GitHub Actions artifact 策略。
- 候选变更历史：
  - `642eac2`（C1，run 51488136584）：首个候选；经独立 verifier 复验（PASS-WITH-ISSUES）后进入整改。
  - `67c116c`（C2，run 51497742951）：C1 候选记录归档（docs-only）。
  - `3b9422b`（C3，run 51511263659）：复验整改（校验脚本加固、CI `--locked`/expected 绑定、关于页错误状态、文档）；C1 候选用加固脚本复验 PASS 21 checks。
  - `66b77d1`（C4，run 51524101291）：**当前候选**——补齐主机新建/编辑/复制/删除 UI、帮助主题、README 使用说明与 `docs/SOLO_DEVELOPER_GUIDE.md`；重新构建/复验/冒烟。
  - C5（docs-only）：归档本记录与 C4 候选元数据/哈希。
  > C1 候选（`642eac2`）不含主机 CRUD 界面，已被 C4 取代；C4 之前的包大小/哈希不再作为当前候选值（历史见 BUILD_BASELINE §9.2 注）。

## 1. 自动门禁与证据

| 检查 | 结果 | 证据 |
| --- | --- | --- |
| 静态检查（fmt / clippy / frontend build） | 通过 | CI static job；本机复跑 exit 0（`cargo clippy --locked`、`pnpm build` JS 456.29 kB / gzip 121.57 kB、CSS 35.87 kB / gzip 8.43 kB） |
| Rust 单元测试 | **420 passed / 0 failed / 1 ignored** | `cargo test --locked --manifest-path src-tauri/Cargo.toml`（ignored 为既有 Keychain 交互测试） |
| 前端单测 | **358 passed / 13 文件** | `pnpm test`（`updateCheck` 158、`hostForm` 16、`helpContent` 31、`stage9Ui` 28、`findEngine` 22、`theme` 19、`terminalTabs` 16、`terminalInput` 15、`outputGuard` 15、`clipboardPolicy` 14、`findUI` 11、`security_config` 9、`hostList` 4） |
| 脚本单测 | **256 passed** | `python3 -m unittest discover -s scripts/tests`（包体门禁 9 + 许可证/SBOM 79 + 发布元数据 91 + 测试报告 77） |
| 测试报告 | `allPassed=true`；passed 1034 / failed 0 / ignored 1 / total 1035；`failedCases=0`；`ci={runId:51524101291, runAttempt:1, workflow:"CI"}` | `scripts/run_test_report.py` → `test-report.json`（CI static 生成、release-candidate 归档） |
| 许可证审计 | allowed 582 / review 55 / **blocked 0** / unknown 0 | `release/0.1.0/license-audit.json`（SHA-256 `20542321…`）；`scripts/check_licenses.py` 独立重解析通过；`docs/LICENSE_AUDIT.md` v2 |
| SBOM | CycloneDX 1.5；**637** 组件（Rust 536 + npm 101）；703,422 bytes | `release/0.1.0/sbom.cdx.json`（SHA-256 `bbcc9205…`，与候选内逐字节一致）；`--check` 与缓存/锁文件同步 |
| 第三方通知 | 1,233,708 bytes（`c2addc94…`）；320 份唯一许可/版权文本；覆盖 568/637（89.2%）；缺口 69（Rust 42 + npm 27，均为上游发布包未附 LICENSE 文件，已列清单） | `THIRD-PARTY-NOTICES.md`（与候选内同哈希）；应用内"关于 → 查看第三方通知"；随候选包提供 |
| 构建矩阵 | 5 个产物（macOS aarch64/x86_64、Windows MSVC、Linux DEB/RPM） | CI build jobs（run 51524101291 attempt 1 全部一次 success） |
| 包体门禁 | 5 个产物逐包 ≤ 50,000,000 bytes（十进制 MB，Q-07 候选） | CI `check_package_size.py` + `release-metadata.json` `sizeGate=pass` |
| 产物一致性 | 加固后的 `verify_release.py --allow-unsigned --expected-commit 66b77d1e… --expected-run-id 51524101291 --expected-run-attempt 1` → **PASS（21 checks）**；严格模式（无 `--allow-unsigned`）按预期 FAIL 4 项（未签名/`candidate!=false`/未批准/blockers 非空） | CI release-candidate job（PASS）；本机对下载候选包复验（PASS/预期 FAIL） |
| 候选包 | CI artifact `release-candidate-0.1.0`：35,734,029 bytes zip，解压 12 个文件（5 安装包 + 5 支撑 + `release-metadata.json` + `SHA256SUMS`） | CI run 51524101291；本机下载复验 |

## 2. 候选产物清单（CI run 51524101291 attempt 1 实测）

| 文件 | 包型 | 平台/架构 | 大小（bytes） | SHA-256 | 门禁 | 签名状态 |
| --- | --- | --- | --- | --- | --- | --- |
| `Auronex Remote Access Studio_0.1.0_aarch64.dmg` | DMG | macOS aarch64 | **6,270,420** | `deaf22f2731d0df3b15b2397b4e7ac629ea75552ea50143b6cbffa560cf7e04d` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_x64.dmg` | DMG | macOS x86_64 | **6,694,033** | `966470a1cc662e9400bcad04cdba7cc189a57b487012cb73aa3868982b512140` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_x64_en-US.msi` | MSI | Windows x86_64 | **6,868,992** | `33b0ccba6bb42b13c72314d2e58cfc398f98b3087d801563aafdf7076c19ea49` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_amd64.deb` | DEB | Linux x86_64 | **8,023,622** | `19d69c962d9d0f1622f7923330001085689379d5f8ac6e04a589679cc2bf21c8` | pass | unsigned-candidate |
| `Auronex Remote Access Studio-0.1.0-1.x86_64.rpm` | RPM | Linux x86_64 | **8,029,639** | `207e18336906d9c3904f553e84e43185436e22645f74d802695e0e06f11bbb1e` | pass | unsigned-candidate |

- 5 个产物合计 **35,886,706 bytes**；全部 ≤ 50,000,000 bytes（最大 RPM 8,029,639，占限额 16.1%）；`release-metadata.json` `sizeGate=pass`。
- 支撑文件（`release-metadata.json` 与 `SHA256SUMS` 记录哈希）：`sbom.cdx.json`（703,422 / `bbcc9205d08719c75340822a12cf39e733a0055f02ab8a5b2597e6e3ed596d48`）、`license-audit.json`（32,832 / `20542321c4c801d91fe9edac9959b3b7da5932261294394d6a40ad842abf8787`）、`THIRD-PARTY-NOTICES.md`（1,233,708 / `c2addc94136a8ce2d7187881fe91edc9c03b535b1310b8e8f435cba2d2a7e5ba`）、`release-notes.md`（7,209 / `01a6550784785bcde548619d0ab62dcee9561bdcc0442df2b9ddee925eca85a0`）、`test-report.json`（1,407 / `2bf5f78c106f481e102dfda5ef13f3309c618b93911157981b9e895d901051fd`）。
- 仓库归档：`release/0.1.0/candidate/{release-metadata.json,SHA256SUMS,test-report.json}` 与候选内文件逐字节一致；`release/0.1.0/{sbom.cdx.json,license-audit.json}` 已同步为候选内副本（`bbcc9205…`/`20542321…`）；`THIRD-PARTY-NOTICES.md` 与 `docs/RELEASE_NOTES_0.1.0.md` 与候选支撑文件同哈希。完整哈希见 `release/0.1.0/candidate/SHA256SUMS`。

本机对下载候选包（CI artifact `release-candidate-0.1.0`，zip 35,734,029 bytes，解压 12 个文件）的独立复验：
- `python3 scripts/verify_release.py --release-dir /tmp/c4-candidate --allow-unsigned --expected-commit 66b77d1ef89ce9487cbfda95192e91627b42da4f --expected-run-id 51524101291 --expected-run-attempt 1` → **exit 0，PASS（21 checks）**；
- `python3 scripts/verify_release.py --release-dir /tmp/c4-candidate`（严格模式）→ **exit 1，4 项 FAIL**（`signature.status` 非 signed-notarized、`candidate` 非 false、`approval.status` 非 approved、`releaseBlockers` 非空），符合候选预期；
- `release-metadata.json`：version 0.1.0、candidate true、`source.commit=66b77d1e…`、`runId=51524101291`、`runAttempt=1`、`sizeGate=pass`、`testReportAllPassed=true`、`licenseAuditBlocked=0`、`publishReady=false`、`releaseBlockers=["signing-notarization-pending","human-approval-pending"]`；`test-report.json` 的 `commit/version` 与元数据一致，含 `ci` 字段。

### 2.1 macOS aarch64 DMG 挂载与启动冒烟（本机 arm64 macOS 实机，C4 候选）

- `hdiutil attach` 挂载 `Auronex Remote Access Studio_0.1.0_aarch64.dmg`：卷内含 `.app` 与 `Applications` 链接；`Contents/MacOS/auronex-remote-access-studio` 为 **Mach-O 64-bit arm64**；`CFBundleShortVersionString=0.1.0`、`CFBundleIdentifier=studio.auronex.remote-access`。
- 将 `.app` 复制到临时目录，以隔离的 `HOME=/tmp/...` 启动：`logs/auronex.log` 记录 `category=app result=started error_code=ok`，数据目录创建数据库/日志/`backups/`/`runtime.marker`（文件路径在临时 HOME 内，未触碰真实用户数据目录）。
- 通过 `osascript -e 'tell application id "studio.auronex.remote-access" to quit'` 正常退出：日志记录 `category=app result=exit error_code=ok`，`runtime.marker` 被清除。
- 未执行：安装到 `/Applications`、从启动台启动、核心 SSH/终端/SFTP 与新增主机表单的真实 GUI 点击回归、卸载与数据保留、截图/窗口内容人工验收（System Events 辅助访问未授权，无法枚举窗口名）。
- C1 候选（run 51488136584）也做过同项冒烟；C4 重新构建后复测通过。

## 3. 未执行/未验证项（不得视为已通过）

- 真实 GUI 人工验收：窗口内容/交互、主机表单点击、异常退出恢复、DB 损坏恢复、更新检查（真实网络/TLS/200/404）、剪贴板、系统浏览器、屏幕阅读器/缩放。
- Windows/Linux 实机安装、启动、核心回归与卸载；macOS 安装到 `/Applications`、核心回归与卸载（候选阶段仅完成 DMG 挂载、启动与正常退出冒烟，见 §2.1）。
- 签名/公证（Q-16）与签名后哈希重算/复验；真实签名校验（current strict mode 仅字段/一致性门禁，见 ADR-010）。
- 三平台人工验收与人工批准（Q-20）；上一稳定版/回退说明（首次发布，阶段 11）。
- 真实失败套件的 `failedCases` 提取（仅格式样例单测覆盖；CI 全绿时为空）。
- SSH config 导入/导出 UI、主机分组/profile UI、测试连接、SFTP 覆盖确认（RT-10-23）等既有缺口（见 README“当前限制与已知缺口”）。

## 4. 阻断正式发布的项

1. **签名/公证**：Q-16 未提供证书/CI Secrets；候选为 `unsigned-candidate`；`verify_release.py` 严格模式阻断。个人开发者办理步骤/费用/Secrets 见 [SOLO_DEVELOPER_GUIDE.md](SOLO_DEVELOPER_GUIDE.md) §2。
2. **应用自身许可证与版权声明（Q-18）**：仓库无根 `LICENSE`；关于页/通知如实标注"待确认"；需确认许可证文本、版权归属/年份并补 `LICENSE`、`Cargo.toml`/`package.json` license 字段（见 [SOLO_DEVELOPER_GUIDE.md](SOLO_DEVELOPER_GUIDE.md) §1）。
3. **三平台安装包级验收与人工批准**：见 `docs/RELEASE_CHECKLIST.md`（均未执行/未批准）。
4. **法律/格式确认**：Q-05 许可证政策与 55 项复核的消费侧选择；Q-15 SBOM 格式/归档位置确认；Q-07 十进制 MB 确认。
5. **上一稳定版/回退说明**：本次为 0.1.0 首次发布，无上一稳定版；回退说明与保留策略属阶段 11。

## 5. 结论

- **候选发布 0.1.0**（`66b77d1`，run 51524101291）：自动门禁（构建、包体、SBOM、许可证审计、第三方通知、测试报告、哈希/元数据、加固后的候选校验）已具备；本机已完成候选包复验与 macOS aarch64 DMG 挂载/启动/正常退出冒烟；可作为内部候选验收对象。README 使用说明覆盖的主机新增/编辑/复制/删除、终端、SFTP、备份恢复等流程在此候选包中可用（既有缺口如分组/导入导出/覆盖确认仍见 README）。
- **正式发布**：**不具备条件**。上述阻断项全部关闭前不得发布或宣称稳定版。

## 6. 独立复验、整改与最终候选（C3/C4）

- 独立 verifier 对 `642eac2`/`67c116c` 的复验结论为 **PASS-WITH-ISSUES（无高危）**：独立复算 artifact zip SHA-256 与 GitHub digest 一致、`SHA256SUMS` 10/10、归档三文件与 artifact 逐字节一致、5 包大小/SHA-256 与文档一致、候选包无 `/Users/` 与秘密、DMG 挂载/隔离 HOME 启动/退出由其本机复现、`67c116c` 的 CI run 51497742951 全绿；不阻断阶段 10 候选。
- 复验中危项：(1) 严格模式是字段/一致性门禁而非密码学签名验证，`release-metadata.json` 未纳入 `SHA256SUMS`，手改 metadata 可绕过字段门禁；(2) 跨文件版本/commit/run 绑定不足、`approvedAt` 非必填、`candidate` 恒 true。低危项：CI cargo 未 `--locked`、`LICENSE_AUDIT` 本地命中口径、仓库 SBOM/审计与候选时间戳差异、关于页错误提示位置、release notes 首次发布说明等。
- C3 整改（`3b9422b`）：`generate_release_metadata.py`/`verify_release.py`/`release_common.py` 增加 commit 7–40 位小写 hex、runId/runAttempt 正整数、`candidate` 语义（unsigned→true、signed→false）、unsigned+approved 拒绝、`approved` 必须非空 approver + 合法非空 `approvedAt`、跨文件 version/commit 绑定、`--expected-commit/--expected-run-id/--expected-run-attempt` CI 绑定、`releaseBlockers` 精确匹配；`run_test_report.py` 使用 `cargo test --locked` 并写可选 `ci` 字段；CI static clippy `--locked`、release-candidate 传 expected 参数；关于页通知错误状态移入 `#help-notices-status`；仓库 SBOM/审计与候选同步；文档明确**严格模式仅为字段门禁**，正式发布前必须真实签名/公证、阶段 11 增加真实签名校验并对 metadata/审批做受控绑定（ADR-010、BUILD_BASELINE §9.5）。
- C3 的 `3b9422b` CI run 51511263659（attempt 1）全绿；C1 候选用加固脚本复验 `--allow-unsigned --expected-*` PASS 21 checks、严格模式 FAIL 4 项。
- C4（`66b77d1`）在 C3 基础上补齐主机管理 UI 与 README/个人开发者指南；C4 CI run 51524101291（attempt 1）全绿；本记录即 C4 候选的复验结果（§1–§2）。
- 仍未做第三轮独立 verifier 复验；C4 的验证由本地全量门禁、e2e、候选下载复验、DMG 冒烟与 CI 证据覆盖。正式发布（阶段 11）必须从最终签名提交重新构建、签名/公证、重算哈希并重新复验，不得直接沿用本候选包作为正式发布物。
