# 依赖许可证审计（v2.0，阶段 10 发布门禁）

- 版本：**2.1**（2026-12-25：应用自身许可证定版为 Auronex Proprietary License（免费专有授权，Copyright (c) 2026 Wylnexus，见根 `LICENSE`）；第三方审计口径不变。取代 2026-12-21 的 v1「527 包初步审计」；旧版内容保留于 §6 与 §11 变更记录）
- 审计日期：2026-12-24
- 审计对象：
  - `src-tauri/Cargo.lock`：**537** 个 `[[package]]`（应用自身 `auronex-remote-access-studio` 1 个 + 外部 crates.io 依赖 **536** 个）
  - `pnpm-lock.yaml`（lockfileVersion 9.0）：**101** 个包（runtime 3 / build 98）
  - 合计外部组件：**637** 个（应用自身放在 SBOM `metadata.component`，不计入组件清单）
- 配套产物（均已落盘并随版本提交）：
  - `release/0.1.0/sbom.cdx.json`：CycloneDX 1.5 JSON SBOM，637 个组件，703,422 bytes
  - `release/0.1.0/license-audit.json`：机器可读许可证审计，32,832 bytes
  - `THIRD-PARTY-NOTICES.md`：第三方许可证/版权通知，1,233,708 bytes（目标 ≤ 2 MB）
  - `scripts/data/`：离线可复现缓存（`cargo-inventory.json` 171,422 B、`npm-inventory.json` 33,186 B、`license-texts.json` 1,305,909 B、`locks.json` 601 B，合计 1,511,118 B）
- 生成与校验（离线只依赖 Python 标准库；`--refresh` 才联网且需要本机 PyYAML）：
  - 生成：`python3 scripts/generate_sbom.py`、`python3 scripts/generate_notices.py`
  - 独立复核：`python3 scripts/check_licenses.py`（不信任审计文件，从 SBOM 重新解析 SPDX 表达式并应用同一集中策略，再与审计交叉校验）
  - 漂移门禁：`python3 scripts/generate_sbom.py --check`、`python3 scripts/check_licenses.py`、`python3 scripts/generate_notices.py --check`（已接入 `.github/workflows/ci.yml` 的 `static` job）
  - 缓存刷新（维护者联网）：`python3 scripts/generate_sbom.py --refresh`（crates.io 请求带 `User-Agent: auronex-remote-access-studio/0.1.0 (release audit)`；失败重试 2 次、间隔 ≥1s）
- 性质：基于**候选政策**（`docs/ADR/ADR-009-sbom-license-policy.md`，Q-05/Q-15 待确认）的自动化审计；不构成法律意见，不替代 Q-05 的人工/法律确认。

## 1. 结论

| 指标 | 结果 |
| --- | --- |
| 外部组件总数 | **637**（Rust 536 + npm 101） |
| 允许（allowed） | **582**（Rust 494 + npm 88） |
| 待人工复核（review，不阻断） | **55**（Rust 42 + npm 13） |
| 阻断（blocked） | **0** |
| 未知/无法确认（unknown） | **0** |
| 许可证文本覆盖 | 320 份唯一文本；**568/637** 组件已收录上游原文（89.2%） |
| 文本缺口 | **69** 个组件（Rust 42 + npm 27），全部为上游发布包未随附 LICENSE/COPYING/NOTICE 文件；已如实列入通知 §4，未编造文本 |
| 阻断发布项 | **0**（发布门禁通过；但正式发布仍受 Q-18 应用自身许可证、Q-05 法律确认等遗留项约束） |

- Rust 外部 536 个包全部取得 crates.io 元数据与许可证声明（100% 覆盖）；npm 101 个包全部取得本地 `package.json` 或 npm registry 元数据。
- 所有 536 个 Rust 包的许可证均落在允许清单或其 OR 可选分支内（无 GPL/AGPL/SSPL 等强 copyleft 作为必选分支，无未知令牌）；npm 以 MIT / Apache-2.0 / Apache-2.0 OR MIT / MPL-2.0 / ISC / BSD-3-Clause 为主。
- **55 个复核项不阻断发布**，但需按 §5 的消费侧选择建议在 Q-05 中确认；其中 MPL-2.0（18 个：Rust 5 + npm 13）需保留版权与许可证声明，LGPL 可选分支（`r-efi` 2 个）不采用 LGPL 分支，`WITH LLVM-exception`（6 个）保留例外声明。

## 2. 审计范围与方法

### 2.1 数据来源

- **Rust / crates.io**
  - 优先读取本机 cargo registry 已解包的 `~/.cargo/registry/src/*/<name>-<version>/Cargo.toml`（`license`、`repository`、`homepage`）与许可证文件；当前 **429** 个外部包命中本地 registry（其中 405 个取得上游许可文本，24 个上游发布包未随附 LICENSE 文件，见 §8）。
  - 其余 **107** 个本地缺失包（多为 Linux/Windows-only 平台依赖）通过 `https://crates.io/api/v1/crates/<name>/<version>` 获取元数据（带 User-Agent），并下载 `https://static.crates.io/crates/<name>/<name>-<version>.crate` 提取 `LICENSE*`/`LICENCE*`/`COPYING*`/`NOTICE*`/`COPYRIGHT*`（含非测试/示例目录的嵌套许可证文件）；其中 89 个取得许可文本，18 个上游 tarball 未附 LICENSE 文件（见 §8）。
  - 校验和取自 `Cargo.lock` 的 `checksum`（SHA-256 hex），写入 SBOM 的 `hashes`；缓存中与锁文件逐包核对。
- **npm / pnpm-lock**
  - 优先读取 `node_modules/.pnpm` 已安装的 47 个唯一包（`package.json` 的 `license`/`repository` 与包根目录许可证文件）。
  - 其余 54 个包（平台二进制包、未安装的可选依赖等）通过 `https://registry.npmjs.org/<name>/<version>` 获取元数据；仅接受 `https://registry.npmjs.org/` 域下的 tarball URL（否则回退到规范 URL），下载 `.tgz` 提取包根目录 `LICENSE*`/`LICENCE*`/`COPYING*`/`NOTICE*`。实际下载/检查了 57 个 tarball（54 个缺失包 + 3 个本地无许可证文件的包）。
  - 校验和取自 `pnpm-lock.yaml` 的 `resolution.integrity`（SRI `sha512-...`，base64 解码为 hex 写入 SBOM 的 `SHA-512`）。
  - `scope` 用 importer 依赖图计算：从 `importers['.'].dependencies` 可达 = `runtime`，仅从 `devDependencies` 可达 = `build`。当前 runtime 3 个（`@tauri-apps/api`、`@xterm/addon-fit`、`@xterm/xterm`），build 98 个；无“无法判定”的包（`unreachableKeys: []`）。
- **许可证文本**
  - 按规范化文本（统一换行/行尾空白/BOM/首尾空行，不改动措辞与版权行）的 SHA-256 去重；`license-texts.json` 保存 `texts`（文本及来源文件名）、`components`（组件→文本 ID）与 `gaps`（缺口原因）。文本来源仅标记 `cargo-local-registry` / `crate-tarball` / `node_modules` / `npm-tarball` / `none`，不记录本机绝对路径。
- **缓存与离线复现**
  - `scripts/data/` 为确定性 JSON（键排序、无时间戳、无本机绝对路径）。离线默认与 `--check` 只读缓存 + 锁文件：`Cargo.lock` 由标准库正则解析并逐包核对，`pnpm-lock.yaml` 以缓存记录的 `lockSha256` 校验（不 import yaml）；锁文件或缓存缺失/不一致时退出 1 并提示运行 `--refresh`。
  - `--refresh` 是唯一联网入口；失败重试 2 次、间隔 ≥1s（429 遵守 `Retry-After`）。元数据获取失败会中止刷新且不写入半成品缓存；许可证文本下载失败或上游包确实无许可证文件则记录缺口（前者重跑时重试，后者复用）。当前刷新结果无 `download-failed` 缺口。

### 2.2 SBOM 结构说明（`release/0.1.0/sbom.cdx.json`）

- `bomFormat: "CycloneDX"`、`specVersion: "1.5"`、`version: 1`；`serialNumber` 为由内容哈希派生的确定性 `urn:uuid:...`；`metadata.timestamp` 取 `--timestamp` / `SOURCE_DATE_EPOCH` / `git show -s --format=%cI HEAD` / 当前 UTC。
- `metadata.tools: [{vendor:"Auronex", name:"auronex-release-scripts", version:"0.1.0"}]`；`metadata.component` 为应用自身（`pkg:generic/auronex-remote-access-studio@0.1.0`），**不放入 `components`**，并注明应用自身许可证待确认（Q-18）。
- `components`：637 项，`type: "library"`，含 `bom-ref`、`name`、`version`、`purl`（Rust：`pkg:cargo/<name>@<version>`；npm：`pkg:npm/<percent-encoded name>@<version>`，如 `pkg:npm/%40xterm/xterm@6.0.0`）、`licenses`、`hashes`、`externalReferences`（vcs=repository，website=homepage，有则加）、`properties`：
  - `auronex:ecosystem` = `cargo` | `npm`
  - `auronex:scope` = Rust 统一 `runtime`；npm 为 `runtime` | `build`
  - Rust 全部附 `auronex:scopeNote`：**Cargo.lock 不区分 dev/build scope，Rust 组件集合包含编译期依赖**（不伪造 scope）
  - `auronex:licenseStatus` = `allowed` | `review` | `blocked`
- `licenses` 表示：单一已知 SPDX ID → `license.id`；可解析且无未知令牌的 SPDX 表达式（`OR`/`AND`/`WITH`/括号）→ `expression`（保持原串）；Cargo 旧式 `/` 分隔（如 `MIT/Apache-2.0`）或无法解析/被阻断的表达式 → `license.name`（保持原串）；缺失 → `NOASSERTION`。
- **未生成 `dependencies` 依赖图**（契约允许）：`Cargo.lock` 的多版本同名解析与 `pnpm-lock` peer 后缀映射存在歧义风险，故仅保证组件清单完整（637 项、无遗漏/无重复/无重复 `bom-ref`）；此限制在 `metadata.properties["auronex:dependenciesNote"]` 中注明。`--check` 会校验组件总数与锁文件期望一致。

### 2.3 审计与复核口径

- `license-audit.json`：`schemaVersion: 1`、`generatedAt`、`version`、`application`、`policy`（允许清单、复核规则/标志、阻断规则、WITH 例外白名单、强/弱 copyleft 清单）、`summary`、`blocked`、`review`、`licenseCounts`、`licenseCountsByEcosystem`、`inputs`（锁文件 SHA-256 与包数）、`artifacts`（落点）。
- `check_licenses.py` 从 SBOM 的 `components[].licenses` 重新提取表达式，调用与生成器相同的 `scripts/license_policy.py` 重新计算 `summary`/`blocked`/`review`/`licenseCounts`/`policy`，再与 `license-audit.json` 逐字段比较（忽略 `generatedAt`）；不一致或存在阻断/未知项即退出 1。`--json-out` 输出机器可读结果。
- `summary.unknown` 定义：许可证缺失、表达式不可解析、`UNLICENSED`、含未知许可证令牌、或 `WITH` 例外不在白名单的组件数（这些组件同时计入 `blocked`）。

## 3. 分类规则与集中政策

集中策略实现于 `scripts/license_policy.py`（生成器与独立检查器共用，避免两套规则）；`license-audit.json` 的 `policy` 字段记录政策快照。当前为候选政策（Q-05/Q-15 待确认，ADR-009）。

### 3.1 允许清单（allowed）

- 当前实际命中：`MIT`、`MIT-0`、`Apache-2.0`、`BSD-1-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`0BSD`、`Unlicense`、`CC0-1.0`、`Unicode-3.0`、`MPL-2.0`（弱 copyleft，同时必列复核）。
- 预置但当前快照未命中：`BSD-2-Clause`、`Unicode-DFS-2016`、`BSL-1.0`、`OpenSSL`。
- 相比 v1 新增/明确：`BSD-1-Clause`（`fiat-crypto` 的 `MIT OR Apache-2.0 OR BSD-1-Clause` 选项；OSI 认可的宽松 BSD 变体，仍因 3 个 OR 分支列复核）、`MIT-0`（`aws-lc-sys` 的 OR 分支）、`Unicode-DFS-2016`/`BSL-1.0`/`OpenSSL`（清单预置；当前未命中）。`WITH` 例外白名单：`LLVM-exception`、`Unicode-3.0`（当前实际命中仅 `LLVM-exception`）。

### 3.2 表达式语义

- `OR`：任一分支持允许即可（包括 `r-efi` 的 `MIT OR Apache-2.0 OR LGPL-2.1-or-later`）；按宽松优先顺序选择并记录消费侧分支（`MIT` > `MIT-0` > `Apache-2.0` > BSD/ISC/Zlib/… > `MPL-2.0`）。
- `AND`：所有分支都必须允许；任一必选分支为强/弱 copyleft 或未知则阻断。
- `WITH`：基础许可必须允许，且例外必须在白名单；否则阻断（非白名单例外计入 `unknown`）。
- 旧式 Cargo `/` 分隔（`MIT/Apache-2.0`、`Apache-2.0/MIT`、`Unlicense/MIT`、`BSD-3-Clause/MIT`、`Apache-2.0 / MIT`）按 `OR` 解析，但在 SBOM/审计/通知中保留原串。
- 空/缺失、无法解析、未知令牌、`UNLICENSED`、`LicenseRef-*` → **阻断**（`unknown` 计数）。
- 强 copyleft（GPL-2.0/3.0、AGPL-3.0、SSPL-1.0、EUPL、OSL、CPAL、CPL、QPL、APSL 等）作为**必选**分支或唯一分支 → **阻断**；仅作为 `OR` 可选分支且存在允许分支时 → 复核（不阻断，建议不采用该分支）。
- 弱 copyleft：`MPL-2.0` 允许但必列复核；LGPL / CDDL / EPL / CPL / IPL 作为必选 → 阻断，作为可选 OR 分支 → 复核。
- **复核（review，不阻断）判定**：含 `AND`；含 `WITH`；任一 `OR` 节点分支数 > 2；表达式含可选 LGPL 或可选强 copyleft 分支；含 `MPL-2.0`（无论是否被选中）。逐条给出 `flags`、`reason`、`recommendation`、`selected`。

## 4. 阻断项（0 个）

（无）

- 当前 637 个外部组件中：GPL/AGPL/SSPL 等强 copyleft 必选分支 **0**；未知许可证令牌 **0**；缺失许可证 **0**；非白名单 `WITH` 例外 **0**；`UNLICENSED` **0**。
- 门禁：`generate_sbom.py` 发现 blocked 仍写出 SBOM/审计但退出 1；`check_licenses.py` 退出 1；`license-audit.json` 的 `summary.blocked` 必须为 0（发布元数据脚本读取该值）。

## 5. 待人工复核项（55 个，不阻断）与消费侧选择建议

说明：复核项不阻断发布，但消费侧选择与声明保留需在 Q-05 中确认。下表由 `license-audit.json` 的 `review` 列表整理（完整 `flags`/`selected`/`recommendation` 以 JSON 为准；`selected` 为策略推荐的宽松分支）。

### 5.1 Rust（42 个）

| 包 | 版本 | 声明许可证 | 复核原因 | 消费侧建议 |
| --- | --- | --- | --- | --- |
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `aws-lc-rs` | 1.20.0 | ISC AND (Apache-2.0 OR ISC) | 含 AND 组合 | AND 组合须同时满足各许可证，消费侧选择：Apache-2.0 + ISC；保留所选许可证的版权与许可声明。 |
| `aws-lc-sys` | 0.48.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | 含 AND 组合；OR 分支多于两个 | AND 组合须同时满足各许可证，消费侧选择：MIT + MIT-0 + Apache-2.0 + BSD-3-Clause + ISC；保留所选许可证的版权与许可声明。 |
| `brotli` | 9.1.6 | BSD-3-Clause AND MIT | 含 AND 组合 | AND 组合须同时满足各许可证，消费侧选择：MIT + BSD-3-Clause；保留所选许可证的版权与许可声明。 |
| `cssparser` | 0.38.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 保留 MPL-2.0 版权与许可证声明；修改 MPL 覆盖文件需按 MPL-2.0 披露；保留所选许可证的版权与许可声明。 |
| `cssparser-macros` | 0.7.1 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 保留 MPL-2.0 版权与许可证声明；修改 MPL 覆盖文件需按 MPL-2.0 披露；保留所选许可证的版权与许可声明。 |
| `dispatch2` | 0.3.1 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `dpi` | 0.1.2 | Apache-2.0 AND MIT | 含 AND 组合 | AND 组合须同时满足各许可证，消费侧选择：MIT + Apache-2.0；保留所选许可证的版权与许可声明。 |
| `dtoa-short` | 0.3.5 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 保留 MPL-2.0 版权与许可证声明；修改 MPL 覆盖文件需按 MPL-2.0 披露；保留所选许可证的版权与许可声明。 |
| `dunce` | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | OR 分支多于两个 | 消费侧选择宽松分支：MIT-0；保留所选许可证的版权与许可声明。 |
| `fiat-crypto` | 0.3.0 | MIT OR Apache-2.0 OR BSD-1-Clause | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `linux-raw-sys` | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 含 WITH 例外；OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留 WITH 例外声明与基础许可证文本；保留所选许可证的版权与许可声明。 |
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `num_enum` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `num_enum_derive` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-app-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-cloud-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-core-data` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-core-foundation` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-core-graphics` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-core-image` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-core-location` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-core-text` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-exception-helper` | 0.1.1 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-io-surface` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-quartz-core` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-ui-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-user-notifications` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `objc2-web-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `option-ext` | 0.2.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 保留 MPL-2.0 版权与许可证声明；修改 MPL 覆盖文件需按 MPL-2.0 披露；保留所选许可证的版权与许可声明。 |
| `r-efi` | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | OR 分支多于两个；含可选 LGPL 分支 | 消费侧选择宽松分支：MIT；不采用 LGPL-2.1-or-later 分支；保留所选许可证的版权与许可声明。 |
| `r-efi` | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | OR 分支多于两个；含可选 LGPL 分支 | 消费侧选择宽松分支：MIT；不采用 LGPL-2.1-or-later 分支；保留所选许可证的版权与许可声明。 |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `rustix` | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 含 WITH 例外；OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留 WITH 例外声明与基础许可证文本；保留所选许可证的版权与许可声明。 |
| `selectors` | 0.41.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 保留 MPL-2.0 版权与许可证声明；修改 MPL 覆盖文件需按 MPL-2.0 披露；保留所选许可证的版权与许可声明。 |
| `static_vcruntime` | 3.0.0 | MIT OR Apache-2.0 OR Zlib | OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留所选许可证的版权与许可声明。 |
| `target-lexicon` | 0.13.5 | Apache-2.0 WITH LLVM-exception | 含 WITH 例外 | 消费侧选择宽松分支：Apache-2.0 WITH LLVM-exception；保留 WITH 例外声明与基础许可证文本；保留所选许可证的版权与许可声明。 |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | 含 AND 组合 | AND 组合须同时满足各许可证，消费侧选择：MIT + Unicode-3.0；保留所选许可证的版权与许可声明。 |
| `wasi` | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 含 WITH 例外；OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留 WITH 例外声明与基础许可证文本；保留所选许可证的版权与许可声明。 |
| `wasip2` | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 含 WITH 例外；OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留 WITH 例外声明与基础许可证文本；保留所选许可证的版权与许可声明。 |
| `wit-bindgen` | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 含 WITH 例外；OR 分支多于两个 | 消费侧选择宽松分支：MIT；保留 WITH 例外声明与基础许可证文本；保留所选许可证的版权与许可声明。 |

### 5.2 npm（13 个，全部为 MPL-2.0）

`lightningcss` 及其 12 个平台/变体包（`lightningcss-android-arm64`、`lightningcss-darwin-arm64`、`lightningcss-darwin-x64`、`lightningcss-freebsd-x64`、`lightningcss-linux-arm-gnueabihf`、`lightningcss-linux-arm64-gnu`、`lightningcss-linux-arm64-musl`、`lightningcss-linux-x64-gnu`、`lightningcss-linux-x64-musl`、`lightningcss-wasm`、`lightningcss-win32-arm64-msvc`、`lightningcss-win32-x64-msvc`）均为 `MPL-2.0`：

| 包 | 版本 | 声明许可证 | 复核原因 | 消费侧建议 |
| --- | --- | --- | --- | --- |
| `lightningcss` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 保留 MPL-2.0 版权与许可证声明；修改 MPL 覆盖文件需按 MPL-2.0 披露；保留所选许可证的版权与许可声明。 |
| `lightningcss-android-arm64` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-darwin-arm64` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-darwin-x64` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-freebsd-x64` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-linux-arm-gnueabihf` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-linux-arm64-gnu` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-linux-arm64-musl` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-linux-x64-gnu` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-linux-x64-musl` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-wasm` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-win32-arm64-msvc` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |
| `lightningcss-win32-x64-msvc` | 1.33.0 | MPL-2.0 | MPL-2.0 弱 copyleft，需保留版权与许可证声明 | 同上。 |

说明：`lightningcss` 及其平台包均为 `build` scope（Vite 构建期依赖，不随应用分发）；`MPL-2.0` 为文件级弱 copyleft，保留声明即可，未修改其源代码。`lightningcss-wasm` 上游 tarball 不含 LICENSE 文件，其文本缺口见 §8；许可证声明为 `MPL-2.0`（`package.json`）。

### 5.3 消费侧选择汇总

- **`OR` 多选**：统一选择宽松分支（推荐 `MIT`；`dunce` 推荐 `MIT-0`；`target-lexicon` 为 `Apache-2.0 WITH LLVM-exception`）；不采用 `LGPL-2.1-or-later`（`r-efi`）或任何强 copyleft 分支。项目中不存在需实际采用 GPL/AGPL/SSPL 的组件。
- **`AND` 组合**：`aws-lc-rs`/`aws-lc-sys`/`brotli`/`dpi`/`unicode-ident` 需同时满足全部许可；`aws-lc-sys` 同时包含 `MIT-0`、`BSD-3-Clause`、`ISC` 等分支义务，保留随包许可证与版权声明即可。
- **`WITH` 例外**：`linux-raw-sys`/`rustix`/`wasi`/`wasip2`/`wit-bindgen` 推荐按 `MIT` 消费；如采用 `Apache-2.0 WITH LLVM-exception` 分支，需保留 LLVM 例外声明；`target-lexicon` 仅提供 `Apache-2.0 WITH LLVM-exception`，保留例外与版权声明。
- **`MPL-2.0`**：保留版权与许可证声明；如修改 MPL 覆盖文件需按 MPL-2.0 披露（当前为未修改的第三方依赖，按原样使用）。
- 以上选择属候选建议，需 Q-05 确认；通知文件（`THIRD-PARTY-NOTICES.md` §5）同步列出。

## 6. 与旧版 v1（2026-12-21，527 包）的差异

| 维度 | v1（2026-12-21） | v2（2026-12-24） |
| --- | --- | --- |
| 审计对象 | `Cargo.lock` 527 包（外部 526） | `Cargo.lock` 537 包（外部 536，+10）+ `pnpm-lock.yaml` 101 包；合计外部 637 |
| 数据来源 | crates.io API 逐包查询 license（526/527 成功；应用自身除外） | 本地 cargo registry 429（405 有许可文本 + 24 上游无 LICENSE 文件）+ crates.io API/static.crates.io 107（89 有文本 + 18 上游 tarball 无 LICENSE 文件）；npm 本地 node_modules 47 + registry/tarball 54；全部 536+101 取得元数据 |
| 阻断项 | 0 | 0（无强 copyleft 必选、无未知/缺失） |
| 复核项 | 13（AND / WITH / 可选 LGPL；旧规则仅列这些） | **55**：旧 13 项全部保留；按明确规则新增：≥3 个 OR 分支 24 项（如 `Zlib OR Apache-2.0 OR MIT`、`BSD-3-Clause OR MIT OR Apache-2.0`、`0BSD OR MIT OR Apache-2.0` 等，含新出现的 `fiat-crypto` 的 `MIT OR Apache-2.0 OR BSD-1-Clause`）+ MPL-2.0 5 项（Rust：`cssparser`、`cssparser-macros`、`dtoa-short`、`option-ext`、`selectors`）+ npm MPL-2.0 13 项（`lightningcss` 系列）。复核项均不阻断，逐条给出消费侧建议。 |
| npm | 未审计 | 101 包：MIT 50、Apache-2.0 23、Apache-2.0 OR MIT 13、MPL-2.0 13、BSD-3-Clause 1、ISC 1；0 阻断；13 个 MPL-2.0 复核（均为 build scope，不随应用分发） |
| 机器可读产物 | 无（仅 Markdown） | CycloneDX 1.5 SBOM（637 组件、purl、哈希、来源、scope）+ `license-audit.json` + 确定性 `THIRD-PARTY-NOTICES.md` |
| 文本/声明 | 未检查许可证原文 | 320 份唯一上游文本；568/637 组件有原文/版权行；69 个缺口如实列出（不编造）；通知含组件索引、文本与版权行、缺口清单、复核提示 |
| 可复现/门禁 | 一次性人工查询 | `scripts/data` 缓存 + 离线 `--check` 门禁 + `check_licenses.py` 独立重解析 + CI 强制 |

说明：

- `fiat-crypto 0.3.0` 的声明为 `MIT OR Apache-2.0 OR BSD-1-Clause`（旧审计未列出 `BSD-1-Clause`；v2 已将其加入允许清单，仍因 3 个 OR 分支列复核）。
- v1 的 13 个复核项（`aws-lc-rs`、`aws-lc-sys`、`brotli`、`dpi`、`linux-raw-sys`、`r-efi` 5.3.0/7.2.0、`rustix`、`target-lexicon`、`unicode-ident`、`wasi`、`wasip2`、`wit-bindgen`）在 v2 全部仍为复核项，结论未放宽。
- v2 复核数从 13 增至 55 是**规则显式化**的结果（≥3 个 OR 分支与 MPL-2.0 纳入复核），不是新增了强 copyleft 或阻断风险；所有复核项均可通过选择宽松分支/保留声明满足。
- Cargo 包数从 527 增至 537（外部 +10），新增依赖均落在允许清单/可选宽松分支内；未出现阻断项。

## 7. 许可证分布

### 7.1 全部组件（Rust + npm，按表达式/原始声明串，30 种）

| 许可证表达式（原始串） | 组件数 |
| --- | --- |
| MIT OR Apache-2.0 | 232 |
| MIT | 163 |
| Apache-2.0 OR MIT | 99 |
| Apache-2.0 | 30 |
| MPL-2.0 | 18 |
| Unicode-3.0 | 18 |
| MIT/Apache-2.0 | 16 |
| Zlib OR Apache-2.0 OR MIT | 15 |
| Unlicense OR MIT | 7 |
| BSD-3-Clause | 6 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 5 |
| Apache-2.0/MIT | 3 |
| BSD-3-Clause OR MIT OR Apache-2.0 | 2 |
| ISC | 2 |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | 2 |
| MIT OR Apache-2.0 OR Zlib | 2 |
| MIT OR Zlib OR Apache-2.0 | 2 |
| Unlicense/MIT | 2 |
| Zlib | 2 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 1 |
| 0BSD OR MIT OR Apache-2.0 | 1 |
| Apache-2.0 / MIT | 1 |
| Apache-2.0 AND MIT | 1 |
| Apache-2.0 WITH LLVM-exception | 1 |
| BSD-3-Clause AND MIT | 1 |
| BSD-3-Clause/MIT | 1 |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | 1 |
| ISC AND (Apache-2.0 OR ISC) | 1 |
| ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | 1 |
| MIT OR Apache-2.0 OR BSD-1-Clause | 1 |

### 7.2 npm（101 个）

| 许可证表达式 | 组件数 |
| --- | --- |
| MIT | 50 |
| Apache-2.0 | 23 |
| Apache-2.0 OR MIT | 13 |
| MPL-2.0 | 13 |
| BSD-3-Clause | 1 |
| ISC | 1 |

Rust 侧（536 个）的分布为全量减去上表 npm 部分；其中 `MIT OR Apache-2.0` 232、`MIT` 113、`Apache-2.0 OR MIT` 86、`Unicode-3.0` 18、`MIT/Apache-2.0` 16、`Zlib OR Apache-2.0 OR MIT` 15 等（完整计数见 `license-audit.json` 的 `licenseCountsByEcosystem.cargo`）。

## 8. 许可证文本覆盖与缺口（69 个）

- 缓存 `license-texts.json`：**320** 份唯一许可证/通知文本（按规范化原文去重），覆盖 **568/637** 组件（89.2%）；每条文本保留源文件名与完整版权行。
- **69 个缺口均为 `no-upstream-license-file`**（当前无 `download-failed`）：组件在 `Cargo.toml`/`package.json`/registry 元数据中声明了许可证，但上游发布包（本地 registry 解包内容或 `.crate`/`.tgz` tarball）中**不包含** LICENSE/COPYING/NOTICE 文件。已下载并检查对应 tarball（npm 57 个、crates.io 18 个无文件 + 本地 24 个）；不编造/不替代文本，通知 §4 逐个列出组件、许可证与来源 URL。
  - **Rust 42 个** = 24 个本地 registry 已存在的 crate（`russh`/`russh-cryptovec`/`russh-util`、`objc2` 系列、`webview2-com` 系列、`r-efi 7.2.0`、`selectors`、`pageant`、`rsqlite-vfs`、`alloc-stdlib`、`block2`、`delegate`、`dispatch2` 等；本地 registry 内容与上游 `.crate` 一致）+ 18 个缺失 crate 的 tarball（`ndk` 系列、`winapi-*-pc-windows-gnu`、`libappindicator-sys`、`gloo-timers`、`jni-sys-macros`、`dlopen2`/`dlopen2_derive`、`objc2-cloud-kit`/`objc2-core-data`/`objc2-core-image`/`objc2-core-location`/`objc2-core-text`/`objc2-ui-kit`/`objc2-user-notifications`、`r-efi 5.3.0` 等）。
  - **npm 27 个** = `@rolldown/binding-*` 15 个 + `@tauri-apps/cli-*` 11 个 + `lightningcss-wasm` 1 个。均为平台二进制/包装包：tarball 仅含 `package.json`、`README`、二进制文件（`@rolldown/binding-*` 与 `@tauri-apps/cli-*` 的 `fileCount=3`；`lightningcss-wasm` 无 LICENSE 文件），许可证以 `package.json` 声明为准（MIT / Apache-2.0 OR MIT / MPL-2.0）。其中 `lightningcss` 及其余 11 个平台包（共 12 个）与 `@typescript/typescript-*` 20 个平台包（19 个下载 tarball + 1 个本地安装）均含 LICENSE，已收录。
  - 说明：上游包未随附文本不等于无许可证；通知中按声明许可证与来源 URL 记录，发布前如需完整原文可由 Q-05/法务从上游源码仓库核对补充（`--refresh` 重新生成缓存即可纳入）。
- 缺口不影响当前门禁结论（0 阻断），但已作为发布透明项记录在通知与本节；不将“生成成功”等同于“文本齐全”。

## 9. npm 审计结果

- 覆盖 101/101 包（`pnpm-lock.yaml` 全部 `packages`，含可选平台二进制包）；`runtime` 3 个（`@tauri-apps/api@2.13.0`、`@xterm/addon-fit@0.11.0`、`@xterm/xterm@6.0.0`），`build` 98 个；无不可达/无法判定包。
- 许可：MIT 50、Apache-2.0 23、Apache-2.0 OR MIT 13、MPL-2.0 13、BSD-3-Clause 1、ISC 1；0 阻断、0 未知。
- 复核：13 个 `MPL-2.0`（`lightningcss` 系列，全部 build scope，不随应用分发；保留声明即可）。
- 文本：本地 `node_modules` 44 个组件取得许可证文件；`npm-tarball` 30 个；缺口 27 个（§8）。`@tauri-apps/api` 为 `Apache-2.0 OR MIT`（双许可文本均收录），运行时前端依赖以 MIT 分支消费即可。
- build 组件（Vite/Vitest/TypeScript/Rolldown/LightningCSS/Tauri CLI 等）不进入应用分发包，但纳入 SBOM/审计/通知以覆盖构建供应链；发布说明与通知已注明口径。

## 10. 落点与门禁

- 提交产物：`release/0.1.0/sbom.cdx.json`、`release/0.1.0/license-audit.json`、`THIRD-PARTY-NOTICES.md`（根目录，应用内“关于 → 查看第三方通知”通过 `third_party_notices` 命令 `include_str!` 提供）、`scripts/data/*.json`。
- CI（`.github/workflows/ci.yml` 的 `static` job）：`python3 scripts/generate_sbom.py --check` → `python3 scripts/check_licenses.py` → `python3 scripts/generate_notices.py --check`；`release-candidate` job 用 `release-inputs/` 重新生成 SBOM/审计并做 `check_licenses.py` 与通知/元数据校验。
- 依赖升级流程：更新锁文件 → 维护者本地 `python3 scripts/generate_sbom.py --refresh`（需 PyYAML、联网；失败重试 2 次）→ `python3 scripts/generate_notices.py` → 提交 SBOM/审计/通知/缓存；否则 `--check` 因 `lockSha256` 或内容漂移失败，阻断发布。
- 测试：`scripts/tests/test_release_licenses.py`（离线，不联网；覆盖 SPDX 解析/策略、审计、SBOM、通知、漂移检测、缓存刷新 fake fetcher、提交产物一致性）。

## 11. 遗留事项

- **Q-05（法律审查/批准清单）**：当前政策为候选（`ADR-009`）；允许清单、`MPL-2.0` 声明义务、`LLVM-exception`/`Unicode-3.0` 例外、LGPL 可选分支的消费侧选择（`r-efi` 选择 MIT/Apache-2.0）需负责人/法务确认。确认后如有调整，修改 `scripts/license_policy.py` 并重新生成审计/SBOM/通知。
- **Q-15（SBOM 格式/政策/归档位置）**：当前采用 CycloneDX 1.5 JSON + `release/0.1.0/` + 根 `THIRD-PARTY-NOTICES.md`（ADR-009 候选）；如改 SPDX 或归档位置，调整脚本输出并重生成。`dependencies` 依赖图未生成（已在 SBOM 属性注明），如后续要求完整依赖图需补充并重新校验。
- **Q-18（应用自身许可证与版权声明）**：仓库仍无根 `LICENSE`，`Cargo.toml` 未声明 `license`；`THIRD-PARTY-NOTICES.md` 与应用内关于页如实标注“待确认”。**正式发布前必须补齐根 `LICENSE`/版权声明**，否则阻断正式发布（候选发布不阻断）。
- **许可证文本缺口（69 个）**：均为上游发布包未附 LICENSE/COPYING/NOTICE（非下载失败）；已如实列入通知 §4。若 Q-05/法务要求每个组件均附全文，需人工从上游源码仓库核对补充（当前不编造、不替代）；不得以“通知已生成”视为文本齐全。
- **PyYAML**：仅 `--refresh` 需要（开发维护工具，不进入应用/CI 运行时）；离线生成、`--check`、`check_licenses.py` 与 CI 均只用标准库。若维护机无 PyYAML，`--refresh` 会给出安装提示并退出 1。
- **口径**：Rust scope 统一 `runtime`（Cargo.lock 不区分 dev/build，含编译期依赖）；npm `build` 组件不随应用分发；SBOM 模板字段来自候选政策，待 Q-15 最终确认。
- **后续**：依赖升级/新增须重新执行 `--refresh` 与全部门禁；候选发布阶段 10 的签名/公证（Q-16）与人工批准由发布流程另行处理。

## 12. 变更记录

| 日期 | 版本 | 变更 | 原因/影响 |
| --- | --- | --- | --- |
| 2026-12-21 | v1 | 建立初步审计：`Cargo.lock` 527 包 / crates.io 查询 526 成功 / 0 阻断 / 13 复核（AND、WITH、可选 LGPL）；仅覆盖 Rust，无 SBOM/通知 | RT-15-01/02 发布门禁前置 |
| 2026-12-24 | v2.0 | 审计对象更新为 `Cargo.lock` 537 包（外部 536）+ pnpm-lock 101 包（合计 637）；0 阻断 / 0 未知 / 55 复核（Rust 42 + npm 13）；新增 `BSD-1-Clause` 允许项（`fiat-crypto` 选项） | 阶段 10 发布供应链；覆盖 npm 与全部外部依赖 |
| 2026-12-24 | v2.0 | 新增 CycloneDX 1.5 SBOM、`license-audit.json`、`THIRD-PARTY-NOTICES.md`（320 文本 / 568 覆盖 / 69 缺口）与 `scripts/data` 缓存；`generate_sbom.py`/`check_licenses.py`/`generate_notices.py` 离线可复现并接入 CI `--check`；文本覆盖从 0 到 568/637，缺口全部为上游包无许可证文件 | RT-15-01~06、PRD §15、RELEASE §6/§10、ADR-009 |
| 2026-12-24 | v2.0 | 修正刷新下载结果键（`cargo:`/`npm:` 前缀）并重新刷新：文本覆盖由 449/637 提升至 568/637，`download-failed` 缺口清零（69 个均为 `no-upstream-license-file`） | 自检与 Lead 复核发现并修复；避免误报下载失败 |
| 2026-12-24 | v2.0 | 遗留 Q-05/Q-15/Q-18、文本缺口与 PyYAML 口径记录在案；通知与应用内关于页如实标注应用许可证待确认 | 发布前需负责人/法务确认 |
