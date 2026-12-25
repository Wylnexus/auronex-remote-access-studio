"""Tests for scripts/run_test_report.py (parsers, report assembly, suite runner).

These tests never run the real cargo/pnpm/unittest suites (no recursion, no
network); they exercise the exported parsing/assembly functions and the suite
runner with tiny local Python commands.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import unittest
from unittest import mock

SCRIPTS_DIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO_ROOT = os.path.dirname(SCRIPTS_DIR)
sys.path.insert(0, SCRIPTS_DIR)

import run_test_report as rtr  # noqa: E402
from release_common import parse_iso8601  # noqa: E402


class CargoParseTests(unittest.TestCase):
    def test_single_passing_result(self) -> None:
        output = (
            "running 419 tests\n"
            "test result: ok. 419 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 3.21s\n"
        )
        self.assertEqual(
            rtr.parse_cargo_test_output(output, 0),
            {
                "passed": 419,
                "failed": 0,
                "ignored": 1,
                "status": "passed",
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        )

    def test_multiple_results_are_summed(self) -> None:
        output = (
            "running 12 tests\n"
            "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
            "running 3 tests\n"
            "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n"
            "Doc-tests auronex\n"
            "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
        )
        parsed = rtr.parse_cargo_test_output(output, 0)
        self.assertEqual(parsed["passed"], 17)
        self.assertEqual(parsed["failed"], 0)
        self.assertEqual(parsed["ignored"], 1)
        self.assertEqual(parsed["status"], "passed")

    def test_failed_summary_fails_even_with_zero_exit(self) -> None:
        output = (
            "test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
            "test result: FAILED. 2 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out\n"
        )
        parsed = rtr.parse_cargo_test_output(output, 0)
        self.assertEqual(parsed["passed"], 12)
        self.assertEqual(parsed["failed"], 3)
        self.assertEqual(parsed["status"], "failed")

    def test_nonzero_exit_code_fails_even_if_all_results_ok(self) -> None:
        output = "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
        self.assertEqual(rtr.parse_cargo_test_output(output, 101)["status"], "failed")

    def test_zero_tests_fails(self) -> None:
        output = "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
        parsed = rtr.parse_cargo_test_output(output, 0)
        self.assertEqual(parsed["passed"], 0)
        self.assertEqual(parsed["status"], "failed")

    def test_no_result_lines_fails(self) -> None:
        parsed = rtr.parse_cargo_test_output("error[E0425]: cannot find value\n", 101)
        self.assertEqual(
            parsed,
            {
                "passed": 0,
                "failed": 0,
                "ignored": 0,
                "status": "failed",
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        )

    def test_ansi_color_codes_are_stripped(self) -> None:
        output = (
            "\x1b[32mtest result: ok.\x1b[0m \x1b[1m7 passed;\x1b[0m 0 failed; 0 ignored\n"
        )
        self.assertEqual(rtr.parse_cargo_test_output(output, 0)["passed"], 7)


class VitestParseTests(unittest.TestCase):
    def test_all_passed(self) -> None:
        output = (
            " Test Files  39 passed (39)\n"
            "      Tests  340 passed (340)\n"
            "   Start at  12:00:00\n"
            "   Duration  4.20s\n"
        )
        self.assertEqual(
            rtr.parse_vitest_output(output, 0),
            {
                "passed": 340,
                "failed": 0,
                "ignored": 0,
                "status": "passed",
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        )

    def test_failed_and_passed_mixed(self) -> None:
        output = " Test Files  1 failed | 38 passed (39)\n      Tests  1 failed | 338 passed (339)\n"
        parsed = rtr.parse_vitest_output(output, 1)
        self.assertEqual(parsed["passed"], 338)
        self.assertEqual(parsed["failed"], 1)
        self.assertEqual(parsed["ignored"], 0)
        self.assertEqual(parsed["status"], "failed")

    def test_failed_only(self) -> None:
        output = "      Tests  1 failed (1)\n"
        parsed = rtr.parse_vitest_output(output, 1)
        self.assertEqual(
            parsed,
            {
                "passed": 0,
                "failed": 1,
                "ignored": 0,
                "status": "failed",
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        )

    def test_skipped_and_todo_are_ignored(self) -> None:
        output = "      Tests  2 skipped | 1 todo | 337 passed (340)\n"
        parsed = rtr.parse_vitest_output(output, 0)
        self.assertEqual(parsed["passed"], 337)
        self.assertEqual(parsed["failed"], 0)
        self.assertEqual(parsed["ignored"], 3)
        self.assertEqual(parsed["status"], "passed")

    def test_test_files_line_is_not_confused_with_tests_line(self) -> None:
        output = (
            " Test Files  1 failed | 20 passed (21)\n"
            "      Tests  338 passed (338)\n"
        )
        parsed = rtr.parse_vitest_output(output, 0)
        self.assertEqual(parsed["passed"], 338)
        self.assertEqual(parsed["failed"], 0)
        self.assertEqual(parsed["status"], "passed")

    def test_zero_tests_fails(self) -> None:
        output = "      Tests  0 passed (0)\n"
        parsed = rtr.parse_vitest_output(output, 0)
        self.assertEqual(parsed["passed"], 0)
        self.assertEqual(parsed["status"], "failed")

    def test_no_test_files_found_fails(self) -> None:
        output = "No test files found, exiting with code 1\n"
        parsed = rtr.parse_vitest_output(output, 1)
        self.assertEqual(parsed["status"], "failed")
        self.assertEqual(parsed["passed"], 0)

    def test_nonzero_exit_with_passing_summary_fails(self) -> None:
        output = "      Tests  340 passed (340)\n"
        self.assertEqual(rtr.parse_vitest_output(output, 1)["status"], "failed")

    def test_ansi_color_codes_are_stripped(self) -> None:
        output = "      \x1b[32mTests  340 passed (340)\x1b[39m\n"
        parsed = rtr.parse_vitest_output(output, 0)
        self.assertEqual(parsed["passed"], 340)
        self.assertEqual(parsed["status"], "passed")


class UnittestParseTests(unittest.TestCase):
    def test_ok(self) -> None:
        output = "...........\n----------------------------------------------------------------------\nRan 11 tests in 0.012s\n\nOK\n"
        self.assertEqual(
            rtr.parse_unittest_output(output, 0),
            {
                "passed": 11,
                "failed": 0,
                "ignored": 0,
                "status": "passed",
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        )

    def test_ok_with_skipped(self) -> None:
        output = "Ran 5 tests in 0.001s\n\nOK (skipped=2)\n"
        parsed = rtr.parse_unittest_output(output, 0)
        self.assertEqual(
            parsed,
            {
                "passed": 3,
                "failed": 0,
                "ignored": 2,
                "status": "passed",
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        )

    def test_failed_with_failures_and_errors(self) -> None:
        output = (
            "Ran 10 tests in 0.100s\n\n"
            "FAILED (failures=2, errors=1, skipped=1)\n"
        )
        parsed = rtr.parse_unittest_output(output, 1)
        self.assertEqual(parsed["passed"], 6)
        self.assertEqual(parsed["failed"], 3)
        self.assertEqual(parsed["ignored"], 1)
        self.assertEqual(parsed["status"], "failed")

    def test_failed_with_failures_only(self) -> None:
        output = "Ran 4 tests in 0.010s\n\nFAILED (failures=1)\n"
        parsed = rtr.parse_unittest_output(output, 1)
        self.assertEqual(parsed["passed"], 3)
        self.assertEqual(parsed["failed"], 1)
        self.assertEqual(parsed["status"], "failed")

    def test_failed_with_errors_only(self) -> None:
        output = "Ran 2 tests in 0.001s\n\nFAILED (errors=1)\n"
        parsed = rtr.parse_unittest_output(output, 1)
        self.assertEqual(parsed["failed"], 1)
        self.assertEqual(parsed["status"], "failed")

    def test_unexpected_successes_count_as_failed(self) -> None:
        output = "Ran 3 tests in 0.001s\n\nFAILED (unexpected successes=1)\n"
        parsed = rtr.parse_unittest_output(output, 1)
        self.assertEqual(parsed["failed"], 1)
        self.assertEqual(parsed["passed"], 2)
        self.assertEqual(parsed["status"], "failed")

    def test_zero_tests_fails(self) -> None:
        output = "----------------------------------------------------------------------\nRan 0 tests in 0.000s\n\nOK\n"
        parsed = rtr.parse_unittest_output(output, 0)
        self.assertEqual(parsed["passed"], 0)
        self.assertEqual(parsed["status"], "failed")

    def test_nonzero_exit_with_ok_fails(self) -> None:
        output = "Ran 5 tests in 0.001s\n\nOK\n"
        self.assertEqual(rtr.parse_unittest_output(output, 1)["status"], "failed")

    def test_missing_status_fails(self) -> None:
        parsed = rtr.parse_unittest_output("Ran 5 tests in 0.001s\n", 0)
        self.assertEqual(
            parsed,
            {
                "passed": 0,
                "failed": 0,
                "ignored": 0,
                "status": "failed",
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        )

    def test_ansi_color_codes_are_stripped(self) -> None:
        output = "Ran 2 tests in 0.001s\n\n\x1b[32mOK\x1b[0m\n"
        self.assertEqual(rtr.parse_unittest_output(output, 0)["status"], "passed")


def _suite(
    suite_id: str,
    *,
    passed: int = 5,
    failed: int = 0,
    ignored: int = 0,
    exit_code: int = 0,
    status: str = "passed",
    failed_cases=None,
    truncated: bool = False,
) -> dict:
    return {
        "id": suite_id,
        "command": f"{suite_id}-cmd",
        "exitCode": exit_code,
        "status": status,
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
        "durationMs": 10,
        "failedCases": list(failed_cases or []),
        "failedCasesTruncated": truncated,
    }


class BuildReportTests(unittest.TestCase):
    PLATFORM = {"system": "Linux", "release": "6.8.0", "machine": "x86_64"}
    FIXED_TIME = "2026-12-24T00:00:00Z"

    def test_all_passed_report(self) -> None:
        suites = [
            _suite("rust-unit", passed=419, ignored=1),
            _suite("frontend-unit", passed=340),
            _suite("scripts-unit", passed=12),
        ]
        report = rtr.build_report(
            "0.1.0", "abc123", suites, generated_at=self.FIXED_TIME, platform_info=self.PLATFORM
        )
        self.assertEqual(report["schemaVersion"], 1)
        self.assertEqual(report["version"], "0.1.0")
        self.assertEqual(report["commit"], "abc123")
        self.assertEqual(report["generatedAt"], self.FIXED_TIME)
        self.assertEqual(report["platform"], self.PLATFORM)
        self.assertEqual(len(report["suites"]), 3)
        self.assertEqual(
            report["summary"],
            {
                "passed": 771,
                "failed": 0,
                "ignored": 1,
                "total": 772,
                "failedCases": 0,
                "failedCasesTruncated": False,
            },
        )
        self.assertEqual(report["suites"][0]["failedCases"], [])
        self.assertFalse(report["suites"][0]["failedCasesTruncated"])
        self.assertTrue(report["allPassed"])

    def test_failed_suite_makes_report_fail(self) -> None:
        suites = [
            _suite("rust-unit", passed=10),
            _suite("frontend-unit", passed=5, failed=2, exit_code=1, status="failed"),
            _suite("scripts-unit", passed=3),
        ]
        report = rtr.build_report(
            "0.1.0", "abc", suites, generated_at=self.FIXED_TIME, platform_info=self.PLATFORM
        )
        self.assertEqual(report["summary"]["failed"], 2)
        self.assertEqual(report["summary"]["total"], 20)
        self.assertFalse(report["allPassed"])

    def test_suite_with_zero_passing_tests_fails(self) -> None:
        suites = [
            _suite("rust-unit", passed=0, status="passed"),
            _suite("frontend-unit", passed=5),
        ]
        report = rtr.build_report("0.1.0", "abc", suites)
        self.assertFalse(report["allPassed"])

    def test_suite_with_zero_tests_and_zero_failures_fails(self) -> None:
        suites = [
            _suite("rust-unit", passed=0, failed=0, ignored=4, status="passed"),
        ]
        report = rtr.build_report("0.1.0", "abc", suites)
        self.assertFalse(report["allPassed"])
        self.assertEqual(
            report["summary"],
            {
                "passed": 0,
                "failed": 0,
                "ignored": 4,
                "total": 4,
                "failedCases": 0,
                "failedCasesTruncated": False,
            },
        )

    def test_empty_suites_fails(self) -> None:
        report = rtr.build_report("0.1.0", "abc", [])
        self.assertFalse(report["allPassed"])
        self.assertEqual(
            report["summary"],
            {
                "passed": 0,
                "failed": 0,
                "ignored": 0,
                "total": 0,
                "failedCases": 0,
                "failedCasesTruncated": False,
            },
        )

    def test_suite_status_passed_but_nonzero_exit_fails(self) -> None:
        report = rtr.build_report("0.1.0", "abc", [_suite("rust-unit", exit_code=1)])
        self.assertFalse(report["allPassed"])

    def test_suite_claimed_failed_count_fails(self) -> None:
        report = rtr.build_report("0.1.0", "abc", [_suite("rust-unit", failed=1)])
        self.assertFalse(report["allPassed"])

    def test_default_generated_at_and_platform(self) -> None:
        report = rtr.build_report("0.1.0", "abc", [_suite("rust-unit")])
        self.assertIsNotNone(parse_iso8601(report["generatedAt"]))
        self.assertEqual(set(report["platform"]), {"system", "release", "machine"})
        self.assertTrue(all(isinstance(v, str) and v for v in report["platform"].values()))

    def test_input_suites_are_copied(self) -> None:
        suites = [_suite("rust-unit", failed_cases=["tests::one"])]
        report = rtr.build_report("0.1.0", "abc", suites)
        report["suites"][0]["passed"] = 999
        report["suites"][0]["failedCases"].append("tests::two")
        self.assertEqual(suites[0]["passed"], 5)
        self.assertEqual(suites[0]["failedCases"], ["tests::one"])


class ExecuteSuiteTests(unittest.TestCase):
    def test_passing_command_is_parsed(self) -> None:
        command = [
            sys.executable,
            "-c",
            "print('Ran 3 tests in 0.001s'); print(); print('OK')",
        ]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 30, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["id"], "scripts-unit")
        self.assertEqual(suite["exitCode"], 0)
        self.assertEqual(suite["status"], "passed")
        self.assertEqual(suite["passed"], 3)
        self.assertEqual(suite["failed"], 0)
        self.assertIsInstance(suite["durationMs"], int)
        self.assertGreaterEqual(suite["durationMs"], 0)
        self.assertIn("Ran 3 tests", suite["command"])
        self.assertNotIn("error", suite)

    def test_nonzero_exit_fails(self) -> None:
        command = [
            sys.executable,
            "-c",
            "import sys; print('Ran 2 tests in 0.001s'); print('OK'); sys.exit(1)",
        ]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 30, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["exitCode"], 1)
        self.assertEqual(suite["status"], "failed")

    def test_zero_tests_fails(self) -> None:
        command = [sys.executable, "-c", "print('Ran 0 tests in 0.000s'); print('OK')"]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 30, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["exitCode"], 0)
        self.assertEqual(suite["status"], "failed")
        self.assertEqual(suite["passed"], 0)

    def test_stderr_is_merged_into_output(self) -> None:
        command = [
            sys.executable,
            "-c",
            "import sys; print('Ran 2 tests in 0.001s'); print('OK', file=sys.stderr)",
        ]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 30, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["status"], "passed")
        self.assertEqual(suite["passed"], 2)

    def test_timeout_is_recorded_as_failed(self) -> None:
        command = [sys.executable, "-c", "import time; time.sleep(10)"]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 0.3, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["exitCode"], 124)
        self.assertEqual(suite["status"], "failed")
        self.assertEqual(suite["passed"], 0)
        self.assertIn("timeout", suite["error"])
        self.assertIn("0.3s", suite["error"])
        self.assertLess(suite["durationMs"], 5000)

    def test_missing_command_is_recorded_as_failed(self) -> None:
        suite = rtr.execute_suite(
            "frontend-unit",
            ["/nonexistent/auronex-no-such-pnpm", "test"],
            REPO_ROOT,
            30,
            rtr.parse_vitest_output,
            echo=False,
        )
        self.assertEqual(suite["exitCode"], 127)
        self.assertEqual(suite["status"], "failed")
        self.assertIn("command not found", suite["error"])


class HelperTests(unittest.TestCase):
    def test_resolve_pnpm_default(self) -> None:
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("PNPM", None)
            self.assertEqual(rtr.resolve_pnpm(None), ["pnpm"])

    def test_resolve_pnpm_explicit_path(self) -> None:
        self.assertEqual(rtr.resolve_pnpm("/tmp/dshbin/pnpm"), ["/tmp/dshbin/pnpm"])

    def test_resolve_pnpm_command_with_args(self) -> None:
        self.assertEqual(rtr.resolve_pnpm("corepack pnpm --silent"), ["corepack", "pnpm", "--silent"])

    def test_resolve_pnpm_env_fallback(self) -> None:
        with mock.patch.dict(os.environ, {"PNPM": "/opt/pnpm/bin/pnpm"}, clear=False):
            self.assertEqual(rtr.resolve_pnpm(None), ["/opt/pnpm/bin/pnpm"])

    def test_child_environment_prepends_pnpm_directory(self) -> None:
        with mock.patch.dict(os.environ, {"PATH": "/usr/bin:/bin"}, clear=False):
            env = rtr.child_environment(["/tmp/dshbin/pnpm"])
            self.assertEqual(
                env["PATH"],
                "/tmp/dshbin" + os.pathsep + "/usr/bin:/bin",
            )
            plain = rtr.child_environment(["pnpm"])
            self.assertEqual(plain["PATH"], "/usr/bin:/bin")

    def test_resolve_commit_explicit_wins(self) -> None:
        with mock.patch.dict(os.environ, {"GITHUB_SHA": "envsha"}, clear=False):
            self.assertEqual(rtr.resolve_commit("  abc123  ", REPO_ROOT), "abc123")

    def test_resolve_commit_uses_github_sha(self) -> None:
        with mock.patch.dict(os.environ, {"GITHUB_SHA": "deadbeef"}, clear=False):
            self.assertEqual(rtr.resolve_commit(None, REPO_ROOT), "deadbeef")

    def test_resolve_commit_falls_back_to_unknown(self) -> None:
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GITHUB_SHA", None)
            self.assertEqual(rtr.resolve_commit(None, "/nonexistent/repo/root"), "unknown")

    def test_cli_help_exits_zero(self) -> None:
        proc = subprocess.run(
            [sys.executable, os.path.join(SCRIPTS_DIR, "run_test_report.py"), "--help"],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
        )
        self.assertEqual(proc.returncode, 0)
        self.assertIn("--pnpm", proc.stdout)
        self.assertIn("--output", proc.stdout)

    def test_empty_version_is_rejected_before_running_suites(self) -> None:
        proc = subprocess.run(
            [sys.executable, os.path.join(SCRIPTS_DIR, "run_test_report.py"), "--version", ""],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
        )
        self.assertEqual(proc.returncode, 2)
        self.assertIn("--version", proc.stderr)


class FailedCasesExtractionTests(unittest.TestCase):
    def test_cargo_failed_cases_are_extracted_in_order(self) -> None:
        output = (
            "running 3 tests\n"
            "test commands::app_commands::tests::fails ... FAILED\n"
            "test commands::app_commands::tests::passes ... ok\n"
            "test domain::host_config::tests::also_fails ... FAILED\n"
            "test src/lib.rs - docs::example (line 10) ... FAILED\n"
            "test some::ignored_case ... ignored\n"
            "test result: FAILED. 1 passed; 3 failed; 1 ignored; 0 measured; 0 filtered out\n"
        )
        parsed = rtr.parse_cargo_test_output(output, 101)
        self.assertEqual(
            parsed["failedCases"],
            [
                "commands::app_commands::tests::fails",
                "domain::host_config::tests::also_fails",
                "src/lib.rs - docs::example (line 10)",
            ],
        )
        self.assertFalse(parsed["failedCasesTruncated"])
        self.assertEqual(parsed["failed"], 3)
        self.assertEqual(parsed["passed"], 1)
        self.assertEqual(parsed["ignored"], 1)
        self.assertEqual(parsed["status"], "failed")

    def test_cargo_passing_output_has_empty_failed_cases(self) -> None:
        output = (
            "test a::one ... ok\n"
            "test a::two ... ok\n"
            "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
        )
        parsed = rtr.parse_cargo_test_output(output, 0)
        self.assertEqual(parsed["failedCases"], [])
        self.assertFalse(parsed["failedCasesTruncated"])

    def test_cargo_failed_cases_are_capped_and_marked_truncated(self) -> None:
        lines = [f"test suite::case_{index:03d} ... FAILED" for index in range(205)]
        output = (
            "running 205 tests\n"
            + "\n".join(lines)
            + "\ntest result: FAILED. 0 passed; 205 failed; 0 ignored; 0 measured; 0 filtered out\n"
        )
        parsed = rtr.parse_cargo_test_output(output, 101)
        self.assertEqual(len(parsed["failedCases"]), rtr.MAX_FAILED_CASES)
        self.assertEqual(parsed["failedCases"][0], "suite::case_000")
        self.assertEqual(parsed["failedCases"][-1], "suite::case_199")
        self.assertTrue(parsed["failedCasesTruncated"])
        self.assertEqual(parsed["failed"], 205)

    def test_vitest_fail_lines_and_cross_marks_are_extracted_without_duplicates(self) -> None:
        output = (
            " ❯ src/tests/foo.test.ts (3 tests | 2 failed) 12ms\n"
            "   × suite > first failure 5ms\n"
            "   × second failure 2ms\n"
            "   ✓ passes 1ms\n"
            "\n"
            "⎯⎯⎯⎯⎯⎯⎯ Failed Tests 2 ⎯⎯⎯⎯⎯⎯⎯\n"
            "\n"
            " FAIL  src/tests/foo.test.ts > suite > first failure\n"
            "AssertionError: expected 1 to be 2\n"
            "\n"
            " FAIL  src/tests/bar.test.ts > other failure\n"
            "Error: boom\n"
            "\n"
            " Test Files  2 failed | 10 passed (12)\n"
            "      Tests  2 failed | 340 passed (342)\n"
        )
        parsed = rtr.parse_vitest_output(output, 1)
        self.assertEqual(parsed["passed"], 340)
        self.assertEqual(parsed["failed"], 2)
        self.assertEqual(parsed["status"], "failed")
        self.assertEqual(
            parsed["failedCases"],
            [
                "src/tests/foo.test.ts > suite > first failure",
                "src/tests/bar.test.ts > other failure",
                "second failure",
            ],
        )
        self.assertFalse(parsed["failedCasesTruncated"])

    def test_vitest_cross_marks_only_output_is_supported(self) -> None:
        output = (
            " ❯ src/tests/foo.test.ts (2 tests | 2 failed) 8ms\n"
            "   × alpha case 3ms\n"
            "   × beta case 1.5s\n"
            "      Tests  2 failed (2)\n"
        )
        parsed = rtr.parse_vitest_output(output, 1)
        self.assertEqual(parsed["failedCases"], ["alpha case", "beta case"])
        self.assertFalse(parsed["failedCasesTruncated"])
        self.assertEqual(parsed["failed"], 2)

    def test_vitest_duplicate_fail_lines_are_deduplicated(self) -> None:
        output = (
            " FAIL  src/tests/a.test.ts > fails\n"
            "Error: one\n"
            " FAIL  src/tests/a.test.ts > fails\n"
            "Error: one\n"
            " FAIL  src/tests/broken.test.ts\n"
            "Error: file failed to load\n"
            "      Tests  1 failed (1)\n"
        )
        parsed = rtr.parse_vitest_output(output, 1)
        self.assertEqual(
            parsed["failedCases"],
            ["src/tests/a.test.ts > fails", "src/tests/broken.test.ts"],
        )

    def test_vitest_passing_output_has_empty_failed_cases(self) -> None:
        output = (
            " Test Files  12 passed (12)\n"
            "      Tests  341 passed (341)\n"
        )
        parsed = rtr.parse_vitest_output(output, 0)
        self.assertEqual(parsed["failedCases"], [])
        self.assertFalse(parsed["failedCasesTruncated"])

    def test_vitest_failed_cases_are_capped_and_marked_truncated(self) -> None:
        lines = [
            f" FAIL  src/tests/t.test.ts > suite > case_{index:03d}" for index in range(201)
        ]
        output = "\n".join(lines) + "\n      Tests  201 failed (201)\n"
        parsed = rtr.parse_vitest_output(output, 1)
        self.assertEqual(len(parsed["failedCases"]), rtr.MAX_FAILED_CASES)
        self.assertEqual(parsed["failedCases"][0], "src/tests/t.test.ts > suite > case_000")
        self.assertEqual(parsed["failedCases"][-1], "src/tests/t.test.ts > suite > case_199")
        self.assertTrue(parsed["failedCasesTruncated"])
        self.assertEqual(parsed["failed"], 201)

    def test_unittest_fail_and_error_identifiers_are_extracted(self) -> None:
        output = (
            "....F.E\n"
            "======================================================================\n"
            "FAIL: test_alpha (tests.test_x.Case.test_alpha)\n"
            "----------------------------------------------------------------------\n"
            "Traceback (most recent call last):\n"
            '  File "tests/test_x.py", line 10, in test_alpha\n'
            "AssertionError: 1 != 2\n"
            "\n"
            "======================================================================\n"
            "ERROR: test_beta (tests.test_x.Case.test_beta)\n"
            "----------------------------------------------------------------------\n"
            "RuntimeError: boom\n"
            "\n"
            "----------------------------------------------------------------------\n"
            "Ran 6 tests in 0.012s\n"
            "\n"
            "FAILED (failures=1, errors=1)\n"
        )
        parsed = rtr.parse_unittest_output(output, 1)
        self.assertEqual(parsed["passed"], 4)
        self.assertEqual(parsed["failed"], 2)
        self.assertEqual(parsed["status"], "failed")
        self.assertEqual(
            parsed["failedCases"],
            [
                "test_alpha (tests.test_x.Case.test_alpha)",
                "test_beta (tests.test_x.Case.test_beta)",
            ],
        )
        self.assertFalse(parsed["failedCasesTruncated"])

    def test_unittest_subtest_and_setup_error_identifiers_are_kept_verbatim(self) -> None:
        output = (
            "======================================================================\n"
            "FAIL: test_sub (tests.test_x.Case.test_sub) [i=1]\n"
            "----------------------------------------------------------------------\n"
            "AssertionError\n"
            "======================================================================\n"
            "ERROR: setUpClass (tests.test_x.Case)\n"
            "----------------------------------------------------------------------\n"
            "RuntimeError\n"
            "Ran 3 tests in 0.005s\n"
            "\n"
            "FAILED (failures=1, errors=1)\n"
        )
        parsed = rtr.parse_unittest_output(output, 1)
        self.assertEqual(
            parsed["failedCases"],
            [
                "test_sub (tests.test_x.Case.test_sub) [i=1]",
                "setUpClass (tests.test_x.Case)",
            ],
        )

    def test_unittest_passing_output_has_empty_failed_cases_even_with_log_noise(self) -> None:
        output = (
            "FAIL: this is log output from a passing test\n"
            "Ran 3 tests in 0.004s\n"
            "\n"
            "OK\n"
        )
        parsed = rtr.parse_unittest_output(output, 0)
        self.assertEqual(parsed["status"], "passed")
        self.assertEqual(parsed["failedCases"], [])
        self.assertFalse(parsed["failedCasesTruncated"])

    def test_unittest_failed_cases_are_capped_and_marked_truncated(self) -> None:
        blocks = [
            "======================================================================\n"
            f"FAIL: test_case_{index:03d} (tests.test_x.Case.test_case_{index:03d})\n"
            "----------------------------------------------------------------------\n"
            "AssertionError\n"
            for index in range(201)
        ]
        output = "".join(blocks) + "Ran 201 tests in 0.100s\n\nFAILED (failures=201)\n"
        parsed = rtr.parse_unittest_output(output, 1)
        self.assertEqual(len(parsed["failedCases"]), rtr.MAX_FAILED_CASES)
        self.assertEqual(
            parsed["failedCases"][0],
            "test_case_000 (tests.test_x.Case.test_case_000)",
        )
        self.assertEqual(
            parsed["failedCases"][-1],
            "test_case_199 (tests.test_x.Case.test_case_199)",
        )
        self.assertTrue(parsed["failedCasesTruncated"])
        self.assertEqual(parsed["failed"], 201)


class LockedCargoAndCiFieldTests(unittest.TestCase):
    PLATFORM = {"system": "Linux", "release": "6.8.0", "machine": "x86_64"}
    FIXED_TIME = "2026-12-24T00:00:00Z"

    def test_cargo_command_uses_locked(self) -> None:
        self.assertIn("--locked", rtr.CARGO_TEST_COMMAND)
        specs = rtr.build_suite_specs(["/tmp/dshbin/pnpm"])
        self.assertEqual(
            [spec[0] for spec in specs],
            ["rust-unit", "frontend-unit", "scripts-unit"],
        )
        self.assertEqual(
            specs[0][1],
            ["cargo", "test", "--workspace", "--manifest-path", "src-tauri/Cargo.toml", "--locked"],
        )
        self.assertIn("--locked", specs[0][1])
        self.assertEqual(specs[0][2], 1800)
        self.assertEqual(specs[1][1], ["/tmp/dshbin/pnpm", "test"])
        self.assertEqual(specs[1][2], 600)
        self.assertEqual(specs[2][1][0], sys.executable)
        self.assertIn("unittest", specs[2][1])
        self.assertIn("scripts/tests", specs[2][1])
        self.assertEqual(specs[2][2], 600)
        self.assertIs(specs[0][3], rtr.parse_cargo_test_output)
        self.assertIs(specs[1][3], rtr.parse_vitest_output)
        self.assertIs(specs[2][3], rtr.parse_unittest_output)

    def test_suite_specs_do_not_share_mutable_command_lists(self) -> None:
        specs = rtr.build_suite_specs(["pnpm"])
        specs[0][1].append("--offline")
        self.assertNotIn("--offline", rtr.CARGO_TEST_COMMAND)

    def test_resolve_ci_info_full(self) -> None:
        env = {
            "GITHUB_RUN_ID": "51488136584",
            "GITHUB_RUN_ATTEMPT": "3",
            "GITHUB_WORKFLOW": "CI",
        }
        self.assertEqual(
            rtr.resolve_ci_info(env),
            {"runId": 51488136584, "runAttempt": 3, "workflow": "CI"},
        )

    def test_resolve_ci_info_none_when_absent_or_invalid(self) -> None:
        self.assertIsNone(rtr.resolve_ci_info({}))
        self.assertIsNone(
            rtr.resolve_ci_info(
                {"GITHUB_RUN_ID": "", "GITHUB_RUN_ATTEMPT": "abc", "GITHUB_WORKFLOW": "   "}
            )
        )
        self.assertEqual(
            rtr.resolve_ci_info(
                {"GITHUB_RUN_ID": "0", "GITHUB_RUN_ATTEMPT": "-1", "GITHUB_WORKFLOW": "Release"}
            ),
            {"workflow": "Release"},
        )
        self.assertEqual(
            rtr.resolve_ci_info({"GITHUB_RUN_ID": "42", "GITHUB_WORKFLOW": ""}),
            {"runId": 42},
        )

    def test_build_report_includes_ci_only_when_provided(self) -> None:
        suites = [_suite("rust-unit")]
        github_env = {
            "GITHUB_RUN_ID": "999",
            "GITHUB_RUN_ATTEMPT": "2",
            "GITHUB_WORKFLOW": "CI",
        }
        with mock.patch.dict(os.environ, github_env, clear=False):
            # build_report stays pure: env alone does not add "ci".
            plain = rtr.build_report(
                "0.1.0",
                "abc",
                suites,
                generated_at=self.FIXED_TIME,
                platform_info=self.PLATFORM,
            )
            self.assertNotIn("ci", plain)
            with_ci = rtr.build_report(
                "0.1.0",
                "abc",
                suites,
                generated_at=self.FIXED_TIME,
                platform_info=self.PLATFORM,
                ci_info=rtr.resolve_ci_info(),
            )
            self.assertEqual(
                with_ci["ci"], {"runId": 999, "runAttempt": 2, "workflow": "CI"}
            )
            document = json.loads(json.dumps(with_ci))
            self.assertEqual(document["ci"]["runId"], 999)
            self.assertEqual(document["ci"]["runAttempt"], 2)
            self.assertEqual(document["ci"]["workflow"], "CI")
            self.assertNotIn(
                "ci",
                rtr.build_report(
                    "0.1.0",
                    "abc",
                    suites,
                    generated_at=self.FIXED_TIME,
                    platform_info=self.PLATFORM,
                    ci_info={},
                ),
            )

    def test_ci_info_is_copied_not_aliased(self) -> None:
        info = {"runId": 1, "runAttempt": 1, "workflow": "CI"}
        report = rtr.build_report("0.1.0", "abc", [_suite("rust-unit")], ci_info=info)
        report["ci"]["runId"] = 99
        self.assertEqual(info["runId"], 1)


class FailedCasesReportTests(unittest.TestCase):
    PLATFORM = {"system": "Linux", "release": "6.8.0", "machine": "x86_64"}
    FIXED_TIME = "2026-12-24T00:00:00Z"

    def test_failed_report_carries_identifiers_and_summary_count(self) -> None:
        suites = [
            _suite(
                "rust-unit",
                passed=10,
                failed=2,
                exit_code=101,
                status="failed",
                failed_cases=["tests::a::fails", "tests::b::fails"],
            ),
            _suite(
                "frontend-unit",
                passed=5,
                failed=1,
                exit_code=1,
                status="failed",
                failed_cases=["src/tests/x.test.ts > suite > fails"],
            ),
            _suite("scripts-unit", passed=3),
        ]
        report = rtr.build_report(
            "0.1.0", "abc123", suites, generated_at=self.FIXED_TIME, platform_info=self.PLATFORM
        )
        self.assertFalse(report["allPassed"])
        self.assertEqual(
            report["suites"][0]["failedCases"],
            ["tests::a::fails", "tests::b::fails"],
        )
        self.assertEqual(
            report["suites"][1]["failedCases"],
            ["src/tests/x.test.ts > suite > fails"],
        )
        self.assertEqual(report["suites"][2]["failedCases"], [])
        self.assertFalse(report["suites"][2]["failedCasesTruncated"])
        self.assertEqual(report["summary"]["failed"], 3)
        self.assertEqual(report["summary"]["failedCases"], 3)
        self.assertFalse(report["summary"]["failedCasesTruncated"])

        # The JSON document actually written must carry the identifiers.
        document = json.loads(json.dumps(report, ensure_ascii=False))
        self.assertEqual(
            document["suites"][0]["failedCases"],
            ["tests::a::fails", "tests::b::fails"],
        )
        self.assertEqual(document["summary"]["failedCases"], 3)
        self.assertIn("failedCases", document["summary"])
        self.assertIn("failedCasesTruncated", document["suites"][0])

    def test_legacy_suites_without_failed_cases_are_accepted(self) -> None:
        legacy_suites = [
            {
                "id": "rust-unit",
                "command": "cargo test",
                "exitCode": 0,
                "status": "passed",
                "passed": 419,
                "failed": 0,
                "ignored": 1,
                "durationMs": 100,
            }
        ]
        report = rtr.build_report(
            "0.1.0", "abc", legacy_suites, generated_at=self.FIXED_TIME, platform_info=self.PLATFORM
        )
        self.assertTrue(report["allPassed"])
        self.assertEqual(report["suites"][0]["failedCases"], [])
        self.assertFalse(report["suites"][0]["failedCasesTruncated"])
        self.assertEqual(report["summary"]["failedCases"], 0)
        self.assertFalse(report["summary"]["failedCasesTruncated"])
        self.assertEqual(legacy_suites[0].keys(), {"id", "command", "exitCode", "status", "passed", "failed", "ignored", "durationMs"})

    def test_build_report_caps_failed_cases_and_marks_summary_truncated(self) -> None:
        many = [f"suite::case_{index:03d}" for index in range(205)]
        suites = [_suite("rust-unit", passed=0, failed=205, exit_code=101, status="failed", failed_cases=many)]
        report = rtr.build_report(
            "0.1.0", "abc", suites, generated_at=self.FIXED_TIME, platform_info=self.PLATFORM
        )
        self.assertEqual(len(report["suites"][0]["failedCases"]), rtr.MAX_FAILED_CASES)
        self.assertTrue(report["suites"][0]["failedCasesTruncated"])
        self.assertEqual(report["summary"]["failedCases"], rtr.MAX_FAILED_CASES)
        self.assertTrue(report["summary"]["failedCasesTruncated"])
        # The caller's list is not mutated.
        self.assertEqual(len(many), 205)

    def test_build_report_preserves_existing_truncated_flag(self) -> None:
        suites = [
            _suite(
                "rust-unit",
                passed=0,
                failed=500,
                exit_code=101,
                status="failed",
                failed_cases=["suite::case_000"],
                truncated=True,
            )
        ]
        report = rtr.build_report("0.1.0", "abc", suites)
        self.assertEqual(report["suites"][0]["failedCases"], ["suite::case_000"])
        self.assertTrue(report["suites"][0]["failedCasesTruncated"])
        self.assertTrue(report["summary"]["failedCasesTruncated"])
        self.assertEqual(report["summary"]["failedCases"], 1)

    def test_build_report_dedupes_failed_cases(self) -> None:
        suites = [
            _suite(
                "rust-unit",
                passed=0,
                failed=2,
                exit_code=101,
                status="failed",
                failed_cases=["a::b", "a::b", " c::d "],
            )
        ]
        report = rtr.build_report("0.1.0", "abc", suites)
        self.assertEqual(report["suites"][0]["failedCases"], ["a::b", "c::d"])
        self.assertEqual(report["summary"]["failedCases"], 2)

    def test_execute_suite_records_failed_cases_for_failing_command(self) -> None:
        command = [
            sys.executable,
            "-c",
            "import sys\n"
            "print('FAIL: test_one (tests.Case.test_one)')\n"
            "print('Ran 2 tests in 0.001s')\n"
            "print('FAILED (failures=1)')\n"
            "sys.exit(1)\n",
        ]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 30, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["status"], "failed")
        self.assertEqual(suite["failedCases"], ["test_one (tests.Case.test_one)"])
        self.assertFalse(suite["failedCasesTruncated"])
        self.assertEqual(suite["failed"], 1)

    def test_execute_suite_passing_command_has_empty_failed_cases(self) -> None:
        command = [
            sys.executable,
            "-c",
            "print('Ran 3 tests in 0.001s'); print(); print('OK')",
        ]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 30, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["status"], "passed")
        self.assertEqual(suite["failedCases"], [])
        self.assertFalse(suite["failedCasesTruncated"])

    def test_execute_suite_timeout_has_empty_failed_cases(self) -> None:
        command = [sys.executable, "-c", "import time; time.sleep(10)"]
        suite = rtr.execute_suite(
            "scripts-unit", command, REPO_ROOT, 0.3, rtr.parse_unittest_output, echo=False
        )
        self.assertEqual(suite["status"], "failed")
        self.assertEqual(suite["failedCases"], [])
        self.assertFalse(suite["failedCasesTruncated"])
        self.assertIn("timeout", suite["error"])


if __name__ == "__main__":
    unittest.main()
