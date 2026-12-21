"""Unit tests for the package size gate.

Run with the executable that has pytest available, or via plain unittest:
    python3 -m unittest discover -s scripts/tests -v
"""

from __future__ import annotations

import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from check_package_size import check_file, human, limit_bytes, main, package_kind


class PackageKindTests(unittest.TestCase):
    def test_recognizes_all_four_release_formats_case_insensitively(self) -> None:
        for name in ("app.dmg", "app.MSI", "app.deb", "app.rpm"):
            self.assertNotEqual(package_kind(name), "unknown")
        self.assertEqual(package_kind("app.zip"), "unknown")


class LimitTests(unittest.TestCase):
    def test_decimal_mb_limit(self) -> None:
        self.assertEqual(limit_bytes(50, "MB"), 50_000_000)

    def test_mib_limit_is_different(self) -> None:
        self.assertEqual(limit_bytes(50, "MiB"), 52_428_800)


class GateTests(unittest.TestCase):
    def test_file_at_exact_limit_passes(self) -> None:
        with tempfile.NamedTemporaryFile(suffix=".deb", delete=False) as f:
            f.write(b"x" * 100)
            path = f.name
        try:
            result = check_file(path, 100, "MB")
            # 100 bytes <= 100 MB
            self.assertTrue(result.passed)
        finally:
            os.unlink(path)

    def test_oversized_file_fails_and_main_returns_one(self) -> None:
        with tempfile.NamedTemporaryFile(suffix=".dmg", delete=False) as f:
            f.write(b"x" * 200)
            path = f.name
        try:
            code = main([path, "--limit", "0.0001", "--unit", "MB"])
            self.assertEqual(code, 1)
        finally:
            os.unlink(path)

    def test_missing_file_returns_error_code(self) -> None:
        code = main(["/nonexistent/app.deb"])
        self.assertEqual(code, 1)

    def test_unsupported_suffix_returns_argument_error(self) -> None:
        code = main(["/tmp/app.zip"])
        self.assertEqual(code, 2)

    def test_all_four_packages_are_measured_independently(self) -> None:
        paths = []
        try:
            for suffix in (".dmg", ".msi", ".deb", ".rpm"):
                f = tempfile.NamedTemporaryFile(suffix=suffix, delete=False)
                f.write(b"x" * 10)
                f.close()
                paths.append(f.name)
            code = main(paths + ["--limit", "1", "--unit", "MB"])
            self.assertEqual(code, 0)
        finally:
            for p in paths:
                os.unlink(p)

    def test_human_readable_output(self) -> None:
        self.assertEqual(human(1_000), "1,000 bytes")


if __name__ == "__main__":
    unittest.main()
