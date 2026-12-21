#!/usr/bin/env python3
"""Measure real release artifacts and enforce the 50 MB hard gate.

Usage:
    python3 scripts/check_package_size.py FILE [FILE ...] [--unit MB|MiB] [--limit N]

Rules (docs/RELEASE.md §4):
- Measure the final deliverable file bytes, not install directory size.
- Each package is measured independently; no averaging.
- The unit convention (MB=10^6 bytes or MiB=2^20 bytes) must be fixed before
  the first official release; it is a parameter here, not a silent assumption.
- Exit code 0 = all packages pass, 1 = at least one exceeds the limit or an
  input is missing, 2 = invalid arguments.
"""

from __future__ import annotations

import argparse
import os
import sys
from dataclasses import dataclass

SUPPORTED_SUFFIXES = (".dmg", ".msi", ".deb", ".rpm")
DEFAULT_LIMIT = 50


@dataclass(frozen=True)
class Result:
    path: str
    bytes: int
    limit_bytes: int
    passed: bool


def limit_bytes(limit_value: float, unit: str) -> int:
    multiplier = 1_000_000 if unit == "MB" else 1024 * 1024
    return int(limit_value * multiplier)


def package_kind(path: str) -> str:
    lower = path.lower()
    for suffix in SUPPORTED_SUFFIXES:
        if lower.endswith(suffix):
            return suffix[1:]
    return "unknown"


def check_file(path: str, limit_value: float, unit: str) -> Result:
    threshold = limit_bytes(limit_value, unit)
    if not os.path.isfile(path):
        raise FileNotFoundError(f"artifact not found: {path}")
    size = os.path.getsize(path)
    return Result(path=path, bytes=size, limit_bytes=threshold, passed=size <= threshold)


def human(nbytes: int) -> str:
    return f"{nbytes:,} bytes"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="+", help="final release artifacts to check")
    parser.add_argument("--unit", choices=["MB", "MiB"], default="MB",
                        help="unit convention; must be fixed before first release (default: MB)")
    parser.add_argument("--limit", type=float, default=DEFAULT_LIMIT,
                        help=f"numeric limit in the chosen unit (default: {DEFAULT_LIMIT})")
    args = parser.parse_args(argv)

    if args.limit <= 0:
        print("ERROR: --limit must be positive", file=sys.stderr)
        return 2

    results: list[Result] = []
    failed = False
    for path in args.files:
        kind = package_kind(path)
        if kind == "unknown":
            print(f"ERROR: unsupported package type: {path}", file=sys.stderr)
            return 2
        try:
            result = check_file(path, args.limit, args.unit)
        except OSError as exc:
            print(f"ERROR: {exc}", file=sys.stderr)
            return 1
        results.append(result)
        status = "PASS" if result.passed else "FAIL"
        print(f"[{status}] {kind:4s} {path}: {human(result.bytes)} / {human(result.limit_bytes)} ({args.unit})")

    if not results:
        print("ERROR: no artifacts measured", file=sys.stderr)
        return 1

    if any(not r.passed for r in results):
        print("PACKAGE SIZE GATE FAILED", file=sys.stderr)
        return 1

    print("PACKAGE SIZE GATE PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
