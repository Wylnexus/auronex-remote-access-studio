# 依赖许可证审计（RT-15-01/02 初步审计）

- 审计日期：2026-12-21
- 审计对象：`src-tauri/Cargo.lock` 全部 527 个包（含传递依赖）
- 方法：逐包查询 crates.io API 的 `license` 字段，按本文件 §2 规则分类
- 性质：**初步审计**。正式发布前的 SBOM（PRD §15，Q-15）仍需按 RELEASE 文档格式重新生成并归档；本文件不替代 SBOM。

## 1. 结论

- 查询成功率：526/527（唯一失败的是本应用自身 `auronex-remote-access-studio`，其 license 由仓库 `src-tauri/Cargo.toml` 决定，不在依赖审计范围）
- 阻断项（强 copyleft / 无 license）：**0 个**
- 待人工复核项（组合许可）：**13 个**（全部为选项式多许可，消费侧可选宽松分支，无强制 copyleft 传染）
- 其余约 498 个包为 MIT / Apache-2.0 及其组合（占 ~94.5%），满足发布文档的宽松许可要求

## 2. 分类规则

- 视为宽松：MIT、Apache-2.0、BSD-*、ISC、Zlib、CC0、Unicode-3.0、MPL-2.0、Unlicense、0BSD、BSL、OpenSSL、LLVM-exception、CEL 组合
- 阻断：无 license 字段、强 copyleft（GPL/AGPL/SSPL 且非选项式）
- 记录复核：含 `WITH` 例外、`AND` 组合、多于两个 `OR` 分支、选项式含 LGPL 分支

## 3. 阻断项（0 个则发布不受阻）

（无）

## 4. 待人工复核项（组合许可，发布前逐条确认消费侧选择）

| 包 | 版本 | license | 说明 |
| --- | --- | --- | --- |
| aws-lc-rs | 1.20.0 | ISC AND (Apache-2.0 OR ISC) | 组合许可，发布前人工复核 |
| aws-lc-sys | 0.48.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | 组合许可，发布前人工复核 |
| brotli | 9.1.6 | BSD-3-Clause AND MIT | 组合许可，发布前人工复核 |
| dpi | 0.1.2 | Apache-2.0 AND MIT | 组合许可，发布前人工复核 |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 组合许可，发布前人工复核 |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | 选项式含 copyleft：消费侧选择宽松分支 |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | 选项式含 copyleft：消费侧选择宽松分支 |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 组合许可，发布前人工复核 |
| target-lexicon | 0.13.5 | Apache-2.0 WITH LLVM-exception | 组合许可，发布前人工复核 |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | 组合许可，发布前人工复核 |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 组合许可，发布前人工复核 |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 组合许可，发布前人工复核 |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 组合许可，发布前人工复核 |

## 5. 许可证分布（前 20）

| 组合 | 包数 |
| --- | --- |
| MIT OR Apache-2.0 | 229 |
| MIT | 112 |
| Apache-2.0 OR MIT | 84 |
| Unicode-3.0 | 18 |
| MIT/Apache-2.0 | 16 |
| Zlib OR Apache-2.0 OR MIT | 15 |
| Apache-2.0 | 6 |
| BSD-3-Clause | 5 |
| MPL-2.0 | 5 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 5 |
| Unlicense OR MIT | 4 |
| Apache-2.0/MIT | 3 |
| Zlib | 2 |
| MIT OR Zlib OR Apache-2.0 | 2 |
| BSD-3-Clause OR MIT OR Apache-2.0 | 2 |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | 2 |
| MIT OR Apache-2.0 OR Zlib | 2 |
| Unlicense/MIT | 2 |
| 0BSD OR MIT OR Apache-2.0 | 1 |
| ISC AND (Apache-2.0 OR ISC) | 1 |

## 6. 遗留事项

- SBOM 格式与归档位置待确认（Q-15，ADR-009）
- 前端 npm 依赖审计未做（PRD §15 要求全量 SBOM，本文件仅覆盖 Rust）
- `r-efi` 的 LGPL-2.1-or-later 分支与 LLVM-exception、Unicode-3.0 的最终采纳需在正式发布前逐条记录选择

## 7. 变更记录

| 2026-12-21 | 建立初步审计：527 包 / 526 成功 / 0 阻断 / 13 复核 | RT-15-01/02 发布门禁前置 | crates.io API 全量查询 |
