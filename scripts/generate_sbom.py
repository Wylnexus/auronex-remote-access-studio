#!/usr/bin/env python3
"""Generate the CycloneDX 1.5 SBOM and license audit for a release.

Usage:
    python3 scripts/generate_sbom.py [--version 0.1.0] [--timestamp ISO8601]
        [--output release/0.1.0/sbom.cdx.json]
        [--audit-output release/0.1.0/license-audit.json]
        [--data-dir scripts/data] [--refresh] [--check]

Offline (default) and ``--check`` only use the Python standard library and the
committed caches under ``scripts/data/`` plus the two lockfiles.  ``--refresh``
is the only mode that uses the network (and PyYAML for pnpm-lock.yaml); it
rebuilds the caches and then writes the SBOM/audit.

Exit codes:
    0  SBOM/audit generated (or in sync for --check) and no blocked licenses
    1  blocked license(s), drifted/missing output or cache, I/O error
    2  invalid command-line arguments
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

_SCRIPT_DIR = Path(__file__).resolve().parent
if str(_SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(_SCRIPT_DIR))

import license_common as common  # noqa: E402
import license_refresh  # noqa: E402


def _utc_now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def resolve_timestamp(repo_root: Path, explicit: str | None = None) -> str:
    """Resolve the SBOM timestamp: --timestamp > SOURCE_DATE_EPOCH > git HEAD > now."""
    if explicit:
        value = explicit.strip()
        if value:
            return value
    epoch = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch:
        try:
            seconds = int(epoch.strip())
        except ValueError:
            print(f"WARN: ignoring invalid SOURCE_DATE_EPOCH={epoch!r}", file=sys.stderr)
        else:
            return datetime.fromtimestamp(seconds, tz=timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    try:
        completed = subprocess.run(
            ["git", "-C", str(repo_root), "show", "-s", "--format=%cI", "HEAD"],
            check=False,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=10,
        )
        if completed.returncode == 0 and completed.stdout.strip():
            return completed.stdout.strip().splitlines()[0]
    except (OSError, subprocess.SubprocessError):
        pass
    return _utc_now()


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Generate CycloneDX 1.5 SBOM + license audit from lockfiles and cached inventory.",
    )
    parser.add_argument("--version", default=common.DEFAULT_VERSION, help="release version (default: 0.1.0)")
    parser.add_argument("--timestamp", default=None, help="ISO-8601 timestamp (default: SOURCE_DATE_EPOCH or git HEAD date)")
    parser.add_argument("--output", default=None, help="SBOM output path (default: release/<version>/sbom.cdx.json)")
    parser.add_argument("--audit-output", default=None, help="audit output path (default: release/<version>/license-audit.json)")
    parser.add_argument("--data-dir", default=None, help="cache directory (default: scripts/data)")
    parser.add_argument("--refresh", action="store_true", help="refresh caches from crates.io/npm registry (network; needs PyYAML)")
    parser.add_argument("--check", action="store_true", help="regenerate in memory and compare with committed files (offline)")
    return parser


def _display(path: Path, repo_root: Path) -> str:
    return common.relative_display(path, repo_root)


def main(argv: list[str] | None = None, repo_root: Path | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    root = Path(repo_root) if repo_root is not None else common.REPO_ROOT
    version = args.version.strip()
    if not version:
        print("ERROR: --version must not be empty", file=sys.stderr)
        return 2

    data_dir = Path(args.data_dir) if args.data_dir else root / common.DEFAULT_DATA_DIR_REL
    sbom_path = Path(args.output) if args.output else root / "release" / version / "sbom.cdx.json"
    audit_path = (
        Path(args.audit_output) if args.audit_output else root / "release" / version / "license-audit.json"
    )

    if args.refresh:
        try:
            result = license_refresh.refresh_caches(root, data_dir)
        except license_refresh.RefreshError as exc:
            print(f"ERROR: {exc}", file=sys.stderr)
            return 1
        except (OSError, ValueError) as exc:
            print(f"ERROR: 刷新缓存失败: {exc}", file=sys.stderr)
            return 1
        coverage = result["coverage"]
        print(
            f"[refresh] cargo={len(result['cargo_inventory'])}, npm={len(result['npm_inventory'])}, "
            f"texts={coverage['uniqueTexts']}, covered={coverage['covered']}/{coverage['total']}, gaps={coverage['gaps']}"
        )

    try:
        cache = common.load_cache(root, data_dir)
    except common.CacheError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    timestamp = resolve_timestamp(root, args.timestamp)
    sbom = common.build_sbom(version, timestamp, cache)
    audit = common.build_audit(version, timestamp, cache)
    summary = audit["summary"]

    if args.check:
        failed = False
        for path, expected, ignore_paths, label in (
            (sbom_path, sbom, (("metadata", "timestamp"),), "SBOM"),
            (audit_path, audit, (("generatedAt",),), "license audit"),
        ):
            if not path.is_file():
                print(f"[FAIL] {label} 文件缺失: {_display(path, root)}；请运行 python3 scripts/generate_sbom.py 生成", file=sys.stderr)
                failed = True
                continue
            try:
                actual = common.read_json(path, label)
            except common.InputError as exc:
                print(f"[FAIL] {exc}", file=sys.stderr)
                failed = True
                continue
            lines, total = common.diff_documents(expected, actual, ignore_paths=ignore_paths)
            if total:
                failed = True
                print(f"[FAIL] {label} 与缓存/锁文件不一致 ({_display(path, root)}，{total} 处差异):", file=sys.stderr)
                for line in lines:
                    print(f"  - {line}", file=sys.stderr)
                if total > len(lines):
                    print(f"  ... 其余 {total - len(lines)} 处略", file=sys.stderr)
                print("  请运行 python3 scripts/generate_sbom.py 重新生成并提交", file=sys.stderr)
        if summary["blocked"] or summary["unknown"]:
            print(
                f"[FAIL] 许可证审计存在阻断/未知项: blocked={summary['blocked']}, unknown={summary['unknown']}",
                file=sys.stderr,
            )
            failed = True
        if failed:
            return 1
        print(
            f"[PASS] SBOM 与审计同步: components={summary['total']} "
            f"(cargo={summary['cargo']}, npm={summary['npm']}), "
            f"allowed={summary['allowed']}, review={summary['review']}, blocked={summary['blocked']}, "
            f"unknown={summary['unknown']}"
        )
        return 0

    common.write_json(sbom_path, sbom, sort_keys=False)
    common.write_json(audit_path, audit, sort_keys=False)
    print(
        f"[OK] 已写入 SBOM: {_display(sbom_path, root)} ({sbom_path.stat().st_size} bytes); "
        f"组件={summary['total']} (cargo={summary['cargo']}, npm={summary['npm']})"
    )
    print(
        f"[OK] 已写入审计: {_display(audit_path, root)} "
        f"(allowed={summary['allowed']}, review={summary['review']}, blocked={summary['blocked']}, "
        f"unknown={summary['unknown']})"
    )
    if summary["review"]:
        print(f"[INFO] 复核项（不阻断）: {summary['review']} 个；详见 license-audit.json 的 review 列表")
    if summary["blocked"] or summary["unknown"]:
        print(
            f"[FAIL] 许可证策略阻断: blocked={summary['blocked']}, unknown={summary['unknown']}；"
            "详见 license-audit.json 的 blocked 列表",
            file=sys.stderr,
        )
        for item in audit["blocked"][:10]:
            print(
                f"  - {item['ecosystem']} {item['name']} {item['version']} [{item['license']}]: {item['reason']}",
                file=sys.stderr,
            )
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
