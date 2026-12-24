# 候选发布记录：0.1.0（未签名、未公证、未批准）

- 状态：**候选发布（candidate）**，不是正式稳定版，不得对外发布。
- 产品：Auronex Remote Access Studio 0.1.0
- 平台/包型：macOS aarch64 DMG、macOS x86_64 DMG、Windows x86_64 MSI、Linux x86_64 DEB、Linux x86_64 RPM
- 源码提交：`<候选提交 C1，CI 运行后回填>`
- CI run：`<run id / attempt，CI 运行后回填>`
- 签名/公证：**未执行**（Q-16 证书未配置）；`signature.status = "unsigned-candidate"`、`signed=false`、`notarized=false`、`publishReady=false`
- 人工批准：**未批准**（`approval.status = "pending"`；`releaseBlockers = ["signing-notarization-pending", "human-approval-pending"]`）
- 归档提交：本文件与元数据在候选 CI run 完成后由后续 docs-only 提交归档（候选产物仍绑定源码提交 C1 与其 CI run）。

## 1. 自动门禁与证据

| 检查 | 结果 | 证据 |
| --- | --- | --- |
| 静态检查（fmt / clippy / frontend build） | 通过 | `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`pnpm build`（CI static job；本机复跑 exit 0） |
| Rust 单元测试 | **420 passed / 0 failed / 1 ignored** | `cargo test --manifest-path src-tauri/Cargo.toml`（ignored 为既有 Keychain 交互测试） |
| 前端单测 | **341 passed / 12 文件** | `pnpm test`（`updateCheck` 158、`helpContent` 30、`stage9Ui` 28、`theme` 19、`clipboardPolicy` 14、`security_config` 9 等） |
| 脚本单测 | **237 passed** | `python3 -m unittest discover -s scripts/tests`（包体门禁 9 + 许可证/SBOM 79 + 发布元数据 78 + 测试报告 71） |
| 测试报告 | `allPassed=true`；passed 998 / failed 0 / ignored 1 / total 999（三套件） | `scripts/run_test_report.py` → `test-report.json`（CI static 生成、release-candidate 归档） |
| 许可证审计 | allowed 582 / review 55 / **blocked 0** / unknown 0 | `release/0.1.0/license-audit.json`；`scripts/check_licenses.py` 独立重解析通过；`docs/LICENSE_AUDIT.md` v2 |
| SBOM | CycloneDX 1.5；**637** 组件（Rust 536 + npm 101）；703,422 bytes | `release/0.1.0/sbom.cdx.json`；`--check` 与缓存/锁文件同步 |
| 第三方通知 | 1,233,708 bytes；320 份唯一许可/版权文本；覆盖 568/637（89.2%）；缺口 69（Rust 42 + npm 27，均为上游发布包未附 LICENSE 文件，已列清单） | `THIRD-PARTY-NOTICES.md`；应用内"关于 → 查看第三方通知"；随候选包提供 |
| 构建矩阵 | 5 个产物（macOS aarch64/x86_64、Windows MSVC、Linux DEB/RPM） | CI build jobs；候选 run 记录 |
| 包体门禁 | 5 个产物逐包 ≤ 50,000,000 bytes（十进制 MB，Q-07 候选） | CI `check_package_size.py` + `release-metadata.json` `sizeGate=pass` |
| 产物一致性 | `verify_release.py --allow-unsigned` 通过（18 项检查）；`SHA256SUMS` 覆盖 10 个文件（5 产物 + 5 支撑） | CI release-candidate job；本机对下载候选包复验 |
| 候选包 | 12 个文件：5 安装包 + `sbom.cdx.json` + `license-audit.json` + `THIRD-PARTY-NOTICES.md` + `release-notes.md` + `test-report.json` + `release-metadata.json` + `SHA256SUMS` | CI artifact `release-candidate-0.1.0` |

## 2. 候选产物清单（CI 运行后回填实际字节数/SHA-256）

| 文件 | 包型 | 平台/架构 | 大小（bytes） | SHA-256 | 门禁 | 签名状态 |
| --- | --- | --- | --- | --- | --- | --- |
| `<待回填>` | DMG | macOS aarch64 | `<待回填>` | `<待回填>` | pass | unsigned-candidate |
| `<待回填>` | DMG | macOS x86_64 | `<待回填>` | `<待回填>` | pass | unsigned-candidate |
| `<待回填>` | MSI | Windows x86_64 | `<待回填>` | `<待回填>` | pass | unsigned-candidate |
| `<待回填>` | DEB | Linux x86_64 | `<待回填>` | `<待回填>` | pass | unsigned-candidate |
| `<待回填>` | RPM | Linux x86_64 | `<待回填>` | `<待回填>` | pass | unsigned-candidate |

支撑文件（`release-metadata.json` 与 `SHA256SUMS` 中记录哈希）：`sbom.cdx.json`、`license-audit.json`、`THIRD-PARTY-NOTICES.md`、`release-notes.md`、`test-report.json`。

本机对下载候选包的独立复验（CI 完成后回填）：`verify_release.py --release-dir <候选包目录> --allow-unsigned` → `<待回填>`；严格模式（无 `--allow-unsigned`）按预期被签名/审批门禁阻断 → `<待回填>`。

## 3. 未执行/未验证项（不得视为已通过）

- 真实 GUI 人工验收：异常退出恢复、DB 损坏恢复、更新检查（真实网络/TLS/200/404）、剪贴板、系统浏览器、屏幕阅读器/缩放。
- Windows/Linux 实机安装、启动、核心回归与卸载；macOS 安装/启动/卸载回归（候选阶段仅做 DMG 挂载/结构检查，见 BUILD_BASELINE 阶段 10）。
- 签名/公证（Q-16）与签名后哈希重算/复验。
- 三平台人工验收与人工批准（Q-20）；上一稳定版/回退说明（首次发布，阶段 11）。
- 真实失败套件的 `failedCases` 提取（仅格式样例单测覆盖；CI 全绿时为空）。

## 4. 阻断正式发布的项

1. **签名/公证**：Q-16 未提供证书/CI Secrets；候选为 `unsigned-candidate`；`verify_release.py` 严格模式阻断。
2. **应用自身许可证与版权声明（Q-18）**：仓库无根 `LICENSE`；关于页/通知如实标注"待确认"；需确认许可证文本、版权归属/年份并补 `LICENSE`、`Cargo.toml`/`package.json` license 字段。
3. **三平台安装包级验收与人工批准**：见 `docs/RELEASE_CHECKLIST.md`（均未执行/未批准）。
4. **法律/格式确认**：Q-05 许可证政策与 55 项复核的消费侧选择；Q-15 SBOM 格式/归档位置确认。

## 5. 结论

- **候选发布 0.1.0**：自动门禁（构建、包体、SBOM、许可证审计、第三方通知、测试报告、哈希/元数据、候选校验）已具备，可作为内部候选验收对象。
- **正式发布**：**不具备条件**。上述阻断项全部关闭前不得发布或宣称稳定版。
