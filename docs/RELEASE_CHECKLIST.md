# 发布验收清单（阶段 10/11 人工批准用）

- 依据：RELEASE §9/§10、PRD §17、TEST_PLAN §10/§11
- 当前对象：**候选发布 0.1.0（未签名、未公证、未获批）**
- 用法：自动门禁通过后，由项目负责人逐项核对并填写批准记录；任何"未通过/未执行/未知"项均阻断正式发布。
- 个人开发者如何完成 Q-16（已定版：零费用签名/分发）（签名/公证）与 Q-18（已定版：免费专有授权）（应用自身许可证）及 Q-05/Q-07/Q-15/Q-20 的确认：见 [SOLO_DEVELOPER_GUIDE.md](SOLO_DEVELOPER_GUIDE.md)。
- **当前决定（2026-12-24）**：维护者选择**暂时保持内部未签名候选**，不启动正式发布；本清单暂不进入人工批准，Q-16（已定版：零费用签名/分发）/Q-18（已定版：免费专有授权）/Q-20 等保持待确认。恢复正式发布时再逐项执行。
- **UI 版本说明（2026-12-25）**：C8 完成三栏 SSH 工作台 UI 重构；C4 候选界面已过时，新候选由 C8 CI 重建；三栏 UI 的真实 SSH/SFTP 人工回归与屏幕阅读器验收列入发布前人工验收项（见 BUILD_BASELINE §12.3）。
- **候选有效性说明（2026-12-24）**：C4 候选（run 51524101291）因 Tauri v2 ACL 未授权缺陷（真实应用 IPC 全部被拒）已作废；修复提交 C7 后重新构建/验证的候选才可用于手动测试与后续验收（见 BUILD_BASELINE §11）。本清单各项“已验证”结论以修复后候选为准。

- **候选与当前源码差异（C36）**：`release/0.1.0/candidate/` 与 `docs/RELEASE_CANDIDATE_0.1.0.md` 仍对应 C4 `66b77d1`（2026-12-24，已作废）；当前 HEAD 为 C36，尚无对应 CI 候选。正式发布前必须重新运行 CI 候选 job 并归档候选包/哈希/测试报告。

## 1. 自动门禁（由 CI 与 `verify_release.py` 提供证据）

| # | 检查项 | 要求 | 当前证据/状态 |
| --- | --- | --- | --- |
| 1 | 源码提交与版本 | 元数据记录的 commit 与构建 commit 一致；`package.json`/`Cargo.toml`/`tauri.conf.json` 版本一致（0.1.0）；`test-report`/SBOM/审计的 version 与 commit 与元数据一致；CI 以 `--expected-commit/--expected-run-id/--expected-run-attempt` 绑定真实 run | 脚本校验通过（commit 为 7–40 位 hex、runId/runAttempt 正整数、跨文件版本/commit 一致、expected-* 与 CI 环境一致）；候选 run 51524101291（commit `66b77d1`，attempt 1）见 `docs/RELEASE_CANDIDATE_0.1.0.md` |
| 2 | 静态检查与单元测试 | fmt/clippy 通过；Rust / 前端 / 脚本测试全部通过；测试报告 `allPassed=true` | CI static job；Rust 420/0/1、前端 358/13 文件、脚本 256；e2e 1034/0/1（total 1035）；详见 BUILD_BASELINE 阶段 10/§10 |
| 3 | 构建矩阵 | macOS aarch64、macOS x86_64、Windows x86_64、Linux x86_64（DEB/RPM）均有产物 | CI build job 全部 success（run 51524101291 attempt 1 一次通过；详见候选记录） |
| 4 | 包体 50 MB 门禁 | 2×DMG、MSI、DEB、RPM 逐包 ≤ 50,000,000 bytes（十进制 MB，Q-07 候选） | CI + `release-metadata.json` `sizeGate=pass`：DMG aarch64 6,270,420 / x64 6,694,033、MSI 6,868,992、DEB 8,023,622、RPM 8,029,639（均 ≤ 50,000,000；合计 35,886,706） |
| 5 | 产物哈希与一致性 | `SHA256SUMS` 覆盖除 `release-metadata.json` 与 `SHA256SUMS` 自身外的全部文件（5 个安装包 + 5 个支撑文件）；`release-metadata.json` 覆盖 5 个安装包与 5 个支撑文件的哈希；`verify_release.py` 通过（候选加 `--allow-unsigned`） | CI release-candidate job PASS；本机对下载候选包 `--allow-unsigned --expected-*` PASS（**21 checks**）、严格模式按预期 FAIL（4 项）；哈希见 `release/0.1.0/candidate/SHA256SUMS` |
| 6 | 许可证审计 | 0 阻断；复核项逐条给出消费侧选择；Rust + npm 全量 | `release/0.1.0/license-audit.json`（637 组件，allowed 582 / review 55 / blocked 0 / unknown 0）、`docs/LICENSE_AUDIT.md` v2；`check_licenses.py` 独立复核通过 |
| 7 | SBOM | CycloneDX 1.5 JSON，组件=536 Rust 外部 + 101 npm；随版本归档 | `release/0.1.0/sbom.cdx.json`（703,422 B，SHA-256 `bbcc9205…`，与候选内一致）；`--check` 通过 |
| 8 | 第三方通知 | 组件索引 + 上游许可文本/版权行 + 缺口清单；应用内"关于 → 查看第三方通知"可查看；随候选包提供 | `THIRD-PARTY-NOTICES.md` 1,233,708 bytes（320 份文本，覆盖 568/637，缺口 69 均上游未附 LICENSE 文件）；候选包内同文件；应用内入口由 Rust/前端契约测试覆盖（真实 GUI 点击未人工验收） |
| 9 | 签名/公证 | macOS DMG 签名+公证；Windows MSI 签名；Linux SHA-256 | **未通过（未配置证书，Q-16（已定版：零费用签名/分发））**：候选为 `unsigned-candidate`，`verify_release.py` 严格模式阻断。**注意**：阶段 10 的严格模式仅校验字段/哈希/跨文件一致性，不执行真实签名验证、metadata 自身未签名（可被手改绕过，见 ADR-010）；正式发布前必须真实签名/公证、阶段 11 增加真实签名校验，并对 metadata/审批做受控归档或签名 |
| 10 | 人工批准 | `release-metadata.json` `approval.status="approved"`、approver/approvedAt；`publishReady=true` | **未执行（待人工）** |
| 11 | 测试产物与发布产物一致 | 测试报告/元数据绑定的哈希与最终发布文件一致；签名后重算 | 候选阶段已绑定；签名后需重跑 |
| 12 | 上一稳定版与回退说明 | 保留上一稳定版及其校验值；发布说明给出回退方式 | 首次发布无上一稳定版（注明）；后续版本必填 |

## 2. 安装包级验收（RELEASE §7，按平台）

| 平台 | 安装 | 启动/系统 WebView | 核心回归（SSH/终端/查找/剪贴板/SFTP/恢复） | 卸载与数据保留 | 状态 |
| --- | --- | --- | --- | --- | --- |
| macOS DMG | 需在 macOS 实机挂载/安装 | 需在 macOS 实机启动 | 需三平台人工/回归 | 需实机 | **部分**：已本机挂载 aarch64 DMG、核对 arm64 二进制/版本/标识，并在隔离 HOME 下启动 + 正常退出（数据目录/DB/日志/marker 创建、正常退出清除 marker）；未安装到 `/Applications`、未做核心回归/卸载 |
| Windows MSI | 需 Windows 实机 | 需 Windows 实机（WebView2） | 同上 | 需实机 | **未执行** |
| Linux DEB | 需 Debian/Ubuntu 实机 | 需 Linux 实机（WebKitGTK） | 同上 | 需实机 | **未执行** |
| Linux RPM | 需 RHEL/Fedora 实机 | 需 Linux 实机 | 同上 | 需实机 | **未执行** |

## 3. 人工/专项验收

| # | 项目 | 状态 |
| --- | --- | --- |
| 1 | 三平台屏幕阅读器人工验收（RT-14-04） | 未执行 |
| 2 | 三平台核心查找回归、快捷键/焦点/CJK 基准（RT-14-02/03/06） | 未执行（单测/逻辑覆盖已有；三平台基准未做） |
| 3 | 真实 GUI：异常退出恢复、DB 损坏恢复、未完成 SFTP 提示、部分删除提示、更新检查（真实 TLS/200/404）、外部链接确认、剪贴板、系统浏览器 | 未执行 |
| 4 | 更新源候选（Q-06）确认；官方发布页/Release 元数据发布 | 待确认 |
| 5 | 应用自身许可证与版权声明（Q-18（已定版：免费专有授权））、`LICENSE` 文件、第三方通知法律复核（Q-05） | **未完成（阻断正式发布）** |
| 6 | 签名/公证证书与 CI Secrets（Q-16（已定版：零费用签名/分发））；签名后重算哈希与复验 | **未完成（阻断正式发布）** |
| 7 | 上一稳定版/回退说明 | 首次发布，不适用（需在发布说明注明） |

## 4. 当前结论

- **候选发布（0.1.0，最终候选 commit `66b77d1`，CI run 51524101291 attempt 1）**：构建、包体门禁、SBOM、许可证审计、第三方通知、测试报告、哈希元数据与加固后的候选校验已具备；本机已对下载候选包复验（`--allow-unsigned --expected-*` PASS 21 checks）并完成 macOS aarch64 DMG 挂载/启动/正常退出冒烟；主机新建/编辑/复制/删除 UI 与 README 使用说明已包含；可用于内部验收。
- **正式发布**：**未满足**。阻断项：
  1. 签名/公证未完成（Q-16（已定版：零费用签名/分发）；`signature.status=unsigned-candidate`，`verify_release.py` 严格模式阻断）；
  2. 应用自身许可证/版权声明未确认（Q-18（已定版：免费专有授权）；无根 `LICENSE`/`THIRD-PARTY-NOTICES.md` 之外的应用许可声明）；
  3. 三平台安装包级安装/启动/回归/卸载与屏幕阅读器人工验收未执行；
  4. 人工批准未签署（`approval.status=pending`）。
- 上述阻断项关闭前，不得在官方发布页发布或宣称稳定版。

## 5. 批准记录（填写模板）

| 字段 | 值 |
| --- | --- |
| 版本 / 源码提交 | 0.1.0 / `<commit>` |
| CI run / 候选包 SHA-256 | `<run id>` / `<release-metadata.json sha256>` |
| 四包大小与哈希 | 见候选 `release-metadata.json` |
| 签名/公证状态 | `<unsigned-candidate / signed-notarized + 证书指纹 + 公证 ID>` |
| 测试报告 | `<run id / test-report.json sha256>` |
| SBOM / 许可证审计 / 通知 | `<sha256>`；阻断 0；复核项处理记录 |
| 未关闭缺陷 | `<列表或"无">` |
| 批准人 / 时间 | `<姓名> / <ISO 时间>` |
| 发布/回退决定 | `<发布 / 暂缓>`；上一稳定版：`<版本/链接或"无">` |
| 备注 | `<已知限制与例外>` |
