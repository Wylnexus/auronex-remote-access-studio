#!/usr/bin/env python3
"""Independently re-check license policy from the SBOM and cross-check the audit.

Usage:
    python3 scripts/check_licenses.py [--sbom release/0.1.0/sbom.cdx.json]
        [--audit release/0.1.0/license-audit.json] [--json-out PATH]

This script does not trust ``license-audit.json``: it parses each SBOM
component's ``licenses`` entry, re-applies the centralized policy from
``license_policy.py``, and only then compares the recomputed summary / blocked /
review / licenseCounts with the audit file.  Any drift between the SBOM and the
audit is a failure.

Exit codes:
    0  no blocked/unknown components and the audit is consistent (if present)
    1  blocked/unknown component, invalid/missing SBOM, audit drift or IO error
    2  invalid command-line arguments
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

_SCRIPT_DIR = Path(__file__).resolve().parent
if str(_SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(_SCRIPT_DIR))

import license_common as common  # noqa: E402
import license_policy  # noqa: E402


class SbomError(RuntimeError):
    """Raised when the SBOM cannot be parsed or is structurally invalid."""


def component_license_expression(component: dict) -> str | None:
    """Extract a single policy-evaluable expression from CycloneDX ``licenses``."""
    licenses = component.get("licenses")
    if not isinstance(licenses, list) or not licenses:
        return None
    parts: list[str] = []
    for entry in licenses:
        if not isinstance(entry, dict):
            continue
        expression = entry.get("expression")
        if isinstance(expression, str) and expression.strip():
            parts.append(expression.strip())
            continue
        license_obj = entry.get("license")
        if isinstance(license_obj, dict):
            value = license_obj.get("id") or license_obj.get("name")
            if isinstance(value, str) and value.strip():
                parts.append(value.strip())
    if not parts:
        return None
    if len(parts) == 1:
        return parts[0]
    # CycloneDX lists multiple license objects when all of them apply.
    return " AND ".join(f"({part})" for part in parts)


def _component_ecosystem(component: dict) -> str | None:
    properties = component.get("properties")
    if isinstance(properties, list):
        for prop in properties:
            if isinstance(prop, dict) and prop.get("name") == "auronex:ecosystem":
                value = prop.get("value")
                if value in ("cargo", "npm"):
                    return value
    purl = component.get("purl")
    if isinstance(purl, str):
        if purl.startswith("pkg:cargo/"):
            return "cargo"
        if purl.startswith("pkg:npm/"):
            return "npm"
    return None


def evaluate_sbom(sbom: dict) -> dict:
    """Parse SBOM components and recompute the audit view from them."""
    if not isinstance(sbom, dict):
        raise SbomError("SBOM 根节点不是 JSON 对象")
    if sbom.get("bomFormat") != "CycloneDX":
        raise SbomError(f"bomFormat 应为 CycloneDX，实际为 {sbom.get('bomFormat')!r}")
    if sbom.get("specVersion") != "1.5":
        raise SbomError(f"specVersion 应为 1.5，实际为 {sbom.get('specVersion')!r}")
    metadata = sbom.get("metadata")
    if not isinstance(metadata, dict):
        raise SbomError("SBOM 缺少 metadata")
    app_component = metadata.get("component")
    if not isinstance(app_component, dict) or not isinstance(app_component.get("version"), str):
        raise SbomError("SBOM metadata.component.version 缺失")
    components = sbom.get("components")
    if not isinstance(components, list) or not components:
        raise SbomError("SBOM components 缺失或为空")

    records: list[dict] = []
    seen_refs: set[str] = set()
    seen_keys: set[tuple[str, str, str]] = set()
    for index, component in enumerate(components):
        if not isinstance(component, dict):
            raise SbomError(f"components[{index}] 不是 JSON 对象")
        name = component.get("name")
        version = component.get("version")
        purl = component.get("purl")
        if not isinstance(name, str) or not name or not isinstance(version, str) or not version:
            raise SbomError(f"components[{index}] 缺少 name/version")
        if not isinstance(purl, str) or not purl:
            raise SbomError(f"components[{index}] 缺少 purl")
        ref = component.get("bom-ref")
        if isinstance(ref, str):
            if ref in seen_refs:
                raise SbomError(f"SBOM 中 bom-ref 重复: {ref}")
            seen_refs.add(ref)
        ecosystem = _component_ecosystem(component)
        if ecosystem is None:
            raise SbomError(f"components[{index}] ({name} {version}) 无法判定生态（缺 auronex:ecosystem / purl）")
        key = (ecosystem, name, version)
        if key in seen_keys:
            raise SbomError(f"SBOM 中组件重复: {ecosystem} {name} {version}")
        seen_keys.add(key)
        raw = component_license_expression(component)
        records.append({"ecosystem": ecosystem, "name": name, "version": version, "raw": raw})

    records.sort(key=lambda item: (item["ecosystem"], item["name"], item["version"]))

    statuses: dict[str, list[dict]] = {"allowed": [], "review": [], "blocked": []}
    blocked: list[dict] = []
    review: list[dict] = []
    unknown_count = 0
    license_counts: dict[str, int] = {}
    license_counts_by_eco: dict[str, dict[str, int]] = {"cargo": {}, "npm": {}}
    counts = {"cargo": 0, "npm": 0}

    for record in records:
        ecosystem = record["ecosystem"]
        counts[ecosystem] = counts.get(ecosystem, 0) + 1
        evaluation = license_policy.evaluate_license(record["raw"])
        raw_key = evaluation.license if evaluation.license is not None else "<missing>"
        license_counts[raw_key] = license_counts.get(raw_key, 0) + 1
        eco_counts = license_counts_by_eco.setdefault(ecosystem, {})
        eco_counts[raw_key] = eco_counts.get(raw_key, 0) + 1
        if evaluation.unknown:
            unknown_count += 1
        base = {
            "name": record["name"],
            "version": record["version"],
            "ecosystem": ecosystem,
            "license": evaluation.license,
        }
        if evaluation.status == "allowed":
            statuses["allowed"].append(base)
        elif evaluation.status == "review":
            item = dict(base)
            item.update(evaluation.to_review_entry())
            item["status"] = "review"
            review.append(item)
        else:
            item = dict(base)
            item["reason"] = "；".join(evaluation.reasons)
            item["reasons"] = list(evaluation.reasons)
            item["status"] = "blocked"
            if evaluation.unknown:
                item["unknown"] = True
            blocked.append(item)

    review.sort(key=lambda item: (item["ecosystem"], item["name"], item["version"]))
    blocked.sort(key=lambda item: (item["ecosystem"], item["name"], item["version"]))
    summary = {
        "total": len(records),
        "cargo": counts.get("cargo", 0),
        "npm": counts.get("npm", 0),
        "allowed": len(statuses["allowed"]),
        "review": len(review),
        "blocked": len(blocked),
        "unknown": unknown_count,
    }
    result = {
        "schemaVersion": 1,
        "version": app_component["version"],
        "summary": summary,
        "blocked": blocked,
        "review": review,
        "licenseCounts": dict(sorted(license_counts.items())),
        "licenseCountsByEcosystem": {
            eco: dict(sorted(values.items())) for eco, values in sorted(license_counts_by_eco.items())
        },
    }
    return result


def compare_with_audit(computed: dict, audit: dict) -> tuple[list[str], int]:
    """Compare the recomputed view with the audit file; returns (lines, count)."""
    if not isinstance(audit, dict):
        return ["audit: 根节点不是 JSON 对象"], 1
    expected: dict = {
        "schemaVersion": 1,
        "version": computed["version"],
        "application": common.APPLICATION_NAME,
        "policy": license_policy.policy_document(),
        "summary": computed["summary"],
        "blocked": computed["blocked"],
        "review": computed["review"],
        "licenseCounts": computed["licenseCounts"],
    }
    if "licenseCountsByEcosystem" in audit:
        expected["licenseCountsByEcosystem"] = computed["licenseCountsByEcosystem"]
    diffs: list[str] = []
    for key in ("schemaVersion", "version", "application", "policy", "summary", "blocked", "review", "licenseCounts"):
        if key not in audit:
            diffs.append(f"{key}: audit 文件缺少该字段")
            continue
        lines, total = common.diff_documents({key: expected[key]}, {key: audit[key]}, max_diffs=25)
        if total:
            diffs.extend(lines)
            if total > len(lines):
                diffs.append(f"{key}: 其余 {total - len(lines)} 处差异略")
    if "licenseCountsByEcosystem" in audit:
        lines, total = common.diff_documents(
            {"licenseCountsByEcosystem": computed["licenseCountsByEcosystem"]},
            {"licenseCountsByEcosystem": audit["licenseCountsByEcosystem"]},
            max_diffs=25,
        )
        if total:
            diffs.extend(lines)

    # Cross-check audit.inputs when present.
    inputs = audit.get("inputs")
    if isinstance(inputs, dict):
        if "cargoExternalPackages" in inputs and inputs["cargoExternalPackages"] != computed["summary"]["cargo"]:
            diffs.append(
                f"inputs.cargoExternalPackages: expected {computed['summary']['cargo']}, actual {inputs['cargoExternalPackages']}"
            )
        if "npmPackages" in inputs and inputs["npmPackages"] != computed["summary"]["npm"]:
            diffs.append(
                f"inputs.npmPackages: expected {computed['summary']['npm']}, actual {inputs['npmPackages']}"
            )
    return diffs[:40], len(diffs)


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Independently verify license policy from the SBOM against the audit.")
    parser.add_argument("--sbom", default=None, help="SBOM path (default: release/0.1.0/sbom.cdx.json)")
    parser.add_argument("--audit", default=None, help="audit path (default: release/0.1.0/license-audit.json if present)")
    parser.add_argument("--json-out", default=None, help="write machine-readable result JSON to PATH")
    return parser


def main(argv: list[str] | None = None, repo_root: Path | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    root = Path(repo_root) if repo_root is not None else common.REPO_ROOT
    sbom_path = Path(args.sbom) if args.sbom else root / "release" / common.DEFAULT_VERSION / "sbom.cdx.json"
    default_audit = root / "release" / common.DEFAULT_VERSION / "license-audit.json"
    audit_required = args.audit is not None
    audit_path = Path(args.audit) if args.audit is not None else default_audit

    if not sbom_path.is_file():
        print(f"ERROR: SBOM 不存在: {sbom_path}", file=sys.stderr)
        return 1
    try:
        sbom = json.loads(sbom_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        print(f"ERROR: SBOM 无法读取或不是合法 JSON: {exc}", file=sys.stderr)
        return 1
    try:
        computed = evaluate_sbom(sbom)
    except SbomError as exc:
        print(f"ERROR: SBOM 非法: {exc}", file=sys.stderr)
        return 1

    audit_mismatches: list[str] = []
    audit_checked = False
    audit_diff_total = 0
    if audit_path.is_file():
        audit_checked = True
        try:
            audit = json.loads(audit_path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            print(f"ERROR: 审计文件无法读取或不是合法 JSON: {exc}", file=sys.stderr)
            return 1
        audit_mismatches, audit_diff_total = compare_with_audit(computed, audit)
    elif audit_required:
        print(f"ERROR: 审计文件不存在: {audit_path}", file=sys.stderr)
        return 1

    summary = computed["summary"]
    failed = False
    print(
        f"License check: components={summary['total']} "
        f"(cargo={summary['cargo']}, npm={summary['npm']}), "
        f"allowed={summary['allowed']}, review={summary['review']}, "
        f"blocked={summary['blocked']}, unknown={summary['unknown']}"
    )
    if summary["review"]:
        print(f"  review (non-blocking): {summary['review']} 项，消费侧选择建议详见 license-audit.json")
    if summary["blocked"] or summary["unknown"]:
        failed = True
        for item in computed["blocked"]:
            print(
                f"  [BLOCKED] {item['ecosystem']} {item['name']} {item['version']} "
                f"[{item['license']}]: {item['reason']}",
                file=sys.stderr,
            )
    if audit_checked:
        if audit_mismatches:
            failed = True
            print(
                f"  [FAIL] 审计文件与 SBOM 重算结果不一致 ({audit_diff_total} 处差异):",
                file=sys.stderr,
            )
            for line in audit_mismatches:
                print(f"    - {line}", file=sys.stderr)
            print("  请运行 python3 scripts/generate_sbom.py 重新生成 SBOM 与审计", file=sys.stderr)
        else:
            print("  audit: consistent with SBOM")
    else:
        print("  audit: 未提供且默认路径不存在，跳过一致性校验")

    status = "pass" if not failed else "fail"
    if args.json_out:
        result = {
            "schemaVersion": 1,
            "status": status,
            "summary": summary,
            "blocked": computed["blocked"],
            "review": computed["review"],
            "licenseCounts": computed["licenseCounts"],
            "licenseCountsByEcosystem": computed["licenseCountsByEcosystem"],
            "auditChecked": audit_checked,
            "consistentWithAudit": audit_checked and not audit_mismatches,
            "auditMismatches": audit_mismatches,
        }
        try:
            common.write_json(Path(args.json_out), result, sort_keys=False)
        except OSError as exc:
            print(f"ERROR: 写入 --json-out 失败: {exc}", file=sys.stderr)
            return 1

    if failed:
        print("[FAIL] 许可证检查未通过", file=sys.stderr)
        return 1
    print("[PASS] 许可证检查通过（无阻断、无未知许可证，审计与 SBOM 一致）")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
