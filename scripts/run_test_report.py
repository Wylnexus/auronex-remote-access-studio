#!/usr/bin/env python3
"""Run the Rust, frontend, and script test suites and emit test-report.json.

Usage:
    python3 scripts/run_test_report.py \\
      [--output PATH] [--version 0.1.0] [--commit SHA] [--pnpm CMD]

Suites (run sequentially from the repository root derived from this script):
1. rust-unit:      cargo test --manifest-path src-tauri/Cargo.toml --locked --workspace (timeout 1800s)
2. frontend-unit:  <pnpm> test                                      (timeout 600s)
3. scripts-unit:   python3 -m unittest discover -s scripts/tests    (timeout 600s)

``--locked`` prevents cargo from silently rewriting Cargo.lock during CI test
runs (the lockfile is checked in and must stay fixed for reproducible builds).

``--pnpm`` (or env ``PNPM``) overrides the pnpm executable/command; e.g.
``--pnpm /tmp/dshbin/pnpm`` for a local install. Each command's stdout+stderr
is captured, printed, and parsed:
- cargo: sums every ``test result: (ok|FAILED). N passed; N failed; N ignored``
  line (multiple test binaries/doctests); any non-ok result or non-zero exit
  fails the suite.
- vitest: parses the final ``Tests  ... (N)`` summary, e.g.
  ``Tests  340 passed (340)`` or ``Tests  1 failed | 338 passed (339)``;
  skipped/todo counts are recorded as ignored.
- unittest: parses ``Ran N tests`` plus ``OK``/``FAILED (...)``;
  failures+errors (+ unexpected successes) count as failed, skipped as ignored.

Output schema (schemaVersion 1):
    {version, commit, generatedAt, platform:{system,release,machine},
     [ci:{runId, runAttempt, workflow}],
     suites:[{id, command, exitCode, status, passed, failed, ignored,
              durationMs, failedCases, failedCasesTruncated, [error]}],
     summary:{passed, failed, ignored, total,
              failedCases, failedCasesTruncated}, allPassed}

``ci`` is included only when GitHub Actions environment variables are present
(``GITHUB_RUN_ID`` -> int runId, ``GITHUB_RUN_ATTEMPT`` -> int runAttempt,
``GITHUB_WORKFLOW`` -> workflow; each key is emitted only when available).

``failedCases`` lists failed-test identifiers parsed from the suite output
(cargo ``test <path> ... FAILED``; vitest ``FAIL  <file> > <name>`` and
``× <name>``; unittest ``FAIL: <name>`` / ``ERROR: <name>``), deduplicated in
output order and capped at ``MAX_FAILED_CASES`` (200) per suite;
``failedCasesTruncated`` marks that the cap was hit. Passing suites record an
empty array. ``summary.failedCases`` is the total number of recorded
identifiers and ``summary.failedCasesTruncated`` is true if any suite was
truncated. These fields are additive: older consumers that ignore unknown
fields keep working.

The report is written even when a suite fails. A suite that exits non-zero,
times out, or records zero passing tests fails; any failing suite makes
``allPassed`` false and the script exits 1. All suites run so the report is
complete; the default output is ``build-artifacts/test-report.json``
(directories are created automatically). Exit codes: 0 all passed, 1 any
suite failed, 2 invalid arguments.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import shlex
import subprocess
import sys
import time
from typing import Any, Callable, Dict, List, Optional, Sequence, Tuple

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from release_common import DEFAULT_VERSION, dump_json, default_repo_root, now_iso  # noqa: E402

SCHEMA_VERSION = 1
DEFAULT_OUTPUT = "build-artifacts/test-report.json"

RUST_SUITE_ID = "rust-unit"
FRONTEND_SUITE_ID = "frontend-unit"
SCRIPTS_SUITE_ID = "scripts-unit"

DEFAULT_TIMEOUTS: Dict[str, int] = {
    RUST_SUITE_ID: 1800,
    FRONTEND_SUITE_ID: 600,
    SCRIPTS_SUITE_ID: 600,
}

# ``--locked`` keeps CI from silently updating Cargo.lock.
CARGO_TEST_COMMAND: List[str] = [
    "cargo",
    "test",
    "--workspace",
    "--manifest-path",
    "src-tauri/Cargo.toml",
    "--locked",
]

ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")
CARGO_RESULT_RE = re.compile(
    r"test result: (ok|FAILED)\.\s+(\d+) passed;\s+(\d+) failed;\s+(\d+) ignored"
)
CARGO_FAILED_CASE_RE = re.compile(r"^test\s+(.+?)\s+\.\.\.\s+FAILED\s*$", re.MULTILINE)
VITEST_TESTS_LINE_RE = re.compile(r"^\s*Tests\s+(.+?)\s*\((\d+)\)\s*$", re.MULTILINE)
VITEST_COUNT_RE = re.compile(r"(\d+)\s+(passed|failed|skipped|todo)")
VITEST_FAIL_LINE_RE = re.compile(r"^\s*FAIL\s+(.+?)\s*$", re.MULTILINE)
VITEST_FAILURE_MARK_RE = re.compile(r"^\s*[×✗]\s+(.+?)\s*$", re.MULTILINE)
VITEST_DURATION_RE = re.compile(r"\s+\d+(?:\.\d+)?\s*m?s\s*$")
UNITTEST_RAN_RE = re.compile(r"^Ran (\d+) tests? in [\d.]+s\s*$", re.MULTILINE)
UNITTEST_STATUS_RE = re.compile(r"^(OK|FAILED)(?:\s*\((.*?)\))?\s*$", re.MULTILINE)
UNITTEST_DETAIL_RE = re.compile(
    r"(failures|errors|skipped|expected failures|unexpected successes)=(\d+)"
)
UNITTEST_FAILED_CASE_RE = re.compile(r"^(?:FAIL|ERROR):\s+(.+?)\s*$", re.MULTILINE)

MAX_FAILED_CASES = 200


def strip_ansi(text: str) -> str:
    return ANSI_RE.sub("", text or "")


def _dedupe_keep_order(values: Sequence[str]) -> List[str]:
    seen = set()
    result: List[str] = []
    for value in values:
        text = str(value).strip()
        if text and text not in seen:
            seen.add(text)
            result.append(text)
    return result


def _finalize_failed_cases(values: Sequence[str]) -> Tuple[List[str], bool]:
    """Dedupe failed-case identifiers and cap them at MAX_FAILED_CASES."""
    deduped = _dedupe_keep_order(values)
    truncated = len(deduped) > MAX_FAILED_CASES
    return deduped[:MAX_FAILED_CASES], truncated


def _extract_cargo_failed_cases(text: str) -> Tuple[List[str], bool]:
    matches = [match.group(1) for match in CARGO_FAILED_CASE_RE.finditer(text)]
    return _finalize_failed_cases(matches)


def _extract_vitest_failed_cases(text: str) -> Tuple[List[str], bool]:
    full_lines = [match.group(1) for match in VITEST_FAIL_LINE_RE.finditer(text)]
    marks: List[str] = []
    for match in VITEST_FAILURE_MARK_RE.finditer(text):
        name = VITEST_DURATION_RE.sub("", match.group(1).strip()).strip()
        if not name:
            continue
        # A "× name" listing often repeats a FAIL line for the same case
        # ("file > suite > name"); keep the richer FAIL identifier then.
        if any(name == full or full.endswith(" > " + name) for full in full_lines):
            continue
        marks.append(name)
    return _finalize_failed_cases(full_lines + marks)


def _extract_unittest_failed_cases(text: str) -> Tuple[List[str], bool]:
    matches = [match.group(1) for match in UNITTEST_FAILED_CASE_RE.finditer(text)]
    return _finalize_failed_cases(matches)


def parse_cargo_test_output(output: str, exit_code: int = 0) -> Dict[str, Any]:
    """Parse ``cargo test`` output, summing all ``test result`` summaries.

    Returns ``{"passed", "failed", "ignored", "status", "failedCases",
    "failedCasesTruncated"}``. ``failedCases`` comes from
    ``test <path> ... FAILED`` lines. Zero test results, zero passing tests,
    any FAILED summary, or a non-zero exit code fails.
    """
    text = strip_ansi(output)
    matches = CARGO_RESULT_RE.findall(text)
    passed = sum(int(match[1]) for match in matches)
    failed = sum(int(match[2]) for match in matches)
    ignored = sum(int(match[3]) for match in matches)
    all_ok = len(matches) > 0 and all(match[0] == "ok" for match in matches)
    status = (
        "passed"
        if exit_code == 0 and all_ok and passed > 0 and failed == 0
        else "failed"
    )
    failed_cases, truncated = _extract_cargo_failed_cases(text)
    if status == "passed":
        # All tests passed: never report stray "FAILED" text as failed cases.
        failed_cases, truncated = [], False
    return {
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
        "status": status,
        "failedCases": failed_cases,
        "failedCasesTruncated": truncated,
    }


def parse_vitest_output(output: str, exit_code: int = 0) -> Dict[str, Any]:
    """Parse the final vitest ``Tests ... (N)`` line.

    Returns ``{"passed", "failed", "ignored", "status", "failedCases",
    "failedCasesTruncated"}``; skipped/todo are reported as ignored.
    ``failedCases`` comes from ``FAIL  <file> > <name>`` lines plus ``× <name>``
    lines not already represented by a FAIL line. Missing summary, zero
    passing tests, failed count, or a non-zero exit code fails.
    """
    text = strip_ansi(output)
    lines = VITEST_TESTS_LINE_RE.findall(text)
    passed = 0
    failed = 0
    ignored = 0
    if lines:
        segment = lines[-1][0]
        counts = {"passed": 0, "failed": 0, "skipped": 0, "todo": 0}
        for number, label in VITEST_COUNT_RE.findall(segment):
            counts[label] += int(number)
        passed = counts["passed"]
        failed = counts["failed"]
        ignored = counts["skipped"] + counts["todo"]
    status = (
        "passed"
        if exit_code == 0 and bool(lines) and passed > 0 and failed == 0
        else "failed"
    )
    failed_cases, truncated = _extract_vitest_failed_cases(text)
    if status == "passed":
        failed_cases, truncated = [], False
    return {
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
        "status": status,
        "failedCases": failed_cases,
        "failedCasesTruncated": truncated,
    }


def parse_unittest_output(output: str, exit_code: int = 0) -> Dict[str, Any]:
    """Parse ``python -m unittest`` output (``Ran N tests`` + OK/FAILED).

    Returns ``{"passed", "failed", "ignored", "status", "failedCases",
    "failedCasesTruncated"}``. ``failed`` is failures + errors + unexpected
    successes; skipped tests are ignored; ``failedCases`` comes from
    ``FAIL: <name>`` / ``ERROR: <name>`` lines. Zero tests run, a FAILED
    summary, or a non-zero exit code fails.
    """
    text = strip_ansi(output)
    ran_matches = UNITTEST_RAN_RE.findall(text)
    ran = int(ran_matches[-1]) if ran_matches else 0
    status_matches = UNITTEST_STATUS_RE.findall(text)
    status_word: Optional[str] = None
    details = ""
    if status_matches:
        status_word, raw_details = status_matches[-1]
        details = raw_details or ""
    detail_map: Dict[str, int] = {}
    for key, value in UNITTEST_DETAIL_RE.findall(details):
        detail_map[key] = int(value)
    ignored = detail_map.get("skipped", 0)
    if status_word == "OK":
        failed = 0
        passed = max(ran - ignored, 0)
    elif status_word == "FAILED":
        failed = (
            detail_map.get("failures", 0)
            + detail_map.get("errors", 0)
            + detail_map.get("unexpected successes", 0)
        )
        passed = max(ran - failed - ignored, 0)
    else:
        failed = 0
        passed = 0
    status = (
        "passed"
        if exit_code == 0 and status_word == "OK" and ran > 0 and passed > 0 and failed == 0
        else "failed"
    )
    failed_cases, truncated = _extract_unittest_failed_cases(text)
    if status == "passed":
        # A passing run may still print log lines that look like "FAIL: ...";
        # only a failing suite reports failed cases.
        failed_cases, truncated = [], False
    return {
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
        "status": status,
        "failedCases": failed_cases,
        "failedCasesTruncated": truncated,
    }


def build_report(
    version: str,
    commit: str,
    suites: Sequence[Dict[str, Any]],
    generated_at: Optional[str] = None,
    platform_info: Optional[Dict[str, str]] = None,
    ci_info: Optional[Dict[str, Any]] = None,
) -> Dict[str, Any]:
    """Assemble the test-report.json document from suite result dicts.

    ``allPassed`` is true only when at least one suite exists and every suite
    has ``status == "passed"``, ``passed > 0``, ``failed == 0`` and
    ``exitCode == 0``. ``summary.total`` is passed + failed + ignored.
    Every suite gains ``failedCases`` (deduped, capped at MAX_FAILED_CASES) and
    ``failedCasesTruncated``; suites without those keys default to ``[]`` and
    ``False`` so older suite dicts remain accepted. ``summary.failedCases`` is
    the total number of recorded identifiers; ``summary.failedCasesTruncated``
    is true when any suite hit the cap.
    ``ci_info`` (optional: runId/runAttempt/workflow from GitHub Actions) is
    copied to the top-level ``ci`` field only when provided and non-empty; it
    is purely additive metadata.
    """
    suite_list: List[Dict[str, Any]] = []
    for suite in suites:
        item = dict(suite)
        raw_cases = item.get("failedCases", [])
        if isinstance(raw_cases, (list, tuple)):
            cases = [str(case) for case in raw_cases]
        else:
            cases = []
        normalized, was_truncated = _finalize_failed_cases(cases)
        item["failedCases"] = normalized
        item["failedCasesTruncated"] = bool(item.get("failedCasesTruncated", False)) or was_truncated
        suite_list.append(item)
    passed = sum(int(suite.get("passed", 0)) for suite in suite_list)
    failed = sum(int(suite.get("failed", 0)) for suite in suite_list)
    ignored = sum(int(suite.get("ignored", 0)) for suite in suite_list)
    failed_cases_total = sum(len(suite["failedCases"]) for suite in suite_list)
    failed_cases_truncated = any(suite["failedCasesTruncated"] for suite in suite_list)
    all_passed = bool(suite_list) and failed == 0 and all(
        suite.get("status") == "passed"
        and suite.get("exitCode") == 0
        and int(suite.get("passed", 0)) > 0
        and int(suite.get("failed", 0)) == 0
        for suite in suite_list
    )
    if platform_info is None:
        platform_info = {
            "system": platform.system(),
            "release": platform.release(),
            "machine": platform.machine(),
        }
    report: Dict[str, Any] = {
        "schemaVersion": SCHEMA_VERSION,
        "version": version,
        "commit": commit,
        "generatedAt": generated_at or now_iso(),
        "platform": dict(platform_info),
        "suites": suite_list,
        "summary": {
            "passed": passed,
            "failed": failed,
            "ignored": ignored,
            "total": passed + failed + ignored,
            "failedCases": failed_cases_total,
            "failedCasesTruncated": failed_cases_truncated,
        },
        "allPassed": all_passed,
    }
    if ci_info:
        report["ci"] = dict(ci_info)
    return report


def execute_suite(
    suite_id: str,
    command: Sequence[str],
    cwd: str,
    timeout: int,
    parser: Callable[[str, int], Dict[str, Any]],
    echo: bool = True,
    env: Optional[Dict[str, str]] = None,
) -> Dict[str, Any]:
    """Run one suite command, parse its merged output, and return a suite dict.

    Timeouts are recorded as exitCode 124 with ``error``; missing executables
    as exitCode 127; other spawn errors as 126. A suite that fails always
    yields ``status == "failed"``.
    """
    command_list = [str(part) for part in command]
    command_str = shlex.join(command_list)
    start = time.monotonic()
    exit_code = 1
    output = ""
    error: Optional[str] = None
    try:
        completed = subprocess.run(
            command_list,
            cwd=cwd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
            env=env,
        )
        exit_code = completed.returncode
        output = completed.stdout or ""
    except subprocess.TimeoutExpired as exc:
        exit_code = 124
        partial = exc.stdout or ""
        if isinstance(partial, bytes):
            partial = partial.decode("utf-8", errors="replace")
        output = f"{partial}\n[TIMEOUT] command exceeded {timeout}s\n"
        error = f"timeout after {timeout}s"
    except FileNotFoundError:
        exit_code = 127
        error = f"command not found: {command_list[0] if command_list else '<empty>'}"
    except OSError as exc:
        exit_code = 126
        error = f"failed to start command: {exc}"
    duration_ms = int(round((time.monotonic() - start) * 1000))

    if echo:
        print(f"===== [{suite_id}] $ {command_str} (timeout {timeout}s) =====", flush=True)
        if output:
            print(output.rstrip("\n"), flush=True)
        suffix = f" error={error}" if error else ""
        print(
            f"===== [{suite_id}] exit={exit_code} duration={duration_ms}ms{suffix} =====",
            flush=True,
        )

    parsed = parser(output, exit_code)
    suite: Dict[str, Any] = {
        "id": suite_id,
        "command": command_str,
        "exitCode": exit_code,
        "status": parsed["status"],
        "passed": int(parsed["passed"]),
        "failed": int(parsed["failed"]),
        "ignored": int(parsed["ignored"]),
        "durationMs": duration_ms,
        "failedCases": list(parsed.get("failedCases", [])),
        "failedCasesTruncated": bool(parsed.get("failedCasesTruncated", False)),
    }
    if error:
        suite["error"] = error
    if exit_code != 0 and suite["status"] != "failed":
        suite["status"] = "failed"
    return suite


def resolve_commit(explicit: Optional[str], repo_root: str) -> str:
    """Commit resolution: --commit > GITHUB_SHA > git rev-parse HEAD > unknown."""
    if explicit and explicit.strip():
        return explicit.strip()
    env_sha = os.environ.get("GITHUB_SHA", "").strip()
    if env_sha:
        return env_sha
    try:
        completed = subprocess.run(
            ["git", "rev-parse", "HEAD"],
            cwd=repo_root,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=15,
        )
    except (OSError, subprocess.TimeoutExpired):
        return "unknown"
    if completed.returncode == 0 and completed.stdout.strip():
        return completed.stdout.strip()
    return "unknown"


def resolve_pnpm(explicit: Optional[str]) -> List[str]:
    """Resolve the pnpm command: --pnpm > env PNPM > ``pnpm``."""
    raw = explicit if explicit is not None else os.environ.get("PNPM", "")
    raw = (raw or "").strip()
    if not raw:
        return ["pnpm"]
    parts = shlex.split(raw)
    return parts or ["pnpm"]


def child_environment(pnpm_parts: Sequence[str]) -> Dict[str, str]:
    """Environment for suite subprocesses.

    When ``--pnpm`` points at a path (e.g. ``/tmp/dshbin/pnpm``), prepend its
    directory to ``PATH`` so sibling tools such as ``node`` are resolvable by
    the package-manager scripts it launches.
    """
    env = dict(os.environ)
    if pnpm_parts and os.path.dirname(pnpm_parts[0]):
        pnpm_dir = os.path.dirname(os.path.abspath(pnpm_parts[0]))
        current_path = env.get("PATH", "")
        env["PATH"] = pnpm_dir + ((os.pathsep + current_path) if current_path else "")
    return env


def build_suite_specs(
    pnpm_parts: Sequence[str],
) -> List[Tuple[str, List[str], int, Callable[[str, int], Dict[str, Any]]]]:
    """Return the ordered (suite_id, command, timeout, parser) run specifications."""
    return [
        (
            RUST_SUITE_ID,
            list(CARGO_TEST_COMMAND),
            DEFAULT_TIMEOUTS[RUST_SUITE_ID],
            parse_cargo_test_output,
        ),
        (
            FRONTEND_SUITE_ID,
            list(pnpm_parts) + ["test"],
            DEFAULT_TIMEOUTS[FRONTEND_SUITE_ID],
            parse_vitest_output,
        ),
        (
            SCRIPTS_SUITE_ID,
            [sys.executable, "-m", "unittest", "discover", "-s", "scripts/tests"],
            DEFAULT_TIMEOUTS[SCRIPTS_SUITE_ID],
            parse_unittest_output,
        ),
    ]


def resolve_ci_info(env: Optional[Dict[str, str]] = None) -> Optional[Dict[str, Any]]:
    """Collect optional GitHub Actions run info; returns None when nothing is set."""
    source = os.environ if env is None else env
    info: Dict[str, Any] = {}
    raw_run_id = str(source.get("GITHUB_RUN_ID", "")).strip()
    if raw_run_id.isdigit() and int(raw_run_id) > 0:
        info["runId"] = int(raw_run_id)
    raw_attempt = str(source.get("GITHUB_RUN_ATTEMPT", "")).strip()
    if raw_attempt.isdigit() and int(raw_attempt) > 0:
        info["runAttempt"] = int(raw_attempt)
    workflow = str(source.get("GITHUB_WORKFLOW", "")).strip()
    if workflow:
        info["workflow"] = workflow
    return info or None


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Run Rust/frontend/script test suites and write test-report.json.",
    )
    parser.add_argument(
        "--output",
        default=DEFAULT_OUTPUT,
        help=f"path for the JSON report (default: {DEFAULT_OUTPUT})",
    )
    parser.add_argument("--version", default=DEFAULT_VERSION, help=f"release version (default: {DEFAULT_VERSION})")
    parser.add_argument("--commit", default=None, help="source commit SHA (default: GITHUB_SHA or git HEAD or 'unknown')")
    parser.add_argument("--pnpm", default=None, help="pnpm executable/command (default: env PNPM or 'pnpm')")
    return parser


def main(argv: Optional[List[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    version = (args.version or "").strip()
    if not version:
        print("ERROR: --version must not be empty", file=sys.stderr)
        return 2
    pnpm_parts = resolve_pnpm(args.pnpm)
    repo_root = default_repo_root(__file__)

    if not os.path.isdir(repo_root):
        print(f"ERROR: repository root not found: {repo_root}", file=sys.stderr)
        return 1

    commit = resolve_commit(args.commit, repo_root)
    child_env = child_environment(pnpm_parts)
    ci_info = resolve_ci_info()

    suites = [
        execute_suite(
            suite_id,
            command,
            repo_root,
            timeout,
            parser,
            env=child_env,
        )
        for suite_id, command, timeout, parser in build_suite_specs(pnpm_parts)
    ]

    report = build_report(version, commit, suites, ci_info=ci_info)

    output_path = os.path.abspath(args.output)
    try:
        output_parent = os.path.dirname(output_path)
        if output_parent:
            os.makedirs(output_parent, exist_ok=True)
        with open(output_path, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(dump_json(report))
    except OSError as exc:
        print(f"ERROR: cannot write test report to {output_path}: {exc}", file=sys.stderr)
        return 1

    print("")
    print(f"Test report: {output_path}")
    for suite in report["suites"]:
        status = "PASS" if suite["status"] == "passed" else "FAIL"
        line = (
            f"  [{status}] {suite['id']}: passed={suite['passed']} failed={suite['failed']} "
            f"ignored={suite['ignored']} exit={suite['exitCode']} "
            f"durationMs={suite['durationMs']}"
        )
        if suite.get("error"):
            line += f" error={suite['error']}"
        print(line)
    summary = report["summary"]
    print(
        f"Summary: passed={summary['passed']} failed={summary['failed']} "
        f"ignored={summary['ignored']} total={summary['total']} "
        f"failedCases={summary['failedCases']} "
        f"failedCasesTruncated={str(summary['failedCasesTruncated']).lower()} "
        f"allPassed={str(report['allPassed']).lower()}"
    )
    if report["allPassed"]:
        print("RESULT: PASS")
        return 0
    print("RESULT: FAIL — one or more test suites failed or recorded zero passing tests")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
