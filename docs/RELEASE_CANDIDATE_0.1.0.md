# 候选发布记录：0.1.0（未签名、未公证、未批准）

- 状态：**候选发布（candidate）**，不是正式稳定版，不得对外发布。
- 产品：Auronex Remote Access Studio 0.1.0
- 平台/包型：macOS aarch64 DMG、macOS x86_64 DMG、Windows x86_64 MSI、Linux x86_64 DEB、Linux x86_64 RPM
- 源码提交：**`642eac2`**（`feat(stage10): release supply chain — SBOM, license audit, third-party notices, candidate metadata/verification and CI release job`）
- CI run：[**51488136584**](https://github.com/Wylnexus/auronex-remote-access-studio/actions/runs/51488136584)（attempt 3；`Static checks` + 5 个构建 job + `Release candidate bundle (unsigned)` 全部 success）
  - 说明：attempt 1/2 中 `macos-latest`（arm64）job 因 GitHub 托管 arm64 runner 排队 15 分钟无步骤被取消，`release-candidate` 随之 skipped；attempt 3 获得 runner 后 aarch64 构建成功，`release-candidate` 同次重跑成功。属 runner 基础设施问题，非代码/脚本失败；同次 run 的 static、Linux、Windows、macOS x64 均一次通过。
- 签名/公证：**未执行**（Q-16 证书未配置）；`signature.status = "unsigned-candidate"`、`signed=false`、`notarized=false`、`publishReady=false`
- 人工批准：**未批准**（`approval.status = "pending"`；`releaseBlockers = ["signing-notarization-pending", "human-approval-pending"]`）
- 归档提交：本文件、`release/0.1.0/candidate/{release-metadata.json,SHA256SUMS,test-report.json}` 由候选 CI run 完成后的 docs-only 提交归档（候选产物仍绑定源码提交 `642eac2` 与其 CI run 51488136584）；安装包二进制不提交仓库（避免大二进制入库），以 CI artifact `release-candidate-0.1.0` 与 `SHA256SUMS` 为准，保留期遵循 GitHub Actions artifact 策略。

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
| 构建矩阵 | 5 个产物（macOS aarch64/x86_64、Windows MSVC、Linux DEB/RPM） | CI build jobs（run 51488136584 attempt 3 全部 success） |
| 包体门禁 | 5 个产物逐包 ≤ 50,000,000 bytes（十进制 MB，Q-07 候选） | CI `check_package_size.py` + `release-metadata.json` `sizeGate=pass` |
| 产物一致性 | `verify_release.py --allow-unsigned` **PASS（18 项检查）**；严格模式（无 `--allow-unsigned`）按预期 FAIL（3 项：未签名/未批准/blockers 非空） | CI release-candidate job（PASS）；本机对下载候选包复验（PASS/预期 FAIL） |
| 候选包 | 12 个文件：5 安装包 + `sbom.cdx.json` + `license-audit.json` + `THIRD-PARTY-NOTICES.md` + `release-notes.md` + `test-report.json` + `release-metadata.json` + `SHA256SUMS` | CI artifact `release-candidate-0.1.0` |

## 2. 候选产物清单（CI run 51488136584 attempt 3 实测）

| 文件 | 包型 | 平台/架构 | 大小（bytes） | SHA-256 | 门禁 | 签名状态 |
| --- | --- | --- | --- | --- | --- | --- |
| `Auronex Remote Access Studio_0.1.0_aarch64.dmg` | DMG | macOS aarch64 | **6,268,663** | `ff80c89d367303ded320de4f7a9504cfb75c6fe1f8b65d5af9a34437b5cd6b41` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_x64.dmg` | DMG | macOS x86_64 | **6,692,052** | `d3900b475c7979c27dfb0b4a852ead0c37f74867c12646872dd04e5faf359d11` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_x64_en-US.msi` | MSI | Windows x86_64 | **6,868,992** | `7d46eda97ccb75c7a983e3f65efcb6f92974bcf9617012a44d5a82d0e93cce25` | pass | unsigned-candidate |
| `Auronex Remote Access Studio_0.1.0_amd64.deb` | DEB | Linux x86_64 | **8,023,198** | `695d8692204192190b9cbaace3151f1a5009d0a552e0d6e1ac57f35e0213f195` | pass | unsigned-candidate |
| `Auronex Remote Access Studio-0.1.0-1.x86_64.rpm` | RPM | Linux x86_64 | **8,028,712** | `c40dbe272d03f77f8094172beafdecbb71650a1afd7b55542f7ad6ef0f8c8213` | pass | unsigned-candidate |

- 5 个产物合计 35,881,617 bytes；全部 ≤ 50,000,000 bytes（最大 RPM 8,028,712，占限额 16.1%）；`release-metadata.json` `sizeGate=pass`。
- 支撑文件（`release-metadata.json` 与 `SHA256SUMS` 记录哈希）：`sbom.cdx.json`（703,422 / `cb004d27…`）、`license-audit.json`（32,832 / `992bf6c3…`）、`THIRD-PARTY-NOTICES.md`（1,233,708 / `c2addc94…`）、`release-notes.md`（7,209 / `01a65507…`）、`test-report.json`（1,313 / `1ef294d0…`）。完整哈希见 `release/0.1.0/candidate/SHA256SUMS`。

本机对下载候选包（CI artifact `release-candidate-0.1.0`，35,728,186 bytes zip，解压 12 个文件）的独立复验：
- `python3 scripts/verify_release.py --release-dir /tmp/auronex-candidate --allow-unsigned` → **exit 0，PASS（18 checks）**；
- `python3 scripts/verify_release.py --release-dir /tmp/auronex-candidate`（严格模式）→ **exit 1，3 项 FAIL**（`signature.status` 非 signed-notarized、`approval.status` 非 approved、`releaseBlockers` 非空），符合候选预期；
- `release-metadata.json`：version 0.1.0、candidate true、`source.commit=642eac2…`、`runId=51488136584`、`runAttempt=3`、`sizeGate=pass`、`testReportAllPassed=true`、`licenseAuditBlocked=0`、`publishReady=false`、`releaseBlockers=["signing-notarization-pending","human-approval-pending"]`。

### 2.1 macOS aarch64 DMG 挂载与启动冒烟（本机 arm64 macOS 实机）

- `hdiutil attach` 挂载 `Auronex Remote Access Studio_0.1.0_aarch64.dmg`：卷内含 `.app` 与 `Applications` 链接；`Contents/MacOS/auronex-remote-access-studio` 为 **Mach-O 64-bit arm64**；`CFBundleShortVersionString=0.1.0`、`CFBundleIdentifier=studio.auronex.remote-access`；`du -sh` 应用包约 19 MB。
- 将 `.app` 复制到临时目录，以隔离的 `HOME=/tmp/...` 启动（不触碰真实用户数据目录）：进程存活、`<HOME>/Library/Application Support/studio.auronex.remote-access/` 下创建 `auronex.sqlite`、`logs/auronex.log`（`app started`，0600）、`backups/` 与 `runtime.marker`。
- 通过 `osascript -e 'tell application id "studio.auronex.remote-access" to quit'` 正常退出：日志记录 `app exit error_code=ok`，`runtime.marker` 被清除——验证真实退出路径清除异常退出标记。
- 未执行：安装到 `/Applications`、从启动台启动、核心 SSH/终端/SFTP 回归、卸载与数据保留、截图/窗口内容人工验收（System Events 辅助访问未授权，无法枚举窗口名）。

## 3. 未执行/未验证项（不得视为已通过）

- 真实 GUI 人工验收：窗口内容/交互、异常退出恢复、DB 损坏恢复、更新检查（真实网络/TLS/200/404）、剪贴板、系统浏览器、屏幕阅读器/缩放。
- Windows/Linux 实机安装、启动、核心回归与卸载；macOS 安装到 `/Applications`、核心回归与卸载（候选阶段已完成 DMG 挂载、启动与正常退出冒烟，见 §2.1）。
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
