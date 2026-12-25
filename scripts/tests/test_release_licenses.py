"""Offline unit tests for stage 10 release-license tooling.

Covers: SPDX policy parsing (OR/AND/WITH/parens/LGPL optional/GPL block/MPL
review/unknown), centralized audit evaluation, CycloneDX SBOM + audit
generation, license-audit consistency, THIRD-PARTY-NOTICES.md generation,
drift detection (--check), cache refresh with fake fetchers (no network), and
consistency of the committed release artifacts.

Run with:
    python3 -m unittest discover -s scripts/tests -v
"""

from __future__ import annotations

import base64
import hashlib
import io
import json
import os
import shutil
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import check_licenses  # noqa: E402
import generate_notices  # noqa: E402
import generate_sbom  # noqa: E402
import license_common  # noqa: E402
import license_policy  # noqa: E402
import license_refresh  # noqa: E402

REPO_ROOT = SCRIPTS_DIR.parent
TIMESTAMP = "2026-01-02T03:04:05Z"


# ---------------------------------------------------------------------------
# Fixture helpers
# ---------------------------------------------------------------------------

MIT_ALPHA = (
    "MIT License\n\n"
    "Copyright (c) 2026 Alpha Authors\n\n"
    'Permission is hereby granted, free of charge, to any person obtaining a copy\n'
    'of this software and associated documentation files (the "Software"), to deal\n'
    "in the Software without restriction.\n"
)
MIT_UI = (
    "MIT License\n\n"
    "Copyright (c) 2026 UI Lib Authors\n\n"
    "Permission is hereby granted, free of charge, to any person obtaining a copy.\n"
)
APACHE_TEXT = (
    "Apache License\n"
    "Version 2.0, January 2004\n\n"
    "Copyright 2026 Beta Authors\n\n"
    "Licensed under the Apache License, Version 2.0.\n"
)
NOTICE_TEXT = "Third-party notices for the fixture components.\n"

DEFAULT_CARGO = [
    {
        "name": "alpha",
        "version": "1.0.0",
        "license": "MIT",
        "repository": "https://github.com/example/alpha",
        "homepage": "https://alpha.example",
    },
    {
        "name": "beta",
        "version": "2.0.0",
        "license": "MIT OR Apache-2.0",
        "repository": None,
        "homepage": "https://beta.example",
    },
]
DEFAULT_NPM = [
    {
        "name": "ui-lib",
        "version": "1.2.3",
        "license": "MIT",
        "repository": "https://github.com/example/ui-lib",
        "scope": "runtime",
    },
    {
        "name": "build-tool",
        "version": "0.5.0",
        "license": "MPL-2.0",
        "repository": None,
        "scope": "build",
    },
]
DEFAULT_TEXTS = [
    {"text": MIT_ALPHA, "kind": "license", "sourceFile": "LICENSE-MIT"},
    {"text": MIT_UI, "kind": "license", "sourceFile": "LICENSE"},
    {"text": APACHE_TEXT, "kind": "license", "sourceFile": "LICENSE-APACHE"},
    {"text": NOTICE_TEXT, "kind": "notice", "sourceFile": "NOTICE"},
]
DEFAULT_COMP_TEXTS = {
    "cargo:alpha@1.0.0": [MIT_ALPHA, NOTICE_TEXT],
    "cargo:beta@2.0.0": [MIT_ALPHA, APACHE_TEXT],
    "npm:ui-lib@1.2.3": [MIT_UI],
}
DEFAULT_GAPS = {
    "npm:build-tool@0.5.0": {
        "reason": "no-upstream-license-file",
        "detail": "npm tarball contains no LICENSE file",
    }
}


def text_digest(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def make_checksum(name: str, version: str) -> str:
    return hashlib.sha256(f"{name}@{version}".encode("utf-8")).hexdigest()


def make_integrity(name: str, version: str) -> str:
    raw = hashlib.sha512(f"{name}@{version}".encode("utf-8")).digest()
    return "sha512-" + base64.b64encode(raw).decode("ascii")


def make_tgz(entries: dict[str, bytes]) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for name, data in sorted(entries.items()):
            info = tarfile.TarInfo(name=name)
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
    return buffer.getvalue()


def write_fixture_repo(
    root: Path,
    *,
    cargo: list[dict] | None = None,
    npm: list[dict] | None = None,
    texts: list[dict] | None = None,
    comp_texts: dict[str, list[str]] | None = None,
    gaps: dict[str, dict] | None = None,
    pnpm_lock_text: str = "# fixture pnpm-lock.yaml\n",
    version: str = "0.1.0",
) -> Path:
    """Write a coherent mini repo (lockfiles + caches) under ``root``."""
    root = Path(root)
    cargo = [dict(item) for item in (DEFAULT_CARGO if cargo is None else cargo)]
    npm = [dict(item) for item in (DEFAULT_NPM if npm is None else npm)]
    texts = [dict(item) for item in (DEFAULT_TEXTS if texts is None else texts)]
    comp_texts = dict(DEFAULT_COMP_TEXTS if comp_texts is None else comp_texts)
    gaps = dict(DEFAULT_GAPS if gaps is None else gaps)

    data_dir = root / "scripts" / "data"
    data_dir.mkdir(parents=True, exist_ok=True)
    (root / "src-tauri").mkdir(parents=True, exist_ok=True)

    lock_lines = ["# fixture Cargo.lock", "version = 4", ""]
    lock_lines += [
        "[[package]]",
        'name = "auronex-remote-access-studio"',
        f'version = "{version}"',
        "",
    ]
    cargo_inventory: dict[str, dict] = {}
    for item in cargo:
        checksum = item.get("checksum") or make_checksum(item["name"], item["version"])
        item["checksum"] = checksum
        lock_lines += [
            "[[package]]",
            f'name = "{item["name"]}"',
            f'version = "{item["version"]}"',
            'source = "registry+https://github.com/rust-lang/crates.io-index"',
            f'checksum = "{checksum}"',
            "",
        ]
        cargo_inventory[f"{item['name']}@{item['version']}"] = {
            "name": item["name"],
            "version": item["version"],
            "license": item.get("license"),
            "repository": item.get("repository"),
            "homepage": item.get("homepage"),
            "checksum": checksum,
            "source": "crates.io",
        }
    cargo_lock_text = "\n".join(lock_lines)
    (root / "src-tauri" / "Cargo.lock").write_text(cargo_lock_text, encoding="utf-8")
    (root / "pnpm-lock.yaml").write_text(pnpm_lock_text, encoding="utf-8")

    npm_inventory: dict[str, dict] = {}
    for item in npm:
        integrity = item.get("integrity") or make_integrity(item["name"], item["version"])
        npm_inventory[f"{item['name']}@{item['version']}"] = {
            "name": item["name"],
            "version": item["version"],
            "license": item.get("license"),
            "repository": item.get("repository"),
            "integrity": integrity,
            "scope": item.get("scope", "build"),
        }

    texts_map: dict[str, dict] = {}
    for item in texts:
        texts_map[text_digest(item["text"])] = {
            "kind": item.get("kind", "license"),
            "sourceFile": item.get("sourceFile", "LICENSE"),
            "text": item["text"],
        }

    # Resolve component->text mapping (raw texts in, digests out).
    components: dict[str, dict] = {}
    all_keys = [f"cargo:{key}" for key in sorted(cargo_inventory)] + [
        f"npm:{key}" for key in sorted(npm_inventory)
    ]
    for key in all_keys:
        raw = comp_texts.get(key, [])
        ids = [text_digest(text) if not (len(text) == 64 and text in texts_map) else text for text in raw]
        for tid in ids:
            if tid not in texts_map:
                raise AssertionError(f"fixture text not declared: {tid}")
        components[key] = {"source": "fixture" if ids else "none", "texts": ids}
        if not ids and key not in gaps:
            gaps[key] = {"reason": "no-upstream-license-file", "detail": "fixture gap"}

    normalized_gaps = {}
    for key, gap in gaps.items():
        if not components.get(key, {}).get("texts"):
            normalized_gaps[key] = gap
    for key in all_keys:
        if key in gaps and components[key]["texts"]:
            raise AssertionError(f"gap declared for covered component: {key}")

    locks = {
        "schemaVersion": 1,
        "cargo": {
            "lockfile": "src-tauri/Cargo.lock",
            "lockSha256": license_common.sha256_bytes(cargo_lock_text.encode("utf-8")),
            "packageCount": len(cargo) + 1,
            "externalCount": len(cargo),
        },
        "npm": {
            "lockfile": "pnpm-lock.yaml",
            "lockSha256": license_common.sha256_bytes(pnpm_lock_text.encode("utf-8")),
            "lockfileVersion": "9.0",
            "packageCount": len(npm),
            "runtimeCount": sum(1 for entry in npm_inventory.values() if entry["scope"] == "runtime"),
            "buildCount": sum(1 for entry in npm_inventory.values() if entry["scope"] == "build"),
            "runtimeKeys": sorted(
                key for key, entry in npm_inventory.items() if entry["scope"] == "runtime"
            ),
            "unreachableKeys": [],
        },
    }
    license_texts = {
        "schemaVersion": 1,
        "texts": dict(sorted(texts_map.items())),
        "components": dict(sorted(components.items())),
        "gaps": dict(sorted(normalized_gaps.items())),
    }
    license_common.write_json(data_dir / "cargo-inventory.json", cargo_inventory, sort_keys=True)
    license_common.write_json(data_dir / "npm-inventory.json", npm_inventory, sort_keys=True)
    license_common.write_json(data_dir / "license-texts.json", license_texts, sort_keys=True)
    license_common.write_json(data_dir / "locks.json", locks, sort_keys=True)
    return root


def read_json(path: Path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def sbom_path(root: Path) -> Path:
    return Path(root) / "release" / "0.1.0" / "sbom.cdx.json"


def audit_path(root: Path) -> Path:
    return Path(root) / "release" / "0.1.0" / "license-audit.json"


def notices_path(root: Path) -> Path:
    return Path(root) / "THIRD-PARTY-NOTICES.md"


class TempRepoTestCase(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory(prefix="auronex-license-test-")
        self.root = Path(self._tmp.name)
        self.addCleanup(self._tmp.cleanup)


# ---------------------------------------------------------------------------
# 1. Policy / SPDX parser
# ---------------------------------------------------------------------------


class PolicyTests(unittest.TestCase):
    def status(self, expression):
        return license_policy.evaluate_license(expression)

    def test_single_permissive_licenses_are_allowed(self) -> None:
        for expr in (
            "MIT",
            "Apache-2.0",
            "BSD-2-Clause",
            "BSD-3-Clause",
            "BSD-1-Clause",
            "ISC",
            "Zlib",
            "0BSD",
            "Unlicense",
            "CC0-1.0",
            "Unicode-3.0",
            "Unicode-DFS-2016",
            "BSL-1.0",
            "OpenSSL",
            "MIT-0",
        ):
            evaluation = self.status(expr)
            self.assertEqual(evaluation.status, "allowed", expr)
            self.assertEqual(evaluation.flags, (), expr)
            self.assertEqual(evaluation.selected, (expr,), expr)

    def test_or_any_branch_allowed_and_prefers_permissive_branch(self) -> None:
        for expr in (
            "MIT OR Apache-2.0",
            "Apache-2.0 OR MIT",
            "MIT/Apache-2.0",
            "Apache-2.0/MIT",
            "Apache-2.0 / MIT",
            "Unlicense OR MIT",
            "Unlicense/MIT",
            "BSD-3-Clause/MIT",
        ):
            evaluation = self.status(expr)
            self.assertEqual(evaluation.status, "allowed", expr)
            self.assertEqual(evaluation.selected, ("MIT",), expr)
            self.assertIsNone(evaluation.recommendation, expr)

    def test_three_or_branches_are_review_not_blocked(self) -> None:
        for expr in (
            "Zlib OR Apache-2.0 OR MIT",
            "MIT OR Zlib OR Apache-2.0",
            "MIT OR Apache-2.0 OR Zlib",
            "BSD-3-Clause OR MIT OR Apache-2.0",
            "0BSD OR MIT OR Apache-2.0",
            "CC0-1.0 OR MIT-0 OR Apache-2.0",
            "MIT OR Apache-2.0 OR BSD-1-Clause",
        ):
            evaluation = self.status(expr)
            self.assertEqual(evaluation.status, "review", expr)
            self.assertIn("more-than-two-OR-branches", evaluation.flags, expr)
            self.assertIn(evaluation.selected[0], {"MIT", "MIT-0"}, expr)
            self.assertTrue(evaluation.recommendation, expr)

    def test_and_requires_all_branches_and_is_review(self) -> None:
        evaluation = self.status("Apache-2.0 AND MIT")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("contains-AND", evaluation.flags)
        self.assertEqual(evaluation.selected, ("MIT", "Apache-2.0"))

        evaluation = self.status("ISC AND (Apache-2.0 OR ISC)")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("contains-AND", evaluation.flags)
        self.assertEqual(evaluation.selected, ("Apache-2.0", "ISC"))

        evaluation = self.status("(MIT OR Apache-2.0) AND Unicode-3.0")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("contains-AND", evaluation.flags)
        self.assertEqual(evaluation.selected, ("MIT", "Unicode-3.0"))

    def test_with_whitelisted_exception_is_review(self) -> None:
        evaluation = self.status("Apache-2.0 WITH LLVM-exception")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("contains-WITH", evaluation.flags)
        self.assertEqual(evaluation.selected, ("Apache-2.0 WITH LLVM-exception",))
        self.assertNotIn("blocked", evaluation.reasons)

        evaluation = self.status("Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("contains-WITH", evaluation.flags)
        self.assertIn("more-than-two-OR-branches", evaluation.flags)
        self.assertEqual(evaluation.selected, ("MIT",))

    def test_with_non_whitelisted_exception_is_blocked(self) -> None:
        evaluation = self.status("Apache-2.0 WITH Some-Custom-exception")
        self.assertEqual(evaluation.status, "blocked")
        self.assertTrue(evaluation.unknown)
        self.assertTrue(any("exception-not-whitelisted" in reason for reason in evaluation.reasons))

    def test_lgpl_optional_branch_is_review_and_selected_permissive(self) -> None:
        evaluation = self.status("MIT OR Apache-2.0 OR LGPL-2.1-or-later")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("optional-LGPL-branch", evaluation.flags)
        self.assertIn("more-than-two-OR-branches", evaluation.flags)
        self.assertEqual(evaluation.selected, ("MIT",))
        self.assertIn("LGPL-2.1-or-later", evaluation.recommendation)

    def test_lgpl_required_is_blocked(self) -> None:
        for expr in ("LGPL-2.1-or-later", "MIT AND LGPL-2.1-or-later", "LGPL-3.0-only", "CDDL-1.0"):
            evaluation = self.status(expr)
            self.assertEqual(evaluation.status, "blocked", expr)
            self.assertFalse(evaluation.unknown, expr)

    def test_strong_copyleft_required_is_blocked(self) -> None:
        for expr in (
            "GPL-2.0-only",
            "GPL-3.0-only",
            "GPL-3.0-or-later",
            "AGPL-3.0-only",
            "SSPL-1.0",
            "MIT AND GPL-3.0-only",
            "GPL-3.0-only OR AGPL-3.0-only",
            "GPL-2.0+",
        ):
            evaluation = self.status(expr)
            self.assertEqual(evaluation.status, "blocked", expr)
            self.assertFalse(evaluation.unknown, expr)
            self.assertTrue(any("copyleft" in reason for reason in evaluation.reasons), expr)

    def test_strong_copyleft_as_optional_or_branch_is_review_not_blocked(self) -> None:
        evaluation = self.status("MIT OR GPL-3.0-only")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("optional-copyleft-branch", evaluation.flags)
        self.assertEqual(evaluation.selected, ("MIT",))
        self.assertIn("GPL-3.0-only", evaluation.recommendation)

    def test_gpl_with_exception_is_still_blocked(self) -> None:
        # The exception is not whitelisted, so the component is blocked and
        # counted as "unknown" (unconfirmable exception) under the policy notes.
        evaluation = self.status("GPL-3.0-only WITH Classpath-exception-2.0")
        self.assertEqual(evaluation.status, "blocked")
        self.assertTrue(evaluation.unknown)
        self.assertTrue(any("exception-not-whitelisted" in reason for reason in evaluation.reasons))

    def test_unknown_unlicensed_missing_malformed_are_blocked(self) -> None:
        for expr in (
            "MIT OR FooBar-1.0",
            "Some-Custom-License",
            "LicenseRef-Custom",
            "UNLICENSED",
            "MIT OR UNLICENSED",
            "MIT OR",
            "(MIT AND Apache-2.0",
            "MIT WITH",
            "",
            "   ",
            None,
        ):
            evaluation = self.status(expr)
            self.assertEqual(evaluation.status, "blocked", repr(expr))
            self.assertTrue(evaluation.unknown, repr(expr))

    def test_unlicensed_reason_is_not_duplicated_as_unknown_token(self) -> None:
        evaluation = self.status("UNLICENSED")
        self.assertEqual(evaluation.reasons, ("unlicensed: UNLICENSED",))

    def test_mpl_is_allowed_but_review(self) -> None:
        for expr in ("MPL-2.0", "MIT OR MPL-2.0"):
            evaluation = self.status(expr)
            self.assertEqual(evaluation.status, "review", expr)
            self.assertIn("MPL-2.0", evaluation.flags, expr)
            self.assertIn("版权", evaluation.recommendation, expr)

    def test_mp_and_optional_copyleft_inside_and(self) -> None:
        evaluation = self.status("MIT AND (GPL-3.0-only OR Apache-2.0)")
        self.assertEqual(evaluation.status, "review")
        self.assertIn("contains-AND", evaluation.flags)
        self.assertIn("optional-copyleft-branch", evaluation.flags)
        self.assertEqual(evaluation.selected, ("MIT", "Apache-2.0"))

    def test_operators_are_case_insensitive(self) -> None:
        evaluation = self.status("MIT or Apache-2.0")
        self.assertEqual(evaluation.status, "allowed")
        self.assertEqual(evaluation.selected, ("MIT",))

    def test_policy_document_lists_rules_and_allowlist(self) -> None:
        doc = license_policy.policy_document()
        self.assertEqual(doc["policyVersion"], license_policy.POLICY_VERSION)
        self.assertIn("MIT", doc["allowed"])
        self.assertIn("MPL-2.0", doc["allowed"])
        self.assertIn("MPL-2.0", doc["reviewLicenses"])
        self.assertIn("LLVM-exception", doc["withExceptions"])
        self.assertIn("GPL-3.0-only", doc["strongCopyleft"])
        self.assertIn("LGPL-2.1-or-later", doc["weakCopyleft"])
        self.assertTrue(doc["reviewRules"])


# ---------------------------------------------------------------------------
# 2. Common helpers
# ---------------------------------------------------------------------------


class CommonHelperTests(unittest.TestCase):
    def test_parse_cargo_lock(self) -> None:
        text = (
            "version = 4\n\n"
            "[[package]]\n"
            'name = "app"\n'
            'version = "0.1.0"\n\n'
            "[[package]]\n"
            'name = "serde"\n'
            'version = "1.0.230"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            'checksum = "' + "a" * 64 + '"\n'
        )
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "Cargo.lock"
            path.write_text(text, encoding="utf-8")
            packages = license_common.parse_cargo_lock(path)
        self.assertEqual(len(packages), 2)
        self.assertEqual(packages[0]["source"], None)
        self.assertEqual(packages[1]["name"], "serde")
        self.assertEqual(packages[1]["checksum"], "a" * 64)
        external = license_common.external_cargo_packages(packages)
        self.assertEqual([pkg["name"] for pkg in external], ["serde"])

    def test_parse_cargo_lock_rejects_duplicates(self) -> None:
        text = (
            "[[package]]\n"
            'name = "dup"\n'
            'version = "1.0.0"\n\n'
            "[[package]]\n"
            'name = "dup"\n'
            'version = "1.0.0"\n'
        )
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "Cargo.lock"
            path.write_text(text, encoding="utf-8")
            with self.assertRaises(license_common.CacheError):
                license_common.parse_cargo_lock(path)

    def test_normalize_repository(self) -> None:
        self.assertEqual(
            license_common.normalize_repository("git+https://github.com/a/b.git"),
            "https://github.com/a/b",
        )
        self.assertEqual(
            license_common.normalize_repository({"url": "git+https://github.com/a/b.git", "type": "git"}),
            "https://github.com/a/b",
        )
        self.assertEqual(
            license_common.normalize_repository("git://github.com/a/b.git"),
            "https://github.com/a/b",
        )
        self.assertEqual(
            license_common.normalize_repository("ssh://git@github.com/a/b.git"),
            "https://github.com/a/b",
        )
        self.assertEqual(
            license_common.normalize_repository("git@github.com:a/b.git"),
            "https://github.com/a/b",
        )
        self.assertEqual(license_common.normalize_repository("github:a/b"), "https://github.com/a/b")
        self.assertIsNone(license_common.normalize_repository(None))
        self.assertIsNone(license_common.normalize_repository(""))
        self.assertIsNone(license_common.normalize_repository("/Users/someone/local/repo"))
        self.assertIsNone(license_common.normalize_repository("file:///tmp/repo"))

    def test_component_purl(self) -> None:
        self.assertEqual(license_common.component_purl("cargo", "serde", "1.0.230"), "pkg:cargo/serde@1.0.230")
        self.assertEqual(license_common.component_purl("npm", "typescript", "7.0.2"), "pkg:npm/typescript@7.0.2")
        self.assertEqual(
            license_common.component_purl("npm", "@xterm/xterm", "6.0.0"),
            "pkg:npm/%40xterm/xterm@6.0.0",
        )

    def test_decode_integrity_sha512(self) -> None:
        raw = bytes(range(32))
        integrity = "sha512-" + base64.b64encode(raw).decode("ascii")
        hashes, note = license_common.decode_integrity(integrity)
        self.assertIsNone(note)
        self.assertEqual(hashes, [{"alg": "SHA-512", "content": raw.hex()}])

    def test_decode_integrity_invalid_records_note(self) -> None:
        hashes, note = license_common.decode_integrity("not-an-integrity")
        self.assertEqual(hashes, [])
        self.assertIsNotNone(note)
        self.assertIn("unparsed integrity", note)
        hashes, note = license_common.decode_integrity(None)
        self.assertEqual(hashes, [])
        self.assertIsNotNone(note)

    def test_cyclonedx_licenses_forms(self) -> None:
        self.assertEqual(license_common.cyclonedx_licenses("MIT"), [{"license": {"id": "MIT"}}])
        self.assertEqual(
            license_common.cyclonedx_licenses("MPL-2.0"), [{"license": {"id": "MPL-2.0"}}]
        )
        self.assertEqual(
            license_common.cyclonedx_licenses("MIT OR Apache-2.0"),
            [{"expression": "MIT OR Apache-2.0"}],
        )
        self.assertEqual(
            license_common.cyclonedx_licenses("Apache-2.0 WITH LLVM-exception"),
            [{"expression": "Apache-2.0 WITH LLVM-exception"}],
        )
        self.assertEqual(
            license_common.cyclonedx_licenses("MIT/Apache-2.0"),
            [{"license": {"name": "MIT/Apache-2.0"}}],
        )
        self.assertEqual(
            license_common.cyclonedx_licenses("GPL-3.0-only"),
            [{"license": {"name": "GPL-3.0-only"}}],
        )
        self.assertEqual(
            license_common.cyclonedx_licenses(None), [{"license": {"name": "NOASSERTION"}}]
        )

    def test_diff_documents_ignores_timestamp_and_keys_components(self) -> None:
        expected = {
            "metadata": {"timestamp": "a"},
            "components": [{"bom-ref": "pkg:cargo/a@1", "name": "a"}],
        }
        actual = {
            "metadata": {"timestamp": "b"},
            "components": [{"bom-ref": "pkg:cargo/a@1", "name": "a"}],
        }
        lines, total = license_common.diff_documents(
            expected, actual, ignore_paths=(("metadata", "timestamp"),)
        )
        self.assertEqual(total, 0)
        actual["components"][0]["name"] = "changed"
        lines, total = license_common.diff_documents(
            expected, actual, ignore_paths=(("metadata", "timestamp"),)
        )
        self.assertEqual(total, 1)
        self.assertIn("components", lines[0])


# ---------------------------------------------------------------------------
# 3. Fixture SBOM / audit generation + --check drift
# ---------------------------------------------------------------------------


class SbomAuditFixtureTests(TempRepoTestCase):
    def test_generate_writes_cyclonedx_sbom_and_audit(self) -> None:
        write_fixture_repo(self.root)
        code = generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root)
        self.assertEqual(code, 0)
        self.assertTrue(sbom_path(self.root).is_file())
        self.assertTrue(audit_path(self.root).is_file())

        sbom = read_json(sbom_path(self.root))
        self.assertEqual(sbom["bomFormat"], "CycloneDX")
        self.assertEqual(sbom["specVersion"], "1.5")
        self.assertEqual(sbom["version"], 1)
        self.assertTrue(sbom["serialNumber"].startswith("urn:uuid:"))
        metadata = sbom["metadata"]
        self.assertEqual(metadata["timestamp"], TIMESTAMP)
        self.assertEqual(
            metadata["tools"],
            [{"vendor": "Auronex", "name": "auronex-release-scripts", "version": "0.1.0"}],
        )
        app = metadata["component"]
        self.assertEqual(app["type"], "application")
        self.assertEqual(app["name"], "Auronex Remote Access Studio")
        self.assertEqual(app["version"], "0.1.0")
        self.assertEqual(app["purl"], "pkg:generic/auronex-remote-access-studio@0.1.0")

        components = sbom["components"]
        self.assertEqual(len(components), 4)
        by_ref = {component["bom-ref"]: component for component in components}
        self.assertEqual(
            sorted(by_ref),
            [
                "pkg:cargo/alpha@1.0.0",
                "pkg:cargo/beta@2.0.0",
                "pkg:npm/build-tool@0.5.0",
                "pkg:npm/ui-lib@1.2.3",
            ],
        )
        # Application itself is only metadata.component, never in components.
        self.assertNotIn("pkg:generic/auronex-remote-access-studio@0.1.0", by_ref)

        alpha = by_ref["pkg:cargo/alpha@1.0.0"]
        self.assertEqual(alpha["type"], "library")
        self.assertEqual(alpha["name"], "alpha")
        self.assertEqual(alpha["version"], "1.0.0")
        self.assertEqual(alpha["licenses"], [{"license": {"id": "MIT"}}])
        self.assertEqual(alpha["hashes"], [{"alg": "SHA-256", "content": make_checksum("alpha", "1.0.0")}])
        self.assertEqual(alpha["externalReferences"][0], {"type": "vcs", "url": "https://github.com/example/alpha"})
        self.assertIn({"type": "website", "url": "https://alpha.example"}, alpha["externalReferences"])
        props = {item["name"]: item["value"] for item in alpha["properties"]}
        self.assertEqual(props["auronex:ecosystem"], "cargo")
        self.assertEqual(props["auronex:scope"], "runtime")
        self.assertIn("Cargo.lock", props["auronex:scopeNote"])
        self.assertEqual(props["auronex:licenseStatus"], "allowed")

        beta = by_ref["pkg:cargo/beta@2.0.0"]
        self.assertEqual(beta["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        # no repository, only homepage website reference
        self.assertEqual(beta["externalReferences"], [{"type": "website", "url": "https://beta.example"}])

        ui_lib = by_ref["pkg:npm/ui-lib@1.2.3"]
        raw_integrity = make_integrity("ui-lib", "1.2.3")
        expected_hex = base64.b64decode(raw_integrity.split("-", 1)[1]).hex()
        self.assertEqual(ui_lib["hashes"], [{"alg": "SHA-512", "content": expected_hex}])
        ui_props = {item["name"]: item["value"] for item in ui_lib["properties"]}
        self.assertEqual(ui_props["auronex:ecosystem"], "npm")
        self.assertEqual(ui_props["auronex:scope"], "runtime")

        build_tool = by_ref["pkg:npm/build-tool@0.5.0"]
        self.assertEqual(build_tool["licenses"], [{"license": {"id": "MPL-2.0"}}])
        build_props = {item["name"]: item["value"] for item in build_tool["properties"]}
        self.assertEqual(build_props["auronex:scope"], "build")
        self.assertEqual(build_props["auronex:licenseStatus"], "review")
        self.assertNotIn("externalReferences", build_tool)

        audit = read_json(audit_path(self.root))
        self.assertEqual(audit["schemaVersion"], 1)
        self.assertEqual(audit["version"], "0.1.0")
        self.assertEqual(audit["generatedAt"], TIMESTAMP)
        self.assertEqual(
            audit["summary"],
            {"total": 4, "cargo": 2, "npm": 2, "allowed": 3, "review": 1, "blocked": 0, "unknown": 0},
        )
        self.assertEqual(audit["blocked"], [])
        self.assertEqual(len(audit["review"]), 1)
        review = audit["review"][0]
        self.assertEqual((review["ecosystem"], review["name"], review["version"]), ("npm", "build-tool", "0.5.0"))
        self.assertEqual(review["license"], "MPL-2.0")
        self.assertEqual(review["status"], "review")
        self.assertIn("MPL-2.0", review["flags"])
        self.assertTrue(review["reason"])
        self.assertIn("版权", review["recommendation"])
        self.assertEqual(review["selected"], ["MPL-2.0"])
        self.assertEqual(audit["licenseCounts"], {"MIT": 2, "MIT OR Apache-2.0": 1, "MPL-2.0": 1})
        self.assertEqual(audit["inputs"]["cargoExternalPackages"], 2)
        self.assertEqual(audit["inputs"]["npmPackages"], 2)
        self.assertEqual(audit["policy"]["allowed"][0], "0BSD")
        self.assertIn("reviewRules", audit["policy"])
        self.assertTrue(audit["artifacts"]["sbom"].startswith("release/0.1.0/"))

        # No local absolute paths may leak into release artifacts.
        for path in (sbom_path(self.root), audit_path(self.root)):
            text = path.read_text(encoding="utf-8")
            self.assertNotIn(str(self.root), text)
            self.assertNotIn("/Users/", text)

    def test_generate_is_deterministic(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        first_sbom = sbom_path(self.root).read_text(encoding="utf-8")
        first_audit = audit_path(self.root).read_text(encoding="utf-8")
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        self.assertEqual(sbom_path(self.root).read_text(encoding="utf-8"), first_sbom)
        self.assertEqual(audit_path(self.root).read_text(encoding="utf-8"), first_audit)

    def test_check_passes_when_in_sync_and_ignores_timestamps(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 0)

        sbom = read_json(sbom_path(self.root))
        sbom["metadata"]["timestamp"] = "1999-01-01T00:00:00Z"
        license_common.write_json(sbom_path(self.root), sbom)
        audit = read_json(audit_path(self.root))
        audit["generatedAt"] = "1999-01-01T00:00:00Z"
        license_common.write_json(audit_path(self.root), audit)
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 0)

    def test_check_detects_sbom_drift(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        sbom = read_json(sbom_path(self.root))
        alpha = next(c for c in sbom["components"] if c["name"] == "alpha")
        alpha["licenses"] = [{"license": {"id": "Apache-2.0"}}]
        license_common.write_json(sbom_path(self.root), sbom)
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)

    def test_check_detects_component_count_drift(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        sbom = read_json(sbom_path(self.root))
        sbom["components"].pop()
        license_common.write_json(sbom_path(self.root), sbom)
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)

    def test_check_detects_audit_drift(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        audit = read_json(audit_path(self.root))
        audit["summary"]["allowed"] += 1
        license_common.write_json(audit_path(self.root), audit)
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)

    def test_check_fails_when_outputs_missing(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        sbom_path(self.root).unlink()
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)

    def test_check_fails_when_lockfile_drifted_from_cache(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        lock = self.root / "src-tauri" / "Cargo.lock"
        lock.write_text(lock.read_text(encoding="utf-8") + "\n# changed\n", encoding="utf-8")
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 1)

        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        pnpm = self.root / "pnpm-lock.yaml"
        pnpm.write_text(pnpm.read_text(encoding="utf-8") + "# changed\n", encoding="utf-8")
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)

    def test_check_fails_when_cache_missing(self) -> None:
        write_fixture_repo(self.root)
        (self.root / "scripts" / "data" / "cargo-inventory.json").unlink()
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)
        self.assertEqual(generate_sbom.main([], repo_root=self.root), 1)

    def test_check_fails_when_inventory_checksum_differs_from_lock(self) -> None:
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        path = self.root / "scripts" / "data" / "cargo-inventory.json"
        inventory = read_json(path)
        inventory["alpha@1.0.0"]["checksum"] = "b" * 64
        license_common.write_json(path, inventory, sort_keys=True)
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)

    def test_blocked_component_writes_files_and_exits_one(self) -> None:
        cargo = DEFAULT_CARGO + [
            {
                "name": "copyleft-lib",
                "version": "9.9.9",
                "license": "GPL-3.0-only",
                "repository": "https://github.com/example/copyleft",
                "homepage": None,
            }
        ]
        comp_texts = dict(DEFAULT_COMP_TEXTS)
        comp_texts["cargo:copyleft-lib@9.9.9"] = []
        gaps = dict(DEFAULT_GAPS)
        gaps["cargo:copyleft-lib@9.9.9"] = {"reason": "no-upstream-license-file", "detail": "fixture"}
        write_fixture_repo(self.root, cargo=cargo, comp_texts=comp_texts, gaps=gaps)

        code = generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root)
        self.assertEqual(code, 1)
        self.assertTrue(sbom_path(self.root).is_file())
        self.assertTrue(audit_path(self.root).is_file())
        audit = read_json(audit_path(self.root))
        self.assertEqual(audit["summary"]["blocked"], 1)
        self.assertEqual(audit["summary"]["unknown"], 0)
        self.assertEqual(len(audit["blocked"]), 1)
        blocked = audit["blocked"][0]
        self.assertEqual(blocked["name"], "copyleft-lib")
        self.assertEqual(blocked["license"], "GPL-3.0-only")
        self.assertTrue(any("strong-copyleft-required" in reason for reason in blocked["reasons"]))
        # SBOM still records the raw blocked license (as a name) and status property.
        sbom = read_json(sbom_path(self.root))
        component = next(c for c in sbom["components"] if c["name"] == "copyleft-lib")
        self.assertEqual(component["licenses"], [{"license": {"name": "GPL-3.0-only"}}])
        props = {item["name"]: item["value"] for item in component["properties"]}
        self.assertEqual(props["auronex:licenseStatus"], "blocked")
        self.assertEqual(generate_sbom.main(["--check"], repo_root=self.root), 1)

    def test_unknown_license_is_blocked_and_counted_as_unknown(self) -> None:
        cargo = DEFAULT_CARGO + [
            {
                "name": "mystery-lib",
                "version": "0.0.1",
                "license": "Custom-Mystery-1.0",
                "repository": None,
                "homepage": None,
            }
        ]
        comp_texts = dict(DEFAULT_COMP_TEXTS)
        comp_texts["cargo:mystery-lib@0.0.1"] = []
        gaps = dict(DEFAULT_GAPS)
        gaps["cargo:mystery-lib@0.0.1"] = {"reason": "no-upstream-license-file", "detail": "fixture"}
        write_fixture_repo(self.root, cargo=cargo, comp_texts=comp_texts, gaps=gaps)
        code = generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root)
        self.assertEqual(code, 1)
        audit = read_json(audit_path(self.root))
        self.assertEqual(audit["summary"]["blocked"], 1)
        self.assertEqual(audit["summary"]["unknown"], 1)
        self.assertTrue(audit["blocked"][0]["unknown"])
        self.assertTrue(any("unknown-license-token" in r for r in audit["blocked"][0]["reasons"]))

    def test_missing_license_and_legacy_slash_form(self) -> None:
        cargo = DEFAULT_CARGO + [
            {
                "name": "legacy-lib",
                "version": "1.0.0",
                "license": "MIT/Apache-2.0",
                "repository": None,
                "homepage": None,
            },
            {
                "name": "no-license-lib",
                "version": "1.0.0",
                "license": None,
                "repository": None,
                "homepage": None,
            },
        ]
        comp_texts = dict(DEFAULT_COMP_TEXTS)
        comp_texts["cargo:legacy-lib@1.0.0"] = []
        comp_texts["cargo:no-license-lib@1.0.0"] = []
        gaps = dict(DEFAULT_GAPS)
        gaps["cargo:legacy-lib@1.0.0"] = {"reason": "no-upstream-license-file", "detail": "fixture"}
        gaps["cargo:no-license-lib@1.0.0"] = {"reason": "no-upstream-license-file", "detail": "fixture"}
        write_fixture_repo(self.root, cargo=cargo, comp_texts=comp_texts, gaps=gaps)

        code = generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root)
        self.assertEqual(code, 1)
        sbom = read_json(sbom_path(self.root))
        by_name = {c["name"]: c for c in sbom["components"]}
        self.assertEqual(by_name["legacy-lib"]["licenses"], [{"license": {"name": "MIT/Apache-2.0"}}])
        legacy_props = {item["name"]: item["value"] for item in by_name["legacy-lib"]["properties"]}
        self.assertEqual(legacy_props["auronex:licenseStatus"], "allowed")
        self.assertEqual(by_name["no-license-lib"]["licenses"], [{"license": {"name": "NOASSERTION"}}])
        audit = read_json(audit_path(self.root))
        self.assertEqual(audit["summary"]["blocked"], 1)
        self.assertEqual(audit["summary"]["unknown"], 1)
        self.assertEqual(audit["blocked"][0]["name"], "no-license-lib")
        self.assertIn("missing-license", audit["blocked"][0]["reasons"][0])

    def test_source_date_epoch_and_explicit_timestamp(self) -> None:
        write_fixture_repo(self.root)
        with mock.patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "0"}):
            self.assertEqual(generate_sbom.main([], repo_root=self.root), 0)
        sbom = read_json(sbom_path(self.root))
        self.assertEqual(sbom["metadata"]["timestamp"], "1970-01-01T00:00:00Z")
        audit = read_json(audit_path(self.root))
        self.assertEqual(audit["generatedAt"], "1970-01-01T00:00:00Z")

        with mock.patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "0"}):
            self.assertEqual(
                generate_sbom.resolve_timestamp(self.root, "2026-05-06T07:08:09Z"),
                "2026-05-06T07:08:09Z",
            )

    def test_invalid_cli_argument_exits_two(self) -> None:
        with self.assertRaises(SystemExit) as ctx:
            generate_sbom.main(["--no-such-option"], repo_root=self.root)
        self.assertEqual(ctx.exception.code, 2)


# ---------------------------------------------------------------------------
# 4. check_licenses.py
# ---------------------------------------------------------------------------


class CheckLicensesTests(unittest.TestCase):
    def test_multiple_license_entries_are_treated_as_and(self) -> None:
        sbom = {
            "bomFormat": "CycloneDX",
            "specVersion": "1.5",
            "metadata": {"component": {"name": "app", "version": "0.1.0"}},
            "components": [
                {
                    "type": "library",
                    "name": "multi",
                    "version": "1.0.0",
                    "purl": "pkg:cargo/multi@1.0.0",
                    "licenses": [
                        {"license": {"id": "MIT"}},
                        {"license": {"id": "Apache-2.0"}},
                    ],
                }
            ],
        }
        result = check_licenses.evaluate_sbom(sbom)
        self.assertEqual(result["summary"]["review"], 1)
        self.assertEqual(result["summary"]["blocked"], 0)
        self.assertIn("contains-AND", result["review"][0]["flags"])

    def test_structure_validation(self) -> None:
        base = {
            "bomFormat": "CycloneDX",
            "specVersion": "1.5",
            "metadata": {"component": {"name": "app", "version": "0.1.0"}},
            "components": [
                {
                    "type": "library",
                    "name": "a",
                    "version": "1.0.0",
                    "purl": "pkg:cargo/a@1.0.0",
                    "licenses": [{"license": {"id": "MIT"}}],
                }
            ],
        }
        self.assertEqual(check_licenses.evaluate_sbom(base)["summary"]["allowed"], 1)
        bad_cases = []
        bad = json.loads(json.dumps(base))
        bad["bomFormat"] = "SPDX"
        bad_cases.append(bad)
        bad = json.loads(json.dumps(base))
        bad["specVersion"] = "1.4"
        bad_cases.append(bad)
        bad = json.loads(json.dumps(base))
        bad["components"] = []
        bad_cases.append(bad)
        bad = json.loads(json.dumps(base))
        bad["components"][0]["purl"] = ""
        bad_cases.append(bad)
        bad = json.loads(json.dumps(base))
        bad["components"][0]["purl"] = "pkg:generic/a@1.0.0"  # no ecosystem property and not cargo/npm
        bad_cases.append(bad)
        bad = json.loads(json.dumps(base))
        bad["metadata"] = {}
        bad_cases.append(bad)
        for case in bad_cases:
            with self.assertRaises(check_licenses.SbomError):
                check_licenses.evaluate_sbom(case)


class CheckLicensesFixtureTests(TempRepoTestCase):
    def setUp(self) -> None:
        super().setUp()
        write_fixture_repo(self.root)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)

    def test_passes_and_writes_json_out(self) -> None:
        out = self.root / "check-result.json"
        code = check_licenses.main(
            ["--sbom", str(sbom_path(self.root)), "--audit", str(audit_path(self.root)), "--json-out", str(out)],
            repo_root=self.root,
        )
        self.assertEqual(code, 0)
        result = read_json(out)
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["summary"]["total"], 4)
        self.assertTrue(result["consistentWithAudit"])
        self.assertEqual(result["auditMismatches"], [])
        self.assertEqual(result["review"][0]["name"], "build-tool")

    def test_default_paths_work(self) -> None:
        self.assertEqual(check_licenses.main([], repo_root=self.root), 0)

    def test_blocked_license_in_sbom_fails(self) -> None:
        sbom = read_json(sbom_path(self.root))
        alpha = next(c for c in sbom["components"] if c["name"] == "alpha")
        alpha["licenses"] = [{"license": {"id": "GPL-3.0-only"}}]
        license_common.write_json(sbom_path(self.root), sbom)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_unknown_license_token_in_sbom_fails(self) -> None:
        sbom = read_json(sbom_path(self.root))
        alpha = next(c for c in sbom["components"] if c["name"] == "alpha")
        alpha["licenses"] = [{"license": {"name": "Some-Custom-Token"}}]
        license_common.write_json(sbom_path(self.root), sbom)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_missing_or_empty_licenses_fails(self) -> None:
        sbom = read_json(sbom_path(self.root))
        alpha = next(c for c in sbom["components"] if c["name"] == "alpha")
        alpha.pop("licenses", None)
        license_common.write_json(sbom_path(self.root), sbom)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

        alpha["licenses"] = []
        license_common.write_json(sbom_path(self.root), sbom)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_legacy_slash_name_is_allowed(self) -> None:
        cargo = [dict(DEFAULT_CARGO[0], license="MIT/Apache-2.0"), dict(DEFAULT_CARGO[1])]
        write_fixture_repo(self.root, cargo=cargo)
        self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=self.root), 0)
        sbom = read_json(sbom_path(self.root))
        alpha = next(c for c in sbom["components"] if c["name"] == "alpha")
        self.assertEqual(alpha["licenses"], [{"license": {"name": "MIT/Apache-2.0"}}])
        audit = read_json(audit_path(self.root))
        self.assertEqual(audit["summary"]["allowed"], 3)
        self.assertEqual(audit["summary"]["blocked"], 0)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 0)

    def test_audit_summary_mismatch_fails(self) -> None:
        audit = read_json(audit_path(self.root))
        audit["summary"]["allowed"] = 999
        license_common.write_json(audit_path(self.root), audit)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_audit_review_entry_mismatch_fails(self) -> None:
        audit = read_json(audit_path(self.root))
        audit["review"][0]["recommendation"] = "tampered recommendation"
        license_common.write_json(audit_path(self.root), audit)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_audit_missing_field_fails(self) -> None:
        audit = read_json(audit_path(self.root))
        audit.pop("blocked")
        license_common.write_json(audit_path(self.root), audit)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_audit_license_counts_mismatch_fails(self) -> None:
        audit = read_json(audit_path(self.root))
        audit["licenseCounts"]["MIT"] = 99
        license_common.write_json(audit_path(self.root), audit)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_explicit_missing_audit_fails_but_absent_default_is_skipped(self) -> None:
        audit_path(self.root).unlink()
        self.assertEqual(check_licenses.main([], repo_root=self.root), 0)
        self.assertEqual(
            check_licenses.main(["--sbom", str(sbom_path(self.root)), "--audit", str(audit_path(self.root))], repo_root=self.root),
            1,
        )

    def test_missing_or_invalid_sbom_fails(self) -> None:
        self.assertEqual(check_licenses.main(["--sbom", str(self.root / "nope.json")], repo_root=self.root), 1)
        bad = self.root / "bad.json"
        bad.write_text("{not json", encoding="utf-8")
        self.assertEqual(check_licenses.main(["--sbom", str(bad)], repo_root=self.root), 1)
        sbom = read_json(sbom_path(self.root))
        sbom["bomFormat"] = "SPDX"
        license_common.write_json(sbom_path(self.root), sbom)
        self.assertEqual(check_licenses.main([], repo_root=self.root), 1)

    def test_invalid_cli_argument_exits_two(self) -> None:
        with self.assertRaises(SystemExit) as ctx:
            check_licenses.main(["--bogus"], repo_root=self.root)
        self.assertEqual(ctx.exception.code, 2)


# ---------------------------------------------------------------------------
# 5. generate_notices.py
# ---------------------------------------------------------------------------


class NoticesFixtureTests(TempRepoTestCase):
    def setUp(self) -> None:
        super().setUp()
        write_fixture_repo(self.root)

    def test_generated_notices_cover_index_texts_and_gaps(self) -> None:
        code = generate_notices.main([], repo_root=self.root)
        self.assertEqual(code, 0)
        path = notices_path(self.root)
        self.assertTrue(path.is_file())
        content = path.read_text(encoding="utf-8")

        self.assertIn("# 第三方组件许可证通知（Third-Party Notices）", content)
        self.assertIn("Auronex Remote Access Studio 0.1.0", content)
        self.assertIn("Auronex Proprietary License", content)
        self.assertIn("Copyright (c) 2026 Wylnexus", content)
        self.assertIn("LICENSE", content)
        self.assertIn("Rust 外部包（`src-tauri/Cargo.lock`）2 个", content)
        self.assertIn("npm 包（`pnpm-lock.yaml`）2 个", content)
        self.assertIn("runtime 1 个、build 1 个", content)
        self.assertIn("合计 **4** 个组件", content)
        self.assertIn("唯一许可证/通知文本 **4** 份", content)
        self.assertIn("**3/4**", content)
        self.assertIn("文本缺口 **1** 个", content)
        self.assertIn("允许 3 个；复核 1 个", content)

        # Component index rows.
        self.assertIn("| `alpha` 1.0.0 | MIT | https://github.com/example/alpha |", content)
        self.assertIn("| `beta` 2.0.0 | MIT OR Apache-2.0 | https://crates.io/crates/beta |", content)
        self.assertIn("| `ui-lib` 1.2.3 | runtime | MIT | https://github.com/example/ui-lib |", content)
        self.assertIn("| `build-tool` 0.5.0 | build | MPL-2.0 | https://www.npmjs.com/package/build-tool |", content)
        self.assertIn("| `build-tool` 0.5.0 | build | MPL-2.0 | https://www.npmjs.com/package/build-tool | 缺口 |", content)

        # Text sections: deduplicated MIT text appears once and lists both components.
        self.assertEqual(content.count("MIT License\n\nCopyright (c) 2026 Alpha Authors"), 1)
        self.assertIn("`alpha` 1.0.0、`beta` 2.0.0", content)
        self.assertIn("Apache License\nVersion 2.0, January 2004", content)
        self.assertIn("### 2.2 通知文本 / NOTICE（1 份）", content)
        self.assertIn("Third-party notices for the fixture components.", content)
        self.assertIn("Copyright (c) 2026 UI Lib Authors", content)

        # Gap section.
        self.assertIn("## 4. 缺口清单", content)
        self.assertIn("上游发布包未包含 LICENSE/COPYING/NOTICE 文件", content)
        self.assertIn("| `build-tool` 0.5.0 | npm | MPL-2.0 | https://www.npmjs.com/package/build-tool |", content)

        # Review table and Q-18 note.
        self.assertIn("## 5. 合规提示与消费侧选择", content)
        self.assertIn("| `build-tool` 0.5.0 | npm | MPL-2.0 |", content)
        self.assertIn("保留版权与许可证声明", content)

        # Deterministic and free of local absolute paths.
        self.assertNotIn(str(self.root), content)
        self.assertNotIn("/Users/", content)
        first = content
        self.assertEqual(generate_notices.main([], repo_root=self.root), 0)
        self.assertEqual(path.read_text(encoding="utf-8"), first)

    def test_check_passes_then_detects_tamper_and_missing(self) -> None:
        self.assertEqual(generate_notices.main([], repo_root=self.root), 0)
        self.assertEqual(generate_notices.main(["--check"], repo_root=self.root), 0)

        path = notices_path(self.root)
        path.write_text(path.read_text(encoding="utf-8") + "\nTAMPERED\n", encoding="utf-8")
        self.assertEqual(generate_notices.main(["--check"], repo_root=self.root), 1)

        path.unlink()
        self.assertEqual(generate_notices.main(["--check"], repo_root=self.root), 1)

    def test_check_detects_text_cache_change(self) -> None:
        self.assertEqual(generate_notices.main([], repo_root=self.root), 0)
        cache = self.root / "scripts" / "data" / "license-texts.json"
        data = read_json(cache)
        key = text_digest(MIT_UI)
        data["texts"][key]["text"] = "changed text\n"
        license_common.write_json(cache, data, sort_keys=True)
        self.assertEqual(generate_notices.main(["--check"], repo_root=self.root), 1)

    def test_download_failed_gap_reason_is_rendered(self) -> None:
        gaps = {"npm:build-tool@0.5.0": {"reason": "download-failed", "detail": "HTTP 503"}}
        write_fixture_repo(self.root, gaps=gaps)
        self.assertEqual(generate_notices.main([], repo_root=self.root), 0)
        content = notices_path(self.root).read_text(encoding="utf-8")
        self.assertIn("tarball 下载或提取失败", content)

    def test_missing_text_cache_or_component_record_fails(self) -> None:
        cache = self.root / "scripts" / "data" / "license-texts.json"
        cache.unlink()
        self.assertEqual(generate_notices.main([], repo_root=self.root), 1)

        write_fixture_repo(self.root)
        data = read_json(cache)
        data["components"].pop("cargo:alpha@1.0.0")
        license_common.write_json(cache, data, sort_keys=True)
        self.assertEqual(generate_notices.main([], repo_root=self.root), 1)

    def test_invalid_cli_argument_exits_two(self) -> None:
        with self.assertRaises(SystemExit) as ctx:
            generate_notices.main(["--bogus"], repo_root=self.root)
        self.assertEqual(ctx.exception.code, 2)


# ---------------------------------------------------------------------------
# 6. Refresh (fake fetchers; no network)
# ---------------------------------------------------------------------------


class ExtractTests(unittest.TestCase):
    def test_normalize_text(self) -> None:
        raw = b"\xef\xbb\xbfMIT License  \r\n\r\nCopyright (c) 2026 X  \r\n\r\n"
        self.assertEqual(license_refresh.normalize_text(raw), "MIT License\n\nCopyright (c) 2026 X\n")
        self.assertEqual(license_refresh.normalize_text(b"   \n\n"), "")

    def test_extract_texts_from_tar_filters_dirs_and_honours_allow_nested(self) -> None:
        archive = make_tgz(
            {
                "demo-1.0.0/LICENSE": b"root license\n",
                "demo-1.0.0/NOTICE": b"root notice\n",
                "demo-1.0.0/tests/LICENSE": b"test fixture license\n",
                "demo-1.0.0/src/LICENSE": b"source license\n",
                "demo-1.0.0/sub/COPYING": b"nested copying\n",
                "demo-1.0.0/README.md": b"readme\n",
            }
        )
        nested = license_refresh.extract_texts_from_tar(archive, allow_nested=True)
        self.assertEqual(
            [name for name, _text in nested], ["LICENSE", "NOTICE", "sub/COPYING"]
        )
        root_only = license_refresh.extract_texts_from_tar(archive, allow_nested=False)
        self.assertEqual([name for name, _text in root_only], ["LICENSE", "NOTICE"])

    def test_extract_texts_from_directory(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "LICENSE").write_text("root\n", encoding="utf-8")
            (root / "NOTICE.txt").write_text("notice\n", encoding="utf-8")
            (root / "tests").mkdir()
            (root / "tests" / "LICENSE").write_text("ignored\n", encoding="utf-8")
            (root / "sub").mkdir()
            (root / "sub" / "COPYING").write_text("nested\n", encoding="utf-8")
            (root / "README.md").write_text("readme\n", encoding="utf-8")
            items = license_refresh.extract_texts_from_directory(root, allow_nested=True)
            self.assertEqual(
                [name for name, _text in items], ["LICENSE", "NOTICE.txt", "sub/COPYING"]
            )
            root_only = license_refresh.extract_texts_from_directory(root, allow_nested=False)
            self.assertEqual([name for name, _text in root_only], ["LICENSE", "NOTICE.txt"])

    def test_corrupt_tar_raises_network_error(self) -> None:
        with self.assertRaises(license_refresh.NetworkError):
            license_refresh.extract_texts_from_tar(b"not a tar archive")

    def test_text_collector_dedupes_by_content(self) -> None:
        collector = license_refresh.TextCollector()
        first = collector.add("LICENSE-MIT", "same text\n")
        second = collector.add("LICENSE", "same text\n")
        self.assertEqual(first, second)
        self.assertEqual(len(collector.texts), 1)
        self.assertEqual(collector.texts[first]["sourceFile"], "LICENSE-MIT")
        notice = collector.add("NOTICE", "notice text\n")
        self.assertEqual(collector.texts[notice]["kind"], "notice")


class RefreshTests(unittest.TestCase):
    def test_compute_npm_scopes(self) -> None:
        lock = {
            "lockfileVersion": "9.0",
            "importers": {
                ".": {
                    "dependencies": {"a": {"specifier": "1", "version": "1.0.0"}},
                    "devDependencies": {
                        "tool": {"specifier": "2", "version": "2.0.0(vite@3.0.0)"},
                    },
                }
            },
            "packages": {
                "a@1.0.0": {},
                "c@1.0.0": {},
                "tool@2.0.0": {},
                "d@1.0.0": {},
                "orphan@9.9.9": {},
            },
            "snapshots": {
                "a@1.0.0": {"dependencies": {"c": "1.0.0"}},
                "c@1.0.0": {},
                "tool@2.0.0(vite@3.0.0)": {"optionalDependencies": {"d": "1.0.0"}},
                "d@1.0.0": {},
                "orphan@9.9.9": {},
            },
        }
        scopes, unreachable, runtime = license_refresh.compute_npm_scopes(lock)
        self.assertEqual(scopes["a@1.0.0"], "runtime")
        self.assertEqual(scopes["c@1.0.0"], "runtime")
        self.assertEqual(scopes["tool@2.0.0"], "build")
        self.assertEqual(scopes["d@1.0.0"], "build")
        self.assertEqual(scopes["orphan@9.9.9"], "build")
        self.assertEqual(unreachable, ["orphan@9.9.9"])
        self.assertEqual(runtime, ["a@1.0.0", "c@1.0.0"])

    def test_tarball_urls(self) -> None:
        self.assertEqual(
            license_refresh.cargo_tarball_url("atk", "0.19.0"),
            "https://static.crates.io/crates/atk/atk-0.19.0.crate",
        )
        self.assertEqual(
            license_refresh.canonical_npm_tarball_url("@scope/pkg", "1.0.0"),
            "https://registry.npmjs.org/@scope/pkg/-/pkg-1.0.0.tgz",
        )
        self.assertEqual(
            license_refresh.safe_npm_tarball_url(
                "pkg", "1.0.0", {"tarball": "https://evil.example/pkg.tgz"}
            ),
            "https://registry.npmjs.org/pkg/-/pkg-1.0.0.tgz",
        )
        self.assertEqual(
            license_refresh.safe_npm_tarball_url(
                "pkg", "1.0.0", {"tarball": "https://registry.npmjs.org/pkg/-/pkg-1.0.0.tgz"}
            ),
            "https://registry.npmjs.org/pkg/-/pkg-1.0.0.tgz",
        )

    def test_with_retries_waits_at_least_one_second_and_retries_twice(self) -> None:
        sleeps: list[float] = []
        calls = {"count": 0}

        def always_fail():
            calls["count"] += 1
            raise license_refresh.HttpStatusError("https://example.invalid", 429)

        with self.assertRaises(license_refresh.RefreshError):
            license_refresh._with_retries(always_fail, "unit", backoff=1.0, sleep=sleeps.append)
        self.assertEqual(calls["count"], 3)
        self.assertEqual(sleeps, [1.0, 1.5])
        self.assertTrue(all(delay >= 1.0 for delay in sleeps))

    def test_with_retries_honours_retry_after(self) -> None:
        sleeps: list[float] = []
        calls = {"count": 0}

        def fail_once():
            calls["count"] += 1
            if calls["count"] == 1:
                raise license_refresh.HttpStatusError("https://example.invalid", 429, retry_after=3.0)
            return "ok"

        result = license_refresh._with_retries(fail_once, "unit", backoff=1.0, sleep=sleeps.append)
        self.assertEqual(result, "ok")
        self.assertEqual(sleeps, [3.0])

    def test_non_retryable_status_is_not_retried(self) -> None:
        sleeps: list[float] = []
        calls = {"count": 0}

        def not_found():
            calls["count"] += 1
            raise license_refresh.HttpStatusError("https://example.invalid", 404)

        with self.assertRaises(license_refresh.RefreshError):
            license_refresh._with_retries(not_found, "unit", backoff=1.0, sleep=sleeps.append)
        self.assertEqual(calls["count"], 1)
        self.assertEqual(sleeps, [])

    def _build_refresh_fixture(self, root: Path):
        (root / "src-tauri").mkdir(parents=True, exist_ok=True)
        cargo_lock = (
            "version = 4\n\n"
            "[[package]]\n"
            'name = "auronex-remote-access-studio"\n'
            'version = "0.1.0"\n\n'
            "[[package]]\n"
            'name = "local-crate"\n'
            'version = "0.1.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            f'checksum = "{make_checksum("local-crate", "0.1.0")}"\n\n'
            "[[package]]\n"
            'name = "tarball-crate"\n'
            'version = "0.2.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            f'checksum = "{make_checksum("tarball-crate", "0.2.0")}"\n'
        )
        (root / "src-tauri" / "Cargo.lock").write_text(cargo_lock, encoding="utf-8")
        (root / "pnpm-lock.yaml").write_text("# fixture pnpm lock\n", encoding="utf-8")

        pnpm_lock = {
            "lockfileVersion": "9.0",
            "importers": {
                ".": {
                    "dependencies": {"npm-local": {"specifier": "1.0.0", "version": "1.0.0"}},
                    "devDependencies": {
                        "npm-tarball": {"specifier": "2.0.0", "version": "2.0.0"},
                        "npm-nolice": {"specifier": "3.0.0", "version": "3.0.0"},
                    },
                }
            },
            "packages": {
                "npm-local@1.0.0": {"resolution": {"integrity": make_integrity("npm-local", "1.0.0")}},
                "npm-tarball@2.0.0": {"resolution": {"integrity": make_integrity("npm-tarball", "2.0.0")}},
                "npm-nolice@3.0.0": {"resolution": {"integrity": make_integrity("npm-nolice", "3.0.0")}},
            },
            "snapshots": {"npm-local@1.0.0": {}, "npm-tarball@2.0.0": {}, "npm-nolice@3.0.0": {}},
        }

        local_cargo_dir = root / "local-registry" / "local-crate-0.1.0"
        local_cargo_dir.mkdir(parents=True, exist_ok=True)
        (local_cargo_dir / "Cargo.toml").write_text(
            '[package]\nname = "local-crate"\nversion = "0.1.0"\n'
            'license = "MIT/Apache-2.0"\n'
            'repository = "https://github.com/example/local-crate"\n',
            encoding="utf-8",
        )
        (local_cargo_dir / "LICENSE-MIT").write_text(MIT_LOCAL, encoding="utf-8")
        (local_cargo_dir / "tests").mkdir(exist_ok=True)
        (local_cargo_dir / "tests" / "LICENSE").write_text("ignored test fixture\n", encoding="utf-8")

        local_npm_dir = root / "local-npm" / "npm-local"
        local_npm_dir.mkdir(parents=True, exist_ok=True)
        (local_npm_dir / "package.json").write_text(
            json.dumps(
                {
                    "name": "npm-local",
                    "version": "1.0.0",
                    "license": "MIT",
                    "repository": {"url": "git+https://github.com/example/npm-local.git", "type": "git"},
                }
            ),
            encoding="utf-8",
        )
        (local_npm_dir / "LICENSE").write_text(MIT_NPM_LOCAL, encoding="utf-8")

        parsed = license_common.parse_cargo_lock(root / "src-tauri" / "Cargo.lock")
        return parsed, pnpm_lock, local_cargo_dir, local_npm_dir

    def test_refresh_from_locks_with_fake_fetchers(self) -> None:
        with tempfile.TemporaryDirectory(prefix="auronex-refresh-test-") as tmp:
            root = Path(tmp)
            parsed, pnpm_lock, local_cargo_dir, local_npm_dir = self._build_refresh_fixture(root)
            data_dir = root / "scripts" / "data"
            json_urls: list[str] = []
            byte_urls: list[str] = []

            def fake_json(url: str):
                json_urls.append(url)
                if url == "https://crates.io/api/v1/crates/tarball-crate/0.2.0":
                    return {
                        "version": {
                            "license": "Apache-2.0 OR MIT",
                            "repository": "https://github.com/example/tarball-crate",
                            "homepage": None,
                        }
                    }
                if url == "https://registry.npmjs.org/npm-tarball/2.0.0":
                    return {
                        "license": "MIT",
                        "repository": "git+https://github.com/example/npm-tarball.git",
                        "dist": {"tarball": "https://registry.npmjs.org/npm-tarball/-/npm-tarball-2.0.0.tgz"},
                    }
                if url == "https://registry.npmjs.org/npm-nolice/3.0.0":
                    return {
                        "license": "ISC",
                        "repository": None,
                        "dist": {"tarball": "https://evil.example/npm-nolice-3.0.0.tgz"},
                    }
                raise AssertionError(f"unexpected metadata URL: {url}")

            def fake_bytes(url: str) -> bytes:
                byte_urls.append(url)
                if url == "https://static.crates.io/crates/tarball-crate/tarball-crate-0.2.0.crate":
                    return make_tgz(
                        {
                            "tarball-crate-0.2.0/Cargo.toml": b'[package]\nname = "tarball-crate"\n',
                            "tarball-crate-0.2.0/LICENSE": APACHE_CRATE.encode("utf-8"),
                        }
                    )
                if url == "https://registry.npmjs.org/npm-tarball/-/npm-tarball-2.0.0.tgz":
                    return make_tgz(
                        {
                            "package/package.json": b"{}",
                            "package/LICENSE": MIT_NPM_TARBALL.encode("utf-8"),
                        }
                    )
                if url == "https://registry.npmjs.org/npm-nolice/-/npm-nolice-3.0.0.tgz":
                    return make_tgz({"package/package.json": b"{}", "package/README.md": b"no license here\n"})
                raise AssertionError(f"unexpected download URL: {url}")

            result = license_refresh.refresh_from_locks(
                root,
                data_dir,
                parsed,
                pnpm_lock,
                fetch_bytes=fake_bytes,
                fetch_json=fake_json,
                log=lambda _message: None,
                retry_backoff=0.0,
                pacing=0.0,
                sleep=lambda _seconds: None,
                cargo_registry_index={"local-crate-0.1.0": local_cargo_dir},
                npm_local_packages={"npm-local@1.0.0": local_npm_dir},
            )
            self.assertEqual(len(result["cargo_inventory"]), 2)
            self.assertEqual(len(result["npm_inventory"]), 3)
            self.assertEqual(result["coverage"]["total"], 5)
            self.assertEqual(result["coverage"]["covered"], 4)
            self.assertEqual(result["coverage"]["gaps"], 1)
            self.assertNotIn("https://evil.example/npm-nolice-3.0.0.tgz", byte_urls)
            self.assertIn("https://registry.npmjs.org/npm-nolice/-/npm-nolice-3.0.0.tgz", byte_urls)
            self.assertIn("https://static.crates.io/crates/tarball-crate/tarball-crate-0.2.0.crate", byte_urls)
            self.assertTrue(all(url.startswith("https://") for url in byte_urls))
            self.assertFalse(any("evil.example" in url for url in json_urls + byte_urls))

            # Caches validate against lockfiles.
            cache = license_common.load_cache(root, data_dir)
            local_entry = cache.cargo_inventory["local-crate@0.1.0"]
            self.assertEqual(local_entry["license"], "MIT/Apache-2.0")
            self.assertEqual(local_entry["repository"], "https://github.com/example/local-crate")
            self.assertEqual(local_entry["checksum"], make_checksum("local-crate", "0.1.0"))
            tar_entry = cache.cargo_inventory["tarball-crate@0.2.0"]
            self.assertEqual(tar_entry["license"], "Apache-2.0 OR MIT")
            self.assertEqual(tar_entry["repository"], "https://github.com/example/tarball-crate")
            self.assertEqual(cache.npm_inventory["npm-local@1.0.0"]["scope"], "runtime")
            self.assertEqual(cache.npm_inventory["npm-tarball@2.0.0"]["scope"], "build")
            self.assertEqual(cache.npm_inventory["npm-nolice@3.0.0"]["scope"], "build")
            self.assertEqual(
                cache.npm_inventory["npm-local@1.0.0"]["repository"], "https://github.com/example/npm-local"
            )
            self.assertEqual(
                cache.npm_inventory["npm-tarball@2.0.0"]["integrity"], make_integrity("npm-tarball", "2.0.0")
            )
            self.assertEqual(cache.locks["cargo"]["lockSha256"], license_common.sha256_file(root / "src-tauri" / "Cargo.lock"))
            self.assertEqual(cache.locks["npm"]["lockSha256"], license_common.sha256_file(root / "pnpm-lock.yaml"))
            self.assertEqual(cache.locks["npm"]["runtimeCount"], 1)
            self.assertEqual(cache.locks["npm"]["buildCount"], 2)

            license_texts = read_json(data_dir / "license-texts.json")
            self.assertEqual(license_texts["gaps"], {
                "npm:npm-nolice@3.0.0": {
                    "reason": "no-upstream-license-file",
                    "detail": "npm tarball contains no LICENSE/COPYING/NOTICE file",
                }
            })
            self.assertEqual(license_texts["components"]["cargo:local-crate@0.1.0"]["source"], "cargo-local-registry")
            self.assertEqual(license_texts["components"]["cargo:tarball-crate@0.2.0"]["source"], "crate-tarball")
            self.assertEqual(license_texts["components"]["npm:npm-local@1.0.0"]["source"], "node_modules")
            self.assertEqual(license_texts["components"]["npm:npm-tarball@2.0.0"]["source"], "npm-tarball")
            # Ignored tests/LICENSE inside a crate is not collected.
            all_texts = [meta["text"] for meta in license_texts["texts"].values()]
            self.assertNotIn("ignored test fixture\n", all_texts)
            self.assertIn(MIT_LOCAL, all_texts)
            self.assertIn(APACHE_CRATE, all_texts)
            self.assertIn(MIT_NPM_LOCAL, all_texts)
            self.assertIn(MIT_NPM_TARBALL, all_texts)

            # Generated SBOM/audit/notices are coherent with refreshed caches.
            self.assertEqual(generate_sbom.main(["--timestamp", TIMESTAMP], repo_root=root), 0)
            sbom = read_json(sbom_path(root))
            self.assertEqual(len(sbom["components"]), 5)
            self.assertEqual(generate_notices.main([], repo_root=root), 0)
            notices = notices_path(root).read_text(encoding="utf-8")
            self.assertIn("文本缺口 **1** 个", notices)
            self.assertIn("| `npm-nolice` 3.0.0 | build | ISC |", notices)
            self.assertNotIn(str(root), notices)

            # Second refresh reuses cached texts and the final gap without downloading.
            def fail_if_called(url: str) -> bytes:
                raise AssertionError(f"download should have been reused: {url}")

            json_urls.clear()
            result2 = license_refresh.refresh_from_locks(
                root,
                data_dir,
                parsed,
                pnpm_lock,
                fetch_bytes=fail_if_called,
                fetch_json=fake_json,
                log=lambda _message: None,
                retry_backoff=0.0,
                pacing=0.0,
                sleep=lambda _seconds: None,
                cargo_registry_index={"local-crate-0.1.0": local_cargo_dir},
                npm_local_packages={"npm-local@1.0.0": local_npm_dir},
            )
            self.assertEqual(result2["coverage"]["gaps"], 1)
            self.assertEqual(result2["coverage"]["covered"], 4)

    def test_refresh_records_download_failures_as_gaps(self) -> None:
        with tempfile.TemporaryDirectory(prefix="auronex-refresh-fail-") as tmp:
            root = Path(tmp)
            parsed, pnpm_lock, local_cargo_dir, local_npm_dir = self._build_refresh_fixture(root)
            data_dir = root / "scripts" / "data"
            calls = {"bytes": 0}

            def fake_json(url: str):
                if "crates.io" in url:
                    return {"version": {"license": "MIT", "repository": None, "homepage": None}}
                return {"license": "MIT", "repository": None, "dist": {}}

            def failing_bytes(url: str) -> bytes:
                calls["bytes"] += 1
                raise license_refresh.HttpStatusError(url, 503)

            result = license_refresh.refresh_from_locks(
                root,
                data_dir,
                parsed,
                pnpm_lock,
                fetch_bytes=failing_bytes,
                fetch_json=fake_json,
                log=lambda _message: None,
                retry_backoff=0.0,
                pacing=0.0,
                sleep=lambda _seconds: None,
                cargo_registry_index={"local-crate-0.1.0": local_cargo_dir},
                npm_local_packages={"npm-local@1.0.0": local_npm_dir},
            )
            # 3 tarball jobs (1 cargo + 2 npm) x 3 attempts (initial + 2 retries).
            self.assertEqual(calls["bytes"], 9)
            gaps = result["license_texts"]["gaps"]
            self.assertEqual(set(gaps), {
                "cargo:tarball-crate@0.2.0",
                "npm:npm-tarball@2.0.0",
                "npm:npm-nolice@3.0.0",
            })
            for gap in gaps.values():
                self.assertEqual(gap["reason"], "download-failed")
            # Local texts were still extracted.
            self.assertEqual(result["license_texts"]["components"]["cargo:local-crate@0.1.0"]["texts"], [text_digest(MIT_LOCAL)])
            # Metadata failures are not fatal for text gaps; caches remain loadable.
            self.assertEqual(common_load_count(root, data_dir), 5)

    def test_refresh_metadata_failure_aborts_without_writing(self) -> None:
        with tempfile.TemporaryDirectory(prefix="auronex-refresh-meta-") as tmp:
            root = Path(tmp)
            parsed, pnpm_lock, local_cargo_dir, local_npm_dir = self._build_refresh_fixture(root)
            data_dir = root / "scripts" / "data"

            def failing_json(url: str):
                raise license_refresh.HttpStatusError(url, 503)

            with self.assertRaises(license_refresh.RefreshError) as ctx:
                license_refresh.refresh_from_locks(
                    root,
                    data_dir,
                    parsed,
                    pnpm_lock,
                    fetch_bytes=lambda _url: (_ for _ in ()).throw(AssertionError("should not download")),
                    fetch_json=failing_json,
                    log=lambda _message: None,
                    retry_backoff=0.0,
                    pacing=0.0,
                    sleep=lambda _seconds: None,
                    cargo_registry_index={"local-crate-0.1.0": local_cargo_dir},
                    npm_local_packages={"npm-local@1.0.0": local_npm_dir},
                )
            self.assertIn("元数据获取失败", str(ctx.exception))
            self.assertFalse((data_dir / "cargo-inventory.json").exists())
            self.assertFalse((data_dir / "npm-inventory.json").exists())
            self.assertFalse((data_dir / "license-texts.json").exists())
            self.assertFalse((data_dir / "locks.json").exists())


def common_load_count(root: Path, data_dir: Path) -> int:
    cache = license_common.load_cache(root, data_dir)
    return cache.cargo_external_count + cache.npm_count


# Texts used by refresh fixtures.
MIT_LOCAL = "MIT License\n\nCopyright (c) 2026 Local Crate Authors\n"
APACHE_CRATE = "Apache License\nVersion 2.0, January 2004\n\nCopyright 2026 Tarball Crate Authors\n"
MIT_NPM_LOCAL = "MIT License\n\nCopyright (c) 2026 npm-local Authors\n"
MIT_NPM_TARBALL = "MIT License\n\nCopyright (c) 2026 npm-tarball Authors\n"


# ---------------------------------------------------------------------------
# 7. Committed release artifacts (real repository; offline)
# ---------------------------------------------------------------------------


class CommittedArtifactTests(unittest.TestCase):
    """Guards the committed caches, SBOM, audit and notices against drift."""

    def test_cache_matches_current_lockfiles(self) -> None:
        cache = license_common.load_cache(REPO_ROOT, REPO_ROOT / "scripts" / "data")
        # 537 -> 538: auronex-core workspace member is a local package (not external).
        self.assertEqual(cache.cargo_external_count, 536)
        self.assertEqual(cache.cargo_package_count, 538)
        self.assertEqual(cache.npm_count, 101)
        self.assertEqual(cache.locks["cargo"]["lockSha256"], license_common.sha256_file(REPO_ROOT / "src-tauri" / "Cargo.lock"))
        self.assertEqual(cache.locks["npm"]["lockSha256"], license_common.sha256_file(REPO_ROOT / "pnpm-lock.yaml"))
        self.assertEqual(sum(1 for e in cache.npm_inventory.values() if e["scope"] == "runtime"), 3)
        self.assertEqual(sum(1 for e in cache.npm_inventory.values() if e["scope"] == "build"), 98)

    def test_committed_sbom_and_audit_are_in_sync(self) -> None:
        self.assertEqual(generate_sbom.main(["--check"], repo_root=REPO_ROOT), 0)
        sbom = read_json(sbom_path(REPO_ROOT))
        audit = read_json(audit_path(REPO_ROOT))
        self.assertEqual(sbom["bomFormat"], "CycloneDX")
        self.assertEqual(sbom["specVersion"], "1.5")
        components = sbom["components"]
        self.assertEqual(len(components), 637)
        cargo = [c for c in components if any(p["name"] == "auronex:ecosystem" and p["value"] == "cargo" for p in c["properties"])]
        npm = [c for c in components if any(p["name"] == "auronex:ecosystem" and p["value"] == "npm" for p in c["properties"])]
        self.assertEqual(len(cargo), 536)
        self.assertEqual(len(npm), 101)
        self.assertEqual(len({c["bom-ref"] for c in components}), 637)
        self.assertEqual(len({c["purl"] for c in components}), 637)
        for component in components:
            self.assertEqual(component["type"], "library")
            self.assertTrue(component["hashes"])
            for hashed in component["hashes"]:
                if hashed["alg"] == "SHA-256":
                    self.assertRegex(hashed["content"], r"^[0-9a-f]{64}$")
                elif hashed["alg"] == "SHA-512":
                    self.assertRegex(hashed["content"], r"^[0-9a-f]{128}$")
                else:
                    self.fail(f"unexpected hash algorithm: {hashed['alg']}")
        self.assertEqual(
            audit["summary"],
            {"total": 637, "cargo": 536, "npm": 101, "allowed": 582, "review": 55, "blocked": 0, "unknown": 0},
        )
        self.assertEqual(audit["blocked"], [])
        self.assertEqual(len(audit["review"]), 55)
        self.assertEqual(audit["review"], sorted(audit["review"], key=lambda i: (i["ecosystem"], i["name"], i["version"])))
        # Complex SPDX expressions use `expression`; Cargo's legacy "/" forms stay raw names.
        by_name = {c["name"]: c for c in components}
        self.assertEqual(by_name["serde"]["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        self.assertEqual(by_name["anyhow"]["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        name_only = sorted(
            {
                component["licenses"][0]["license"]["name"]
                for component in components
                if "license" in component["licenses"][0]
                and "name" in component["licenses"][0]["license"]
            }
        )
        self.assertEqual(
            name_only,
            ["Apache-2.0 / MIT", "Apache-2.0/MIT", "BSD-3-Clause/MIT", "MIT/Apache-2.0", "Unlicense/MIT"],
        )
        legacy_components = [
            c
            for c in components
            if "license" in c["licenses"][0]
            and c["licenses"][0]["license"].get("name") == "MIT/Apache-2.0"
        ]
        self.assertEqual(len(legacy_components), 16)
        r_efi = [c for c in components if c["name"] == "r-efi"]
        self.assertEqual(len(r_efi), 2)
        for component in r_efi:
            self.assertEqual(component["licenses"], [{"expression": "MIT OR Apache-2.0 OR LGPL-2.1-or-later"}])
        mpl_review = [r for r in audit["review"] if r["ecosystem"] == "npm"]
        self.assertEqual(len(mpl_review), 13)
        self.assertTrue(all(r["license"] == "MPL-2.0" for r in mpl_review))

    def test_committed_notices_in_sync_and_complete(self) -> None:
        self.assertEqual(generate_notices.main(["--check"], repo_root=REPO_ROOT), 0)
        path = notices_path(REPO_ROOT)
        content = path.read_text(encoding="utf-8")
        size = path.stat().st_size
        self.assertGreater(size, 100_000)
        self.assertLessEqual(size, 2_000_000, "THIRD-PARTY-NOTICES.md 超过 2 MB 目标")
        self.assertIn("Rust 外部包（`src-tauri/Cargo.lock`）536 个", content)
        self.assertIn("npm 包（`pnpm-lock.yaml`）101 个", content)
        self.assertIn("合计 **637** 个组件", content)
        self.assertNotIn(str(REPO_ROOT), content)
        self.assertNotIn("/Users/", content)
        self.assertNotIn("/tmp/", content)

        license_texts = read_json(REPO_ROOT / "scripts" / "data" / "license-texts.json")
        texts = license_texts["texts"]
        components = license_texts["components"]
        gaps = license_texts["gaps"]
        self.assertEqual(len(components), 637)
        # Every unique text is present verbatim in the notices.
        for meta in texts.values():
            body = meta["text"].rstrip("\n")
            self.assertIn(body, content, f"text not found in notices: {meta['sourceFile']}")
        # Every component label is present in the index; gaps have no download failures left.
        cargo_inventory = read_json(REPO_ROOT / "scripts" / "data" / "cargo-inventory.json")
        npm_inventory = read_json(REPO_ROOT / "scripts" / "data" / "npm-inventory.json")
        for inventory in (cargo_inventory, npm_inventory):
            for entry in inventory.values():
                self.assertIn(f"`{entry['name']}` {entry['version']}", content)
        for key, gap in gaps.items():
            self.assertEqual(gap["reason"], "no-upstream-license-file", key)
            self.assertFalse(components[key]["texts"], key)
        # Regression anchors for tarball extraction (bug fixed after initial refresh).
        self.assertTrue(components["cargo:atk@0.19.0"]["texts"], "atk@0.19.0 license text missing")
        self.assertTrue(components["cargo:fiat-crypto@0.3.0"]["texts"], "fiat-crypto@0.3.0 license text missing")
        self.assertTrue(
            components["npm:@typescript/typescript-linux-x64@7.0.2"]["texts"],
            "typescript platform package license text missing",
        )
        self.assertTrue(
            components["npm:lightningcss-linux-x64-gnu@1.33.0"]["texts"],
            "lightningcss platform package license text missing",
        )
        self.assertEqual(components["npm:@rolldown/binding-darwin-arm64@1.5.0"]["texts"], [])
        self.assertIn("npm:@rolldown/binding-darwin-arm64@1.5.0", gaps)
        self.assertIn("cargo:russh@0.66.2", gaps)
        self.assertGreater(len(texts), 250)
        self.assertGreater(sum(1 for c in components.values() if c["texts"]), 400)

    def test_no_absolute_paths_in_committed_artifacts_and_caches(self) -> None:
        files = [
            REPO_ROOT / "release" / "0.1.0" / "sbom.cdx.json",
            REPO_ROOT / "release" / "0.1.0" / "license-audit.json",
            REPO_ROOT / "THIRD-PARTY-NOTICES.md",
            REPO_ROOT / "scripts" / "data" / "cargo-inventory.json",
            REPO_ROOT / "scripts" / "data" / "npm-inventory.json",
            REPO_ROOT / "scripts" / "data" / "license-texts.json",
            REPO_ROOT / "scripts" / "data" / "locks.json",
        ]
        forbidden = [str(REPO_ROOT), "/Users/", "/home/", "C:\\\\Users"]
        for path in files:
            self.assertTrue(path.is_file(), str(path))
            text = path.read_text(encoding="utf-8")
            for marker in forbidden:
                self.assertNotIn(marker, text, f"{marker} leaked into {path.name}")

    def test_cache_size_reasonable(self) -> None:
        data_dir = REPO_ROOT / "scripts" / "data"
        total = sum(path.stat().st_size for path in data_dir.iterdir() if path.is_file())
        self.assertLess(total, 5_000_000, f"scripts/data cache too large: {total} bytes")


if __name__ == "__main__":
    unittest.main()
