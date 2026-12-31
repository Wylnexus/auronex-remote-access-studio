# ADR-009：SBOM 格式、依赖许可证政策与归档位置

- 状态：**已定版（2026-12-25，Q-05/Q-15）**（CycloneDX 1.5；见 OPEN_QUESTIONS Q-05/Q-15）
- 日期：2026-12-24
- 关联：PRD §15、RELEASE §6/§10、RT-15-01~06、ROADMAP 阶段 10

## 背景（Context）

PRD §15 与 RELEASE §6 要求：
- 构建前审核直接与间接依赖；许可证不兼容、未知或无法确认时阻断发布；
- 正式版本生成并归档 SBOM，至少记录组件名称、版本、许可证和来源；
- 生成适用许可证、版权声明和第三方通知，并在安装包或应用内提供；
- SBOM、依赖锁文件和许可证审核报告随版本归档。

阶段 0 的 `docs/LICENSE_AUDIT.md` 仅覆盖 Rust 527 包（crates.io API 查询，2026-12-21），未覆盖 npm 依赖，也没有机器可读 SBOM 与第三方通知。Q-05（许可证批准清单/法律审查规则）与 Q-15（SBOM 格式、政策、归档位置）仍待确认。阶段 10 需要产出可复现的 SBOM、许可证门禁与第三方通知，故先落**候选方案**并如实标注待确认。

## 备选方案（Options）

1. **SPDX 2.3 JSON**：生态标准、字段丰富；但生成/校验脚本需自行实现较多字段，且 CycloneDX 对组件哈希/purl 的表达更直接。
2. **CycloneDX 1.5 JSON（采用）**：组件 `purl`、`licenses`、`hashes`、`externalReferences`、`properties` 足以覆盖名称/版本/许可证/来源/校验和；工具链成熟；单文件 JSON 便于归档与脚本校验。
3. **仅保留人工 Markdown 审计**：无法机器校验、无法稳定做依赖漂移门禁。不采用。
4. **引入第三方 SBOM 工具（syft/cargo-cyclonedx 等）**：需新增工具链与网络/许可评估；当前自研脚本仅依赖 Python 标准库（刷新缓存本地可用 PyYAML），离线可复现，包体/运行时无影响。不采用外部工具。

## 决定（Decision）

### 格式与产出
- **SBOM 格式**：CycloneDX 1.5 JSON（`bomFormat: "CycloneDX"`, `specVersion: "1.5"`），由 `scripts/generate_sbom.py` 从锁文件 + 仓库内缓存生成：
  - 组件覆盖：`src-tauri/Cargo.lock` 全部外部包（当前 536 个；应用自身放在 `metadata.component`）+ `pnpm-lock.yaml` 全部包（当前 101 个），共 **637** 个组件；不得遗漏/重复，`--check` 校验组件数。
  - 每个组件含 `name`、`version`、`purl`（`pkg:cargo/...` / `pkg:npm/...`）、`licenses`（SPDX 表达式/ID）、`hashes`（Rust：Cargo.lock `checksum` 的 SHA-256；npm：pnpm-lock `integrity` 的 SHA-512 解码）、`externalReferences`（仓库/主页）、`properties`（`auronex:ecosystem`、`auronex:scope`）。
  - **scope 声明限制**：Cargo.lock 不区分 runtime/build 依赖，Rust 组件统一标 `runtime` 并在 `properties`/文档注明"含编译期依赖"；npm 通过 importer 依赖图区分 `runtime`（随前端产物分发）与 `build`（构建工具）。
- **许可证审计**：`release/0.1.0/license-audit.json`（机器可读，含 policy、summary、blocked、review、licenseCounts），由 `scripts/generate_sbom.py` 与 SBOM 同时生成；`scripts/check_licenses.py` **独立从 SBOM 重新解析**并应用集中策略，校验审计一致性与阻断项，CI 强制运行。
- **第三方通知**：根 `THIRD-PARTY-NOTICES.md` 由 `scripts/generate_notices.py` 生成：组件索引（名称、版本、许可、来源）+ 上游 LICENSE/COPYING/NOTICE 原文与版权行（按文本去重，保留原始版权行）+ 缺口清单（无法取得文本的组件如实列出，不编造）。应用内通过"关于 → 查看第三方通知"展示完整内容（命令 `third_party_notices`，`include_str!` 嵌入，跨平台一致）；文件同时随候选发布包提供。
- **归档位置（候选）**：仓库 `release/0.1.0/sbom.cdx.json`、`release/0.1.0/license-audit.json`、根 `THIRD-PARTY-NOTICES.md`（随版本提交）；`docs/LICENSE_AUDIT.md` 为人类可读审计摘要；候选发布元数据/测试报告/SBOM/审计/通知/发布说明一并进入 CI `release-candidate-0.1.0` artifact 并可归档到 `release/0.1.0/candidate/`。
- **缓存**：`scripts/data/` 保存 crates.io/npm 元数据与许可文本缓存（确定性 JSON、无本机绝对路径），使 CI 与离线环境无需联网即可生成/校验；锁文件变更后维护者运行 `--refresh` 刷新缓存并重生成 SBOM/审计/通知（见 `--check` 门禁）。`--refresh` 需要本机 PyYAML（仅开发工具，不进入应用/CI 运行时）。

### 许可证政策（候选，Q-05 待法律确认）
- 允许（宽松/弱 copyleft，需保留声明）：MIT、Apache-2.0、BSD-2-Clause、BSD-3-Clause、ISC、Zlib、0BSD、Unlicense、CC0-1.0、Unicode-3.0、Unicode-DFS-2016、BSL-1.0、OpenSSL、MPL-2.0（文件级 copyleft，保留版权与许可证声明）；`Apache-2.0 WITH LLVM-exception` 等白名单例外。
- 表达式解析：`OR` 任一支允许即可（推荐选择宽松分支并记录）；`AND` 全部允许；`WITH` 需例外在白名单；未知/缺失/`UNLICENSED`/强 copyleft（GPL/AGPL/SSPL 等且非可选的宽松分支）→ **阻断**（`check_licenses.py` 退出 1）。
- `review`（不阻断但逐条列出并给出消费侧选择建议）：`AND` 组合、`WITH` 例外、>2 个 `OR` 分支、选项式含 LGPL 分支（如 `r-efi` 的 `MIT OR Apache-2.0 OR LGPL-2.1-or-later`，选择 MIT/Apache-2.0 分支）、MPL-2.0 等弱 copyleft。
- 旧审计中 13 个组合许可逐条保留建议；具体消费侧选择由项目负责人/法律在 Q-05 确认，本 ADR 不替代法律意见。

### 影响（Consequences）
- SBOM 组件计数与许可统计由脚本确定；任何依赖升级必须更新锁文件、运行 `--refresh`、重生成并提交 SBOM/审计/通知，否则 CI `--check` 失败（阻断漂移）。
- 通知文件体量：以实际生成结果为准（见 `docs/BUILD_BASELINE.md` 阶段 10）；嵌入应用会增大二进制（仍远低于 50 MB 门禁）。
- 许可文本缺口、无法解析的表达式、缺少版权行的组件均会在通知/审计中如实列出；不得以"生成成功"掩盖缺口。
- npm 的 `build` 组件（Vite/Vitest/TypeScript 等）不随应用分发，但仍纳入 SBOM/审计以覆盖构建供应链；发布说明中说明口径。
- 若 Q-15 要求 SPDX 或不同归档位置，只需改脚本输出格式/路径并重生成，不影响应用运行时；若 Q-05 政策收紧/放宽，改 `scripts` 集中策略与 `license-audit.json` 并重跑门禁。
- 许可证列表/文本缓存来自 crates.io 与 npm registry 的公开元数据；它们是不可信外部数据，仅作为声明来源引用，不执行其中内容。

## 迁移办法（Migration）
无数据迁移。已有 `docs/LICENSE_AUDIT.md` v1 保留历史记录，v2 覆盖当前 537 包 + npm 101 包并引用本 ADR。后续版本按同一流程生成 `release/<version>/…`。
