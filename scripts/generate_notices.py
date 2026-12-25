#!/usr/bin/env python3
"""Generate the root THIRD-PARTY-NOTICES.md from cached inventories/texts.

Usage:
    python3 scripts/generate_notices.py [--output THIRD-PARTY-NOTICES.md]
        [--data-dir scripts/data] [--check]

The output is fully deterministic (no timestamp, sorted sections, normalized
line endings) so ``--check`` can compare the generated content byte-for-byte
with the committed file.  It is generated offline from the committed caches
under ``scripts/data`` only; run ``python3 scripts/generate_sbom.py --refresh``
(maintainers, network) to refresh caches after a lockfile change.

Content:
  1. title, scope and coverage statistics (application license: Auronex Proprietary License, see LICENSE)
  2. component index (Rust / npm, name-sorted; text IDs or gap marker)
  3. upstream license texts and copyright lines, deduplicated by exact text
  4. gap list: components whose upstream package ships no license file or whose
     text could not be obtained (never fabricated)
  5. compliance notes (review items, OR choices, MPL-2.0, scope caveats)

Exit codes:
    0  generated (or in sync for --check)
    1  cache missing/malformed, output missing/drifted (--check), IO error
    2  invalid command-line arguments
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

_SCRIPT_DIR = Path(__file__).resolve().parent
if str(_SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(_SCRIPT_DIR))

import license_common as common  # noqa: E402
import license_policy  # noqa: E402


class NoticeError(RuntimeError):
    """Raised when caches are missing, malformed or inconsistent."""


GAP_REASON_TEXT = {
    "no-upstream-license-file": "上游发布包未包含 LICENSE/COPYING/NOTICE 文件",
    "download-failed": "tarball 下载或提取失败（已重试 2 次）",
}


def _load_json(data_dir: Path, name: str) -> dict:
    path = data_dir / name
    if not path.is_file():
        raise NoticeError(
            f"缓存缺失: {common.relative_display(path)}；请先运行 python3 scripts/generate_sbom.py --refresh"
        )
    try:
        data = common.read_json(path, name)
    except common.InputError as exc:
        raise NoticeError(str(exc)) from exc
    if not isinstance(data, dict):
        raise NoticeError(f"{name} 格式错误（应为 JSON 对象）")
    return data


def _short_text_ids(text_hashes: list[str]) -> dict[str, str]:
    """Map full SHA-256 text keys to short stable IDs (T-<hex>), collision-safe."""
    lengths = {digest: 16 for digest in text_hashes}
    for _ in range(4):
        short_map: dict[str, str] = {}
        reverse: dict[str, list[str]] = {}
        for digest in sorted(text_hashes):
            short = "T-" + digest[: lengths[digest]]
            short_map[digest] = short
            reverse.setdefault(short, []).append(digest)
        collisions = [digests for digests in reverse.values() if len(digests) > 1]
        if not collisions:
            return short_map
        for digests in collisions:
            for digest in digests:
                lengths[digest] = min(len(digest), lengths[digest] + 8)
    return {digest: "T-" + digest for digest in text_hashes}


def _fence_for(text: str) -> str:
    longest = 0
    run = 0
    for char in text:
        if char == "`":
            run += 1
            longest = max(longest, run)
        else:
            run = 0
    return "`" * max(3, longest + 1)


def _md_cell(value: str) -> str:
    return value.replace("|", "\\|").replace("\n", " ")


def _source_url(ecosystem: str, entry: dict) -> str:
    repository = entry.get("repository")
    if isinstance(repository, str) and repository:
        return repository
    if ecosystem == "cargo":
        return f"https://crates.io/crates/{entry['name']}"
    return f"https://www.npmjs.com/package/{entry['name']}"


def _component_label(entry: dict) -> str:
    return f"`{entry['name']}` {entry['version']}"


def build_notices(cargo_inventory: dict, npm_inventory: dict, license_texts: dict) -> str:
    """Render THIRD-PARTY-NOTICES.md from validated caches."""
    if license_texts.get("schemaVersion") != 1:
        raise NoticeError("license-texts.json schemaVersion 不受支持")
    texts = license_texts.get("texts")
    components = license_texts.get("components")
    gaps = license_texts.get("gaps")
    if not isinstance(texts, dict) or not isinstance(components, dict) or not isinstance(gaps, dict):
        raise NoticeError("license-texts.json 缺少 texts/components/gaps")

    cargo_items = sorted(cargo_inventory.items(), key=lambda kv: (kv[1]["name"], kv[1]["version"]))
    npm_items = sorted(npm_inventory.items(), key=lambda kv: (kv[1]["name"], kv[1]["version"]))
    ordered: list[tuple[str, str, dict]] = []
    for key, entry in cargo_items:
        ordered.append(("cargo", key, entry))
    for key, entry in npm_items:
        ordered.append(("npm", key, entry))

    order_index = {f"{eco}:{key}": position for position, (eco, key, _entry) in enumerate(ordered)}

    # Validate component records and resolve texts.
    resolved: dict[str, list[str]] = {}
    gap_keys: list[str] = []
    for ecosystem, key, entry in ordered:
        ckey = f"{ecosystem}:{key}"
        record = components.get(ckey)
        if not isinstance(record, dict) or not isinstance(record.get("texts"), list):
            raise NoticeError(
                f"license-texts.json 缺少组件记录 {ckey}；缓存与锁文件不同步，请运行 python3 scripts/generate_sbom.py --refresh"
            )
        ids = [tid for tid in record["texts"] if isinstance(tid, str)]
        for tid in ids:
            meta = texts.get(tid)
            if not isinstance(meta, dict) or not isinstance(meta.get("text"), str):
                raise NoticeError(f"license-texts.json 缺少文本 {tid}（组件 {ckey}）")
        resolved[ckey] = ids
        if not ids:
            gap_keys.append(ckey)
    gap_keys.sort(key=lambda ckey: order_index.get(ckey, 10**9))
    unknown_gap_keys = [ckey for ckey in gaps if ckey not in resolved]
    if unknown_gap_keys:
        raise NoticeError(f"license-texts.json gaps 含未知组件: {', '.join(sorted(unknown_gap_keys)[:5])}")

    short_ids = _short_text_ids(list(texts))

    # Which components use each text (in index order).
    text_usage: dict[str, list[str]] = {tid: [] for tid in texts}
    for ecosystem, key, _entry in ordered:
        ckey = f"{ecosystem}:{key}"
        for tid in resolved[ckey]:
            text_usage[tid].append(ckey)

    # License evaluation summary (same shared policy as audit/SBOM).
    status_counts = {"allowed": 0, "review": 0, "blocked": 0, "unknown": 0}
    review_items: list[dict] = []
    for ecosystem, key, entry in ordered:
        evaluation = license_policy.evaluate_license(entry.get("license"))
        status_counts[evaluation.status] = status_counts.get(evaluation.status, 0) + 1
        if evaluation.unknown:
            status_counts["unknown"] += 1
        if evaluation.status == "review":
            review_items.append(
                {
                    "ecosystem": ecosystem,
                    "name": entry["name"],
                    "version": entry["version"],
                    "license": evaluation.license,
                    "reasons": list(evaluation.reasons),
                    "recommendation": evaluation.recommendation or "",
                }
            )

    total = len(ordered)
    cargo_count = len(cargo_items)
    npm_count = len(npm_items)
    npm_runtime = sum(1 for _k, entry in npm_items if entry.get("scope") == "runtime")
    npm_build = npm_count - npm_runtime
    covered = total - len(gap_keys)
    unique_text_count = len(texts)

    lines: list[str] = []
    add = lines.append

    add("# 第三方组件许可证通知（Third-Party Notices）")
    add("")
    add(f"- 应用：{common.APPLICATION_NAME} {common.DEFAULT_VERSION}")
    add(
        "- 应用自身许可证与版权声明：**Auronex Proprietary License（免费专有授权，Copyright (c) 2026 Wylnexus）**，"
        "全文见仓库根 `LICENSE`、`CLA.md`、`TRADEMARK.md`。本文件仅覆盖第三方开源组件，不包含也不代替应用自身许可证；"
        "第三方组件的许可证独立于应用自身许可证。"
    )
    add(
        "- 生成方式：由 `scripts/generate_notices.py` 从 `src-tauri/Cargo.lock`、`pnpm-lock.yaml` "
        "与 `scripts/data/` 缓存确定性生成（无时间戳）；请勿手工编辑本文件。"
    )
    add(
        "- 重新生成：`python3 scripts/generate_notices.py`（离线，只读缓存）。"
        "依赖升级后由维护者联网执行 `python3 scripts/generate_sbom.py --refresh` 刷新缓存，再重新生成本文件与 SBOM/审计。"
    )
    add(f"- 审计覆盖：Rust 外部包（`src-tauri/Cargo.lock`）{cargo_count} 个；npm 包（`pnpm-lock.yaml`）{npm_count} 个"
        f"（runtime {npm_runtime} 个、build {npm_build} 个）；合计 **{total}** 个组件。")
    add(
        f"- 文本覆盖：唯一许可证/通知文本 **{unique_text_count}** 份；已收录上游许可证/版权文本的组件 "
        f"**{covered}/{total}** 个；文本缺口 **{len(gap_keys)}** 个（见 §4，均如实列出，未编造文本）。"
    )
    add(
        f"- 许可证策略状态（与 `release/{common.DEFAULT_VERSION}/license-audit.json` 一致）："
        f"允许 {status_counts['allowed']} 个；复核 {status_counts['review']} 个（不阻断，见 §5）；"
        f"阻断 {status_counts['blocked']} 个；未知 {status_counts['unknown']} 个。"
    )
    add(
        "- 范围说明：Rust 依赖均标注 `runtime`，但 `Cargo.lock` 不区分 dev/build scope，"
        "因此 **Rust 集合包含编译期依赖**；npm 的 `build` 组件（构建工具链等）不随应用分发，"
        "为供应链完整一并列出并在索引中标注。"
    )
    add(
        "- 来源口径：上游未提供源码仓库 URL 时，使用 crates.io / npm 包页 URL 作为来源；"
        "许可证文本按上游发布包（本地 registry / node_modules / .crate / .tgz）中的 "
        "LICENSE/COPYING/NOTICE 原文去重收录，版权行保持原样。"
    )
    add("")

    # ------------------------------------------------------------------
    # 1. Component index
    # ------------------------------------------------------------------
    add("## 1. 组件索引")
    add("")
    add("“文本”列指向 §2 的许可证/通知文本编号（`T-<hash>`）；`缺口` 表示未取得上游文本，见 §4。")
    add("")
    add(
        f"### 1.1 Rust / crates.io 外部包（{cargo_count} 个；含编译期依赖，`Cargo.lock` 不区分 scope）"
    )
    add("")
    add("| 组件 | 许可证 | 来源 URL | 文本 |")
    add("| --- | --- | --- | --- |")
    for key, entry in cargo_items:
        ckey = f"cargo:{key}"
        ids = resolved[ckey]
        text_cell = ", ".join(short_ids[tid] for tid in ids) if ids else "缺口"
        license_cell = _md_cell(entry.get("license") or "（未声明）")
        add(
            f"| {_md_cell(_component_label(entry))} | {license_cell} | "
            f"{_md_cell(_source_url('cargo', entry))} | {text_cell} |"
        )
    add("")
    add(f"### 1.2 npm 包（{npm_count} 个；runtime {npm_runtime} 个、build {npm_build} 个）")
    add("")
    add("| 组件 | 范围 | 许可证 | 来源 URL | 文本 |")
    add("| --- | --- | --- | --- | --- |")
    for key, entry in npm_items:
        ckey = f"npm:{key}"
        ids = resolved[ckey]
        text_cell = ", ".join(short_ids[tid] for tid in ids) if ids else "缺口"
        license_cell = _md_cell(entry.get("license") or "（未声明）")
        scope = entry.get("scope", "build")
        add(
            f"| {_md_cell(_component_label(entry))} | {scope} | {license_cell} | "
            f"{_md_cell(_source_url('npm', entry))} | {text_cell} |"
        )
    add("")

    # ------------------------------------------------------------------
    # 2. License / notice texts
    # ------------------------------------------------------------------
    license_text_ids = [tid for tid in texts if texts[tid].get("kind") != "notice"]
    notice_text_ids = [tid for tid in texts if texts[tid].get("kind") == "notice"]

    def text_sort_key(tid: str):
        usages = text_usage.get(tid) or []
        min_index = min((order_index.get(ckey, 10**9) for ckey in usages), default=10**9)
        meta = texts[tid]
        source_file = meta.get("sourceFile", "")
        return (min_index, source_file, tid)

    license_text_ids.sort(key=text_sort_key)
    notice_text_ids.sort(key=text_sort_key)

    add("## 2. 许可证文本与版权声明")
    add("")
    add(
        "以下文本按上游发布包中的 LICENSE/COPYING/NOTICE（及其它许可证文件）原文去重收录；"
        "仅统一换行、行尾空白与首尾空行，不改动措辞或版权行。每个文本编号（`T-<hash>`）对应 §1 组件索引“文本”列中的引用。"
    )
    add("")

    def render_text_section(tid: str) -> None:
        meta = texts[tid]
        usages = text_usage.get(tid) or []
        source_file = meta.get("sourceFile", "LICENSE")
        short = short_ids[tid]
        add(f"### {short}（源文件：`{source_file}`；适用于 {len(usages)} 个组件）")
        add("")
        if len(usages) <= 25:
            labels = []
            for ckey in usages:
                position = order_index.get(ckey)
                if position is None:
                    continue
                _eco, _key, entry = ordered[position]
                labels.append(_component_label(entry))
            add("适用组件：" + "、".join(labels))
        else:
            add(
                f"适用组件：见 §1 组件索引“文本”列包含 `{short}` 的 {len(usages)} 个组件"
                "（按 Rust / npm 分组并按名称排序）。"
            )
        add("")
        body = meta["text"].rstrip("\n")
        fence = _fence_for(body)
        add(f"{fence}text")
        add(body)
        add(fence)
        add("")

    add(f"### 2.1 许可证文本（{len(license_text_ids)} 份）")
    add("")
    if not license_text_ids:
        add("（无）")
        add("")
    for tid in license_text_ids:
        render_text_section(tid)

    if notice_text_ids:
        add(f"### 2.2 通知文本 / NOTICE（{len(notice_text_ids)} 份）")
        add("")
        for tid in notice_text_ids:
            render_text_section(tid)

    # ------------------------------------------------------------------
    # 3. Coverage / dedup summary
    # ------------------------------------------------------------------
    add("## 3. 文本覆盖与去重说明")
    add("")
    add(
        f"- 本次快照共收录上游许可证/通知文本 **{unique_text_count}** 份（按规范化原文的 SHA-256 去重）；"
        f"**{covered}/{total}** 个组件已收录至少一份上游文本，**{len(gap_keys)}** 个组件未取得文本（见 §4）。"
    )
    add(
        "- 同一文本被多个组件使用时只收录一次，并在 §1 组件索引的“文本”列以相同 `T-<hash>` 引用；"
        "原始版权行、许可证措辞与 NOTICE 内容保持上游原样（仅统一换行与行尾空白）。"
    )
    add(
        "- 双许可/多许可组件（如 `MIT OR Apache-2.0`、`Apache-2.0 WITH LLVM-exception` 等）会同时引用随包分发的多份文本；"
        "消费侧按 §5 建议选择宽松分支或满足全部必选许可义务。"
    )
    add(
        "- 缺口不等于无许可证：这些组件在 Cargo.toml / package.json / registry 元数据中声明了许可证，"
        "但上游发布包未随附 LICENSE/COPYING/NOTICE 文件；本文件不编造或替代原文，仅列出声明许可与来源 URL。"
    )
    add("")

    # ------------------------------------------------------------------
    # 4. Gap list
    # ------------------------------------------------------------------
    add("## 4. 缺口清单（未取得上游许可证文本的组件）")
    add("")
    if not gap_keys:
        add("（无）")
        add("")
    else:
        add(
            f"以下 {len(gap_keys)} 个组件声明了许可证，但上游发布包中未随附 LICENSE/COPYING/NOTICE 文件，"
            "或 tarball 下载/提取失败（已重试 2 次）。为避免误导，本文件不编造或替代许可证文本；"
            "请以组件声明的许可证与来源 URL 所列上游仓库为准。"
        )
        add("")
        add("| 组件 | 生态 | 许可证 | 来源 URL | 原因 |")
        add("| --- | --- | --- | --- | --- |")
        for ckey in gap_keys:
            eco, key = ckey.split(":", 1)
            entry = cargo_inventory[key] if eco == "cargo" else npm_inventory[key]
            gap = gaps.get(ckey) if isinstance(gaps.get(ckey), dict) else {}
            reason_code = gap.get("reason") if isinstance(gap.get("reason"), str) else "unknown"
            reason = GAP_REASON_TEXT.get(reason_code, "未取得上游许可证文本")
            add(
                f"| {_md_cell(_component_label(entry))} | {eco} | "
                f"{_md_cell(entry.get('license') or '（未声明）')} | "
                f"{_md_cell(_source_url(eco, entry))} | {reason} |"
            )
        add("")

    # ------------------------------------------------------------------
    # 5. Compliance notes
    # ------------------------------------------------------------------
    add("## 5. 合规提示与消费侧选择")
    add("")
    add(
        f"- 复核项（{len(review_items)} 个，不阻断）：`AND` 组合须同时满足；`WITH` 例外须保留例外声明；"
        "多于两个 `OR` 分支、可选 LGPL/强 copyleft 分支建议选择宽松分支；`MPL-2.0` 需保留版权与许可证声明。"
        f"逐条原因与建议见 `release/{common.DEFAULT_VERSION}/license-audit.json` 的 `review` 列表与 `docs/LICENSE_AUDIT.md`。"
    )
    if review_items:
        add("")
        add("| 组件 | 生态 | 许可证 | 复核原因 | 消费侧建议 |")
        add("| --- | --- | --- | --- | --- |")
        for item in review_items:
            label = _component_label({"name": item["name"], "version": item["version"]})
            add(
                f"| {_md_cell(label)} | {item['ecosystem']} | "
                f"{_md_cell(item['license'] or '（未声明）')} | {_md_cell('；'.join(item['reasons']))} | "
                f"{_md_cell(item['recommendation'])} |"
            )
        add("")
    add(
        "- `MPL-2.0`：按文件级弱 copyleft 允许，但保留版权与许可证声明；如修改受 MPL-2.0 覆盖的文件，"
        "需按 MPL-2.0 披露对应源码。"
    )
    add(
        "- 强 copyleft（GPL/AGPL/SSPL 等）与未知/缺失许可证在本策略下阻断发布；当前快照无阻断项。"
        "该策略为候选政策，待 Q-05/Q-15 法律与负责人确认（见 `docs/ADR/ADR-009-sbom-license-policy.md`）。"
    )
    add(
        "- 应用自身许可证为 Auronex Proprietary License（免费专有授权，见根 `LICENSE`，Copyright (c) 2026 Wylnexus）；"
        "本通知与 SBOM、许可证审计随版本归档（PRD §15、RELEASE §6/§10）。"
    )
    add("")

    return "\n".join(lines) + "\n"


def first_difference(expected: str, actual: str) -> str:
    expected_lines = expected.splitlines()
    actual_lines = actual.splitlines()
    limit = min(len(expected_lines), len(actual_lines))
    for index in range(limit):
        if expected_lines[index] != actual_lines[index]:
            return (
                f"第 {index + 1} 行不同：期望 {expected_lines[index][:100]!r}，"
                f"实际 {actual_lines[index][:100]!r}"
            )
    if len(expected_lines) != len(actual_lines):
        return f"行数不同：期望 {len(expected_lines)} 行，实际 {len(actual_lines)} 行"
    return "仅末尾换行不同"


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Generate THIRD-PARTY-NOTICES.md from cached inventory and license texts.")
    parser.add_argument("--output", default=None, help="output path (default: THIRD-PARTY-NOTICES.md)")
    parser.add_argument("--data-dir", default=None, help="cache directory (default: scripts/data)")
    parser.add_argument("--check", action="store_true", help="compare generated content with the committed file (offline)")
    return parser


def main(argv: list[str] | None = None, repo_root: Path | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    root = Path(repo_root) if repo_root is not None else common.REPO_ROOT
    data_dir = Path(args.data_dir) if args.data_dir else root / common.DEFAULT_DATA_DIR_REL
    output_path = Path(args.output) if args.output else root / common.DEFAULT_NOTICES_REL

    try:
        cargo_inventory = _load_json(data_dir, "cargo-inventory.json")
        npm_inventory = _load_json(data_dir, "npm-inventory.json")
        license_texts = _load_json(data_dir, "license-texts.json")
        content = build_notices(cargo_inventory, npm_inventory, license_texts)
    except NoticeError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    if args.check:
        if not output_path.is_file():
            print(f"[FAIL] 通知文件缺失: {common.relative_display(output_path, root)}；请运行 python3 scripts/generate_notices.py", file=sys.stderr)
            return 1
        try:
            actual = output_path.read_text(encoding="utf-8")
        except OSError as exc:
            print(f"ERROR: 无法读取 {output_path}: {exc}", file=sys.stderr)
            return 1
        if actual != content:
            expected_bytes = len(content.encode("utf-8"))
            actual_bytes = len(actual.encode("utf-8"))
            print(
                f"[FAIL] THIRD-PARTY-NOTICES.md 与缓存不一致: {first_difference(content, actual)}；"
                f"大小 期望 {expected_bytes} bytes / 实际 {actual_bytes} bytes",
                file=sys.stderr,
            )
            print("  请运行 python3 scripts/generate_notices.py 重新生成并提交", file=sys.stderr)
            return 1
        print(f"[PASS] THIRD-PARTY-NOTICES.md 与缓存同步 ({len(content.encode('utf-8'))} bytes)")
        return 0

    common.atomic_write_text(output_path, content)
    size = len(content.encode("utf-8"))
    print(f"[OK] 已写入 {common.relative_display(output_path, root)} ({size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
