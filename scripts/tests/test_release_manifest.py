"""Tests for scripts/generate_release_metadata.py and scripts/verify_release.py.

All fixtures are temporary directories with small fake artifacts and fake
supporting files. Nothing here touches the network, the real repository
version files (a fixture repo root is passed via --repo-root), or the real
test suites.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
REPO_ROOT = SCRIPTS_DIR.parent
GENERATE = SCRIPTS_DIR / "generate_release_metadata.py"
VERIFY = SCRIPTS_DIR / "verify_release.py"
sys.path.insert(0, str(SCRIPTS_DIR))

import release_common as rc  # noqa: E402

VERSION = "0.1.0"
COMMIT = "0123456789abcdef0123456789abcdef01234567"

DEFAULT_ARTIFACT_NAMES = [
    "Auronex Remote Access Studio_0.1.0_aarch64.dmg",
    "Auronex Remote Access Studio_0.1.0_x64.dmg",
    "Auronex Remote Access Studio_0.1.0_x64_en-US.msi",
    "Auronex Remote Access Studio_0.1.0_amd64.deb",
    "Auronex Remote Access Studio-0.1.0-1.x86_64.rpm",
]

EXPECTED_SORTED_KEYS = [
    ("deb", "linux", "x86_64"),
    ("rpm", "linux", "x86_64"),
    ("dmg", "macos", "aarch64"),
    ("dmg", "macos", "x86_64"),
    ("msi", "windows", "x86_64"),
]

SUPPORTING_NAMES = {
    "sbom": "sbom.cdx.json",
    "license-audit": "license-audit.json",
    "third-party-notices": "THIRD-PARTY-NOTICES.md",
    "release-notes": "release-notes.md",
    "test-report": "test-report.json",
}

SUPPORTING_FLAGS = {
    "sbom": "--sbom",
    "license-audit": "--license-audit",
    "third-party-notices": "--notices",
    "release-notes": "--release-notes",
    "test-report": "--test-report",
}

SUPPORTING_FILE_BY_FLAG = {flag: SUPPORTING_NAMES[role] for role, flag in SUPPORTING_FLAGS.items()}


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_repo_root(root: Path, package: str = VERSION, cargo: str = VERSION, tauri: str = VERSION) -> Path:
    root = Path(root)
    (root / "src-tauri").mkdir(parents=True, exist_ok=True)
    (root / "package.json").write_text(
        json.dumps({"name": "auronex-remote-access-studio", "version": package}, indent=2) + "\n",
        encoding="utf-8",
    )
    (root / "src-tauri" / "Cargo.toml").write_text(
        "[package]\n"
        'name = "auronex-remote-access-studio"\n'
        f'version = "{cargo}"\n'
        'edition = "2021"\n'
        "\n"
        "[dependencies]\n"
        'serde = { version = "1.0.0" }\n',
        encoding="utf-8",
    )
    (root / "src-tauri" / "tauri.conf.json").write_text(
        json.dumps({"productName": rc.PRODUCT, "version": tauri}, indent=2) + "\n",
        encoding="utf-8",
    )
    return root


def make_sbom_bytes(components=None, component_version=VERSION, **overrides) -> bytes:
    sbom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "timestamp": "2026-12-24T00:00:00Z",
            "component": {
                "type": "application",
                "name": rc.PRODUCT,
                "version": component_version,
            },
        },
        "components": components
        if components is not None
        else [
            {
                "type": "library",
                "name": "serde",
                "version": "1.0.0",
                "purl": "pkg:cargo/serde@1.0.0",
            }
        ],
    }
    sbom.update(overrides)
    return (json.dumps(sbom, indent=2) + "\n").encode("utf-8")


def make_audit_bytes(
    blocked: int = 0, blocked_list=None, omit_version: bool = False, **overrides
) -> bytes:
    if blocked_list is None:
        blocked_list = [
            {"name": f"bad-pkg-{i}", "version": "1.0.0", "ecosystem": "cargo", "license": "GPL-3.0-only", "reason": "strong copyleft"}
            for i in range(blocked)
        ]
    audit = {
        "schemaVersion": 1,
        "generatedAt": "2026-12-24T00:00:00Z",
        "version": VERSION,
        "policy": {"allowed": ["MIT", "Apache-2.0"]},
        "summary": {"total": 637, "cargo": 536, "npm": 101, "allowed": 637 - blocked, "review": 0, "blocked": blocked, "unknown": 0},
        "blocked": blocked_list,
        "review": [],
        "licenseCounts": {"MIT": 100},
    }
    if omit_version:
        audit.pop("version", None)
    audit.update(overrides)
    return (json.dumps(audit, indent=2) + "\n").encode("utf-8")


def make_report_bytes(all_passed: bool = True, failed: int = 0, suites=None, **overrides) -> bytes:
    if suites is None:
        suites = [
            {
                "id": "rust-unit",
                "status": "passed",
                "passed": 419,
                "failed": 0,
                "ignored": 1,
                "exitCode": 0,
                "failedCases": [],
                "failedCasesTruncated": False,
            },
            {
                "id": "frontend-unit",
                "status": "passed",
                "passed": 340,
                "failed": 0,
                "ignored": 0,
                "exitCode": 0,
                "failedCases": [],
                "failedCasesTruncated": False,
            },
            {
                "id": "scripts-unit",
                "status": "passed",
                "passed": 10,
                "failed": 0,
                "ignored": 0,
                "exitCode": 0,
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        ]
    passed_total = sum(int(s.get("passed", 0)) for s in suites)
    ignored_total = sum(int(s.get("ignored", 0)) for s in suites)
    failed_cases_total = sum(len(s.get("failedCases", [])) for s in suites)
    failed_cases_truncated = any(bool(s.get("failedCasesTruncated", False)) for s in suites)
    report = {
        "schemaVersion": 1,
        "version": VERSION,
        "commit": COMMIT,
        "generatedAt": "2026-12-24T00:00:00Z",
        "platform": {"system": "Linux", "release": "6.8.0", "machine": "x86_64"},
        "ci": {"runId": 12345, "runAttempt": 1, "workflow": "CI"},
        "suites": suites,
        "summary": {
            "passed": passed_total,
            "failed": failed,
            "ignored": ignored_total,
            "total": passed_total + failed + ignored_total,
            "failedCases": failed_cases_total,
            "failedCasesTruncated": failed_cases_truncated,
        },
        "allPassed": all_passed,
    }
    report.update(overrides)
    return (json.dumps(report, indent=2) + "\n").encode("utf-8")


def make_notices_bytes(text=None) -> bytes:
    if text is None:
        text = "# Third-Party Notices\n\n" + ("Auronex third-party license notice fixture line.\n" * 40)
    return text.encode("utf-8")


def make_notes_bytes(text=None) -> bytes:
    if text is None:
        text = "# Auronex Remote Access Studio 0.1.0\n\n- Candidate release notes.\n"
    return text.encode("utf-8")


def build_supporting(inputs_dir: Path) -> dict:
    inputs_dir = Path(inputs_dir)
    inputs_dir.mkdir(parents=True, exist_ok=True)
    files = {
        "sbom": ("sbom.cdx.json", make_sbom_bytes()),
        "license-audit": ("license-audit.json", make_audit_bytes()),
        "third-party-notices": ("THIRD-PARTY-NOTICES.md", make_notices_bytes()),
        "release-notes": ("release-notes.md", make_notes_bytes()),
        "test-report": ("test-report.json", make_report_bytes()),
    }
    paths = {}
    for role, (name, data) in files.items():
        path = inputs_dir / name
        path.write_bytes(data)
        paths[role] = path
    return paths


def build_artifacts(artifacts_dir: Path, names=None, contents=None) -> Path:
    artifacts_dir = Path(artifacts_dir)
    if artifacts_dir.exists():
        shutil.rmtree(artifacts_dir)
    artifacts_dir.mkdir(parents=True)
    names = list(DEFAULT_ARTIFACT_NAMES if names is None else names)
    if contents is None:
        contents = [
            f"fake-artifact-{index}-{name}\n".encode("utf-8") for index, name in enumerate(names)
        ]
    for index, name in enumerate(names):
        subdir = artifacts_dir / f"artifact-{index:02d}"
        subdir.mkdir()
        (subdir / name).write_bytes(contents[index])
    return artifacts_dir


def run_script(script: Path, args, env=None) -> subprocess.CompletedProcess:
    full_env = dict(os.environ)
    full_env["PYTHONDONTWRITEBYTECODE"] = "1"
    if env:
        full_env.update(env)
    return subprocess.run(
        [sys.executable, str(script), *[str(arg) for arg in args]],
        cwd=str(REPO_ROOT),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=full_env,
        timeout=180,
    )


class ReleaseFixture(unittest.TestCase):
    """Common fixture: temp repo root, 5 fake artifacts, 5 fake supporting files."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory(prefix="auronex-release-test-")
        self.tmp = Path(self._tmp.name)
        self.repo_root = write_repo_root(self.tmp / "repo")
        self.artifacts_dir = build_artifacts(self.tmp / "artifacts")
        self.inputs_dir = self.tmp / "inputs"
        self.supporting_paths = build_supporting(self.inputs_dir)
        self.output_dir = self.tmp / "candidate"

    def tearDown(self) -> None:
        self._tmp.cleanup()

    # ---- generator helpers ----------------------------------------------
    def make_generate_args(
        self,
        *,
        output_dir=None,
        artifacts_dir=None,
        version=VERSION,
        commit=COMMIT,
        run_id="12345",
        run_attempt="1",
        ref="refs/heads/main",
        event="push",
        signature_status="unsigned-candidate",
        approval_status=None,
        approver=None,
        approved_at=None,
        supporting=None,
        unit=None,
        limit=None,
        built_at=None,
        repo_root=None,
        extra=None,
    ):
        args = [
            "--artifacts-dir", str(artifacts_dir or self.artifacts_dir),
            "--output-dir", str(output_dir or self.output_dir),
            "--version", version,
            "--commit", commit,
            "--run-id", run_id,
            "--run-attempt", run_attempt,
            "--ref", ref,
            "--event", event,
            "--signature-status", signature_status,
            "--repo-root", str(repo_root or self.repo_root),
        ]
        if approval_status is not None:
            args += ["--approval-status", approval_status]
        if approver is not None:
            args += ["--approver", approver]
        if approved_at is not None:
            args += ["--approved-at", approved_at]
        if built_at is not None:
            args += ["--built-at", built_at]
        if unit is not None:
            args += ["--unit", unit]
        if limit is not None:
            args += ["--limit", str(limit)]
        supporting_map = dict(self.supporting_paths if supporting is None else supporting)
        for role, flag in SUPPORTING_FLAGS.items():
            if supporting_map.get(role) is not None:
                args += [flag, str(supporting_map[role])]
        if extra:
            args += [str(item) for item in extra]
        return args

    def generate(self, env=None, **kwargs):
        return run_script(GENERATE, self.make_generate_args(**kwargs), env=env)

    def generate_ok(self, env=None, **kwargs):
        proc = self.generate(env=env, **kwargs)
        self.assertEqual(
            proc.returncode,
            0,
            msg=f"generate failed\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}",
        )
        self.assertIn("RESULT: PASS", proc.stdout)
        return proc

    def assert_generate_fails(self, expect=None, env=None, **kwargs):
        proc = self.generate(env=env, **kwargs)
        self.assertEqual(
            proc.returncode,
            1,
            msg=f"expected exit 1\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}",
        )
        self.assertTrue(
            "ERROR" in proc.stderr or "[FAIL]" in proc.stderr,
            msg=f"expected an error/failure line in stderr:\n{proc.stderr}",
        )
        if expect is not None:
            for text in ([expect] if isinstance(expect, str) else list(expect)):
                self.assertIn(text, proc.stderr, msg=f"missing {text!r} in stderr:\n{proc.stderr}")
        return proc

    # ---- verifier helpers ------------------------------------------------
    def verify(
        self,
        release_dir=None,
        allow_unsigned=True,
        repo_root=None,
        extra=None,
        expected_commit=None,
        expected_run_id=None,
        expected_run_attempt=None,
    ):
        args = ["--release-dir", str(release_dir or self.output_dir)]
        if allow_unsigned:
            args.append("--allow-unsigned")
        args += ["--repo-root", str(repo_root or self.repo_root)]
        if expected_commit is not None:
            args += ["--expected-commit", str(expected_commit)]
        if expected_run_id is not None:
            args += ["--expected-run-id", str(expected_run_id)]
        if expected_run_attempt is not None:
            args += ["--expected-run-attempt", str(expected_run_attempt)]
        if extra:
            args += [str(item) for item in extra]
        return run_script(VERIFY, args)

    def verify_ok(self, **kwargs):
        proc = self.verify(**kwargs)
        self.assertEqual(
            proc.returncode,
            0,
            msg=f"verify failed\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}",
        )
        self.assertIn("[PASS]", proc.stdout)
        self.assertNotIn("[FAIL]", proc.stdout)
        self.assertIn("RESULT: PASS", proc.stdout)
        return proc

    def assert_verify_fails(self, expect=None, **kwargs):
        proc = self.verify(**kwargs)
        self.assertEqual(
            proc.returncode,
            1,
            msg=f"expected verify exit 1\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}",
        )
        self.assertIn("[FAIL]", proc.stdout)
        self.assertIn("RESULT: FAIL", proc.stdout)
        if expect is not None:
            for text in ([expect] if isinstance(expect, str) else list(expect)):
                self.assertIn(text, proc.stdout, msg=f"missing {text!r} in stdout:\n{proc.stdout}")
        return proc

    # ---- metadata / file mutation helpers --------------------------------
    def metadata_dir(self, release_dir=None) -> Path:
        return Path(release_dir or self.output_dir)

    def load_metadata(self, release_dir=None) -> dict:
        path = self.metadata_dir(release_dir) / "release-metadata.json"
        return json.loads(path.read_text(encoding="utf-8"))

    def save_metadata(self, metadata: dict, release_dir=None) -> None:
        path = self.metadata_dir(release_dir) / "release-metadata.json"
        path.write_text(rc.dump_json(metadata), encoding="utf-8")

    def mutate_metadata(self, mutator, release_dir=None) -> None:
        metadata = self.load_metadata(release_dir)
        mutator(metadata)
        self.save_metadata(metadata, release_dir)

    def recompute_sums(self, release_dir=None) -> None:
        directory = self.metadata_dir(release_dir)
        entries = []
        for item in sorted(directory.iterdir(), key=lambda p: p.name):
            if item.name in (rc.METADATA_FILE_NAME, rc.CHECKSUMS_FILE_NAME):
                continue
            entries.append((item.name, sha256_file(item)))
        (directory / rc.CHECKSUMS_FILE_NAME).write_text(rc.build_sha256sums(entries), encoding="utf-8")

    def rewrite_supporting(self, role: str, data: bytes, release_dir=None) -> None:
        directory = self.metadata_dir(release_dir)
        metadata = self.load_metadata(release_dir)
        entry = next(item for item in metadata["supportingFiles"] if item["role"] == role)
        (directory / entry["fileName"]).write_bytes(data)
        entry["sizeBytes"] = len(data)
        entry["sha256"] = sha256_bytes(data)
        self.save_metadata(metadata, release_dir)
        self.recompute_sums(release_dir)

    def artifact_entry(self, kind: str, arch=None, release_dir=None) -> dict:
        metadata = self.load_metadata(release_dir)
        for entry in metadata["artifacts"]:
            if entry["kind"] == kind and (arch is None or entry["arch"] == arch):
                return entry
        raise AssertionError(f"no artifact {kind}/{arch}")

    def artifact_path(self, kind: str, arch=None, release_dir=None) -> Path:
        entry = self.artifact_entry(kind, arch, release_dir)
        return self.metadata_dir(release_dir) / entry["fileName"]


class HelperFunctionTests(unittest.TestCase):
    def test_artifact_classification(self) -> None:
        mapping = {
            "Auronex Remote Access Studio_0.1.0_aarch64.dmg": ("dmg", "macos", "aarch64"),
            "Auronex Remote Access Studio_0.1.0_arm64.dmg": ("dmg", "macos", "aarch64"),
            "Auronex Remote Access Studio_0.1.0_x64.dmg": ("dmg", "macos", "x86_64"),
            "Auronex Remote Access Studio_0.1.0_x86_64.dmg": ("dmg", "macos", "x86_64"),
            "Auronex Remote Access Studio_0.1.0_amd64.dmg": ("dmg", "macos", "x86_64"),
            "Auronex Remote Access Studio_0.1.0_x64_en-US.msi": ("msi", "windows", "x86_64"),
            "Auronex Remote Access Studio_0.1.0_amd64.deb": ("deb", "linux", "x86_64"),
            "Auronex Remote Access Studio-0.1.0-1.x86_64.rpm": ("rpm", "linux", "x86_64"),
        }
        for name, expected in mapping.items():
            with self.subTest(name=name):
                key, error = rc.classify_artifact_name(name)
                self.assertIsNone(error)
                self.assertEqual(key, expected)

    def test_artifact_classification_rejects_bad_names(self) -> None:
        bad = [
            "app.dmg",  # no architecture token
            "app_aarch64_x64.dmg",  # ambiguous
            "app_arm64.msi",  # arm token on MSI
            "app_aarch64.deb",  # arm token on DEB
            "app.zip",  # unsupported type
            "../app_aarch64.dmg",  # path traversal
            "sub/app_aarch64.dmg",  # separator
            "app_aarch64.dmg\n",  # control char
        ]
        for name in bad:
            with self.subTest(name=name):
                key, error = rc.classify_artifact_name(name)
                self.assertIsNone(key)
                self.assertIsNotNone(error)

    def test_basename_validation(self) -> None:
        for good in ("app_aarch64.dmg", "Auronex Remote Access Studio 0.1.0 x64.dmg", "a.b"):
            self.assertIsNone(rc.validate_basename(good), msg=good)
        for bad in ("", ".", "..", "a/b", "a\\b", " lead.dmg", "trail.dmg ", "bad\x00name", "bad\nname", "SHA256SUMS", "release-metadata.json"):
            self.assertIsNotNone(rc.validate_basename(bad), msg=repr(bad))
        self.assertIsNone(rc.validate_basename("release-metadata.json", allow_reserved=True))

    def test_limit_bytes(self) -> None:
        self.assertEqual(rc.limit_bytes(50, "MB"), 50_000_000)
        self.assertEqual(rc.limit_bytes(50, "MiB"), 52_428_800)
        self.assertEqual(rc.limit_bytes(0.00002, "MB"), 20)
        for bad_limit, bad_unit in ((0, "MB"), (-1, "MB"), (50, "GB"), (float("nan"), "MB")):
            with self.subTest(limit=bad_limit, unit=bad_unit):
                with self.assertRaises(ValueError):
                    rc.limit_bytes(bad_limit, bad_unit)

    def test_sha256sums_roundtrip_with_spaces(self) -> None:
        entries = [
            ("Auronex Remote Access Studio_0.1.0_x64.dmg", "a" * 64),
            ("sbom.cdx.json", "b" * 64),
        ]
        text = rc.build_sha256sums(entries)
        self.assertEqual(
            text,
            f"{'a' * 64}  Auronex Remote Access Studio_0.1.0_x64.dmg\n{'b' * 64}  sbom.cdx.json\n",
        )
        parsed, errors = rc.parse_sha256sums(text)
        self.assertEqual(errors, [])
        self.assertEqual(
            parsed,
            [
                ("Auronex Remote Access Studio_0.1.0_x64.dmg", "a" * 64),
                ("sbom.cdx.json", "b" * 64),
            ],
        )

    def test_sha256sums_parser_errors(self) -> None:
        valid = "a" * 64
        cases = [
            ("", "missing entry"),  # no parse errors, coverage handled by verifier
            (f"{valid}  ok.txt\n\n", "blank line"),
            ("deadbeef  short.txt\n", "malformed entry"),
            (f"{valid} ok.txt\n", "malformed entry"),  # single space
            (f"{valid}  ../evil.txt\n", "path separators"),
            (f"{valid}  release-metadata.json\n", "must not be listed"),
            (f"{valid}  a.txt\n{valid}  a.txt\n", "duplicate entry"),
            (f"{valid}  a.txt\r\n", "LF line endings"),
        ]
        for text, expected in cases:
            with self.subTest(expected=expected, text=text[:30]):
                _entries, errors = rc.parse_sha256sums(text)
                if expected == "missing entry":
                    self.assertEqual(errors, [])
                else:
                    self.assertTrue(any(expected in error for error in errors), msg=errors)

    def test_version_file_consistency(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = write_repo_root(Path(tmp) / "repo")
            consistent, versions, errors = rc.check_version_consistency(str(root), VERSION)
            self.assertTrue(consistent)
            self.assertEqual(errors, [])
            self.assertEqual(set(versions.values()), {VERSION})
            # Cargo parser must pick [package] version, not a dependency version.
            self.assertEqual(versions["src-tauri/Cargo.toml"], VERSION)

            write_repo_root(root, cargo="0.2.0")
            consistent, versions, errors = rc.check_version_consistency(str(root), VERSION)
            self.assertFalse(consistent)
            self.assertTrue(any("Cargo.toml" in error for error in errors))
            self.assertEqual(versions["package.json"], VERSION)
            self.assertEqual(versions["src-tauri/Cargo.toml"], "0.2.0")

            write_repo_root(root, package="0.2.0", cargo="0.2.0", tauri="0.2.0")
            consistent, _versions, errors = rc.check_version_consistency(str(root), VERSION)
            self.assertFalse(consistent)
            self.assertEqual(len(errors), 3)

            (root / "src-tauri" / "tauri.conf.json").unlink()
            consistent, versions, errors = rc.check_version_consistency(str(root), VERSION)
            self.assertFalse(consistent)
            self.assertIsNone(versions["src-tauri/tauri.conf.json"])
            self.assertTrue(any("cannot read" in error for error in errors))

    def test_iso8601_helpers(self) -> None:
        self.assertEqual(rc.normalize_iso8601("2026-01-02T03:04:05Z"), "2026-01-02T03:04:05Z")
        self.assertEqual(rc.normalize_iso8601("2026-01-02T05:04:05+02:00"), "2026-01-02T03:04:05Z")
        self.assertEqual(rc.normalize_iso8601("2026-01-02T03:04:05.987Z"), "2026-01-02T03:04:05Z")
        for bad in ("", "not-a-date", None, "2026-13-40T99:99:99Z"):
            self.assertIsNone(rc.normalize_iso8601(bad), msg=repr(bad))

    def test_signature_builders(self) -> None:
        unsigned = rc.build_signature(rc.SIGNATURE_UNSIGNED)
        self.assertEqual(
            (unsigned["status"], unsigned["signed"], unsigned["notarized"], unsigned["publishReady"]),
            ("unsigned-candidate", False, False, False),
        )
        signed = rc.build_signature(rc.SIGNATURE_SIGNED)
        self.assertEqual(
            (signed["status"], signed["signed"], signed["notarized"], signed["publishReady"]),
            ("signed-notarized", True, True, True),
        )
        self.assertEqual(
            rc.build_release_blockers(rc.SIGNATURE_UNSIGNED, "pending"),
            ["signing-notarization-pending", "human-approval-pending"],
        )
        self.assertEqual(rc.build_release_blockers(rc.SIGNATURE_SIGNED, "pending"), ["human-approval-pending"])
        self.assertEqual(rc.build_release_blockers(rc.SIGNATURE_SIGNED, "approved"), [])


class GenerateAndVerifyHappyPathTests(ReleaseFixture):
    def test_generate_then_verify_allow_unsigned_passes(self) -> None:
        self.generate_ok()
        self.verify_ok()
        metadata = self.load_metadata()

        self.assertEqual(metadata["schemaVersion"], 1)
        self.assertIs(metadata["candidate"], True)
        self.assertEqual(metadata["product"], rc.PRODUCT)
        self.assertEqual(metadata["version"], VERSION)
        self.assertEqual(
            metadata["source"],
            {
                "commit": COMMIT,
                "ref": "refs/heads/main",
                "runId": 12345,
                "runAttempt": 1,
                "event": "push",
                "workflow": "CI",
            },
        )
        self.assertIsNotNone(rc.parse_iso8601(metadata["builtAt"]))
        self.assertIsNotNone(rc.parse_iso8601(metadata["generatedAt"]))
        self.assertEqual(metadata["sizeLimit"], {"unit": "MB", "limit": 50, "limitBytes": 50_000_000})
        self.assertEqual(metadata["buildEnvironment"]["unit"], "MB")
        self.assertIn(metadata["buildEnvironment"]["runner"], ("local", "github-actions"))
        self.assertIn(metadata["buildEnvironment"]["os"], ("darwin", "linux", "windows"))
        self.assertEqual(
            metadata["signature"],
            {
                "status": "unsigned-candidate",
                "signed": False,
                "notarized": False,
                "publishReady": False,
                "note": rc.SIGNATURE_NOTE_UNSIGNED,
            },
        )
        self.assertEqual(metadata["approval"], {"status": "pending", "approver": None, "approvedAt": None})
        self.assertIs(metadata["publishReady"], False)
        self.assertEqual(
            metadata["releaseBlockers"],
            ["signing-notarization-pending", "human-approval-pending"],
        )
        self.assertEqual(
            metadata["checks"],
            {
                "artifactCount": 5,
                "expectedArtifactCount": 5,
                "sizeGate": "pass",
                "allArtifactsPresent": True,
                "allSupportingFilesPresent": True,
                "versionConsistent": True,
                "testReportAllPassed": True,
                "licenseAuditBlocked": 0,
            },
        )

        # Artifact mapping and fixed ordering (platform, arch, kind).
        self.assertEqual(
            [(a["kind"], a["platform"], a["arch"]) for a in metadata["artifacts"]],
            EXPECTED_SORTED_KEYS,
        )
        for entry in metadata["artifacts"]:
            path = self.output_dir / entry["fileName"]
            self.assertTrue(path.is_file(), msg=entry["fileName"])
            self.assertEqual(entry["sizeBytes"], path.stat().st_size)
            self.assertEqual(entry["sha256"], sha256_file(path))
            self.assertEqual(entry["sizeGate"], "pass")
            self.assertEqual(entry["signatureStatus"], "unsigned-candidate")
            resolved, error = rc.classify_artifact_name(entry["fileName"])
            self.assertIsNone(error)
            self.assertEqual(resolved, (entry["kind"], entry["platform"], entry["arch"]))

        # Supporting files sorted by role with canonical output names.
        self.assertEqual(
            [entry["role"] for entry in metadata["supportingFiles"]],
            sorted(SUPPORTING_NAMES),
        )
        for entry in metadata["supportingFiles"]:
            self.assertEqual(entry["fileName"], SUPPORTING_NAMES[entry["role"]])
            path = self.output_dir / entry["fileName"]
            self.assertTrue(path.is_file(), msg=entry["fileName"])
            self.assertEqual(entry["sizeBytes"], path.stat().st_size)
            self.assertEqual(entry["sha256"], sha256_file(path))

        expected_files = set(DEFAULT_ARTIFACT_NAMES) | set(SUPPORTING_NAMES.values()) | {
            "release-metadata.json",
            "SHA256SUMS",
        }
        self.assertEqual({p.name for p in self.output_dir.iterdir()}, expected_files)
        self.assertEqual(len(expected_files), 12)
        # test-report.json (run_test_report.py format with failedCases fields)
        # is copied verbatim and its additive fields do not disturb the gates.
        copied_report = json.loads((self.output_dir / "test-report.json").read_text(encoding="utf-8"))
        self.assertEqual(copied_report["suites"][0]["failedCases"], [])
        self.assertFalse(copied_report["suites"][0]["failedCasesTruncated"])
        self.assertEqual(copied_report["summary"]["failedCases"], 0)
        self.assertFalse(copied_report["summary"]["failedCasesTruncated"])
        self.assertEqual(copied_report["ci"], {"runId": 12345, "runAttempt": 1, "workflow": "CI"})
        # Cross-file bindings: test report, SBOM and audit agree with metadata.
        self.assertEqual(copied_report["version"], metadata["version"])
        self.assertEqual(copied_report["commit"], metadata["source"]["commit"])
        copied_sbom = json.loads((self.output_dir / "sbom.cdx.json").read_text(encoding="utf-8"))
        self.assertEqual(copied_sbom["metadata"]["component"]["version"], metadata["version"])
        copied_audit = json.loads((self.output_dir / "license-audit.json").read_text(encoding="utf-8"))
        self.assertEqual(copied_audit["version"], metadata["version"])

    def test_sha256sums_format_and_coverage(self) -> None:
        self.generate_ok()
        text = (self.output_dir / "SHA256SUMS").read_text(encoding="utf-8")
        self.assertTrue(text.endswith("\n"))
        lines = text.splitlines()
        entries, errors = rc.parse_sha256sums(text)
        self.assertEqual(errors, [])
        self.assertEqual(len(entries), 10)
        self.assertEqual(len(lines), 10)
        self.assertEqual([name for name, _ in entries], sorted(name for name, _ in entries))
        names = {name for name, _ in entries}
        self.assertNotIn("release-metadata.json", names)
        self.assertNotIn("SHA256SUMS", names)
        self.assertEqual(names, set(DEFAULT_ARTIFACT_NAMES) | set(SUPPORTING_NAMES.values()))
        for line in lines:
            self.assertRegex(line, r"^[0-9a-f]{64}  .+$")
        for name, digest in entries:
            self.assertEqual(digest, sha256_file(self.output_dir / name), msg=name)
        # Verify's view of SHA256SUMS agrees.
        proc = self.verify_ok()
        self.assertIn("SHA256SUMS: 10 entries", proc.stdout)

    def test_deterministic_output_except_timestamps(self) -> None:
        out_a = self.tmp / "det-a"
        out_b = self.tmp / "det-b"
        env = {"SOURCE_DATE_EPOCH": "1767225600"}  # 2026-01-01T00:00:00Z
        self.generate_ok(output_dir=out_a, built_at="2026-01-02T03:04:05Z", env=env)
        self.generate_ok(output_dir=out_b, built_at="2026-01-02T03:04:05Z", env=env)
        meta_a = (out_a / "release-metadata.json").read_bytes()
        meta_b = (out_b / "release-metadata.json").read_bytes()
        self.assertEqual(meta_a, meta_b)
        self.assertEqual(
            (out_a / "SHA256SUMS").read_text(encoding="utf-8"),
            (out_b / "SHA256SUMS").read_text(encoding="utf-8"),
        )
        metadata = json.loads(meta_a.decode("utf-8"))
        self.assertEqual(metadata["builtAt"], "2026-01-02T03:04:05Z")
        self.assertEqual(metadata["generatedAt"], "2026-01-01T00:00:00Z")
        self.assertEqual(
            sorted(p.name for p in out_a.iterdir()),
            sorted(p.name for p in out_b.iterdir()),
        )

    def test_generated_at_differs_but_non_timestamp_fields_are_stable(self) -> None:
        out_a = self.tmp / "det2-a"
        out_b = self.tmp / "det2-b"
        self.generate_ok(output_dir=out_a, built_at="2026-01-02T03:04:05Z")
        self.generate_ok(output_dir=out_b, built_at="2026-01-02T03:04:05Z")
        meta_a = self.load_metadata(out_a)
        meta_b = self.load_metadata(out_b)
        meta_a.pop("generatedAt")
        meta_b.pop("generatedAt")
        self.assertEqual(meta_a, meta_b)
        self.assertEqual(
            (out_a / "SHA256SUMS").read_text(encoding="utf-8"),
            (out_b / "SHA256SUMS").read_text(encoding="utf-8"),
        )

    def test_alternative_dmg_names_arm64_and_x86_64(self) -> None:
        build_artifacts(
            self.artifacts_dir,
            names=[
                "Auronex Remote Access Studio_0.1.0_arm64.dmg",
                "Auronex Remote Access Studio_0.1.0_x86_64.dmg",
                "Auronex Remote Access Studio_0.1.0_x64_en-US.msi",
                "Auronex Remote Access Studio_0.1.0_amd64.deb",
                "Auronex Remote Access Studio-0.1.0-1.x86_64.rpm",
            ],
        )
        self.generate_ok()
        self.verify_ok()
        metadata = self.load_metadata()
        dmg_entries = {
            (entry["arch"], entry["fileName"]) for entry in metadata["artifacts"] if entry["kind"] == "dmg"
        }
        self.assertEqual(
            dmg_entries,
            {
                ("aarch64", "Auronex Remote Access Studio_0.1.0_arm64.dmg"),
                ("x86_64", "Auronex Remote Access Studio_0.1.0_x86_64.dmg"),
            },
        )

    def test_github_actions_runner_detected(self) -> None:
        self.generate_ok(env={"GITHUB_ACTIONS": "true"})
        metadata = self.load_metadata()
        self.assertEqual(metadata["buildEnvironment"]["runner"], "github-actions")
        self.verify_ok()

    def test_custom_built_at_is_preserved(self) -> None:
        self.generate_ok(built_at="2026-02-03T04:05:06Z")
        self.assertEqual(self.load_metadata()["builtAt"], "2026-02-03T04:05:06Z")
        self.verify_ok()

    def test_signed_notarized_approved_passes_strict_mode(self) -> None:
        out = self.tmp / "signed-approved"
        self.generate_ok(
            output_dir=out,
            signature_status="signed-notarized",
            approval_status="approved",
            approver="Release Manager",
            approved_at="2026-12-24T00:00:00Z",
        )
        metadata = self.load_metadata(out)
        self.assertEqual(
            metadata["signature"],
            {
                "status": "signed-notarized",
                "signed": True,
                "notarized": True,
                "publishReady": True,
                "note": rc.SIGNATURE_NOTE_SIGNED,
            },
        )
        self.assertEqual(
            metadata["approval"],
            {"status": "approved", "approver": "Release Manager", "approvedAt": "2026-12-24T00:00:00Z"},
        )
        self.assertIs(metadata["candidate"], False)
        self.assertIs(metadata["publishReady"], True)
        self.assertEqual(metadata["releaseBlockers"], [])
        self.assertTrue(all(entry["signatureStatus"] == "signed-notarized" for entry in metadata["artifacts"]))
        self.verify_ok(
            release_dir=out,
            allow_unsigned=False,
            expected_commit=COMMIT,
            expected_run_id=12345,
            expected_run_attempt=1,
        )
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=True,
            expect="--allow-unsigned only accepts",
        )
        # Expected CI bindings that disagree with metadata must fail even in
        # an otherwise valid signed+approved bundle.
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=False,
            expected_commit="f" * 40,
            expect="expected commit mismatch",
        )
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=False,
            expected_run_id=999,
            expect="expected run-id mismatch",
        )
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=False,
            expected_run_attempt=2,
            expect="expected run-attempt mismatch",
        )

    def test_short_commit_sha_is_supported_and_bound(self) -> None:
        short_commit = "abc1234"  # lower bound of ^[0-9a-f]{7,40}$
        supporting = dict(self.supporting_paths)
        report_path = self.tmp / "short-commit-report.json"
        report_path.write_bytes(make_report_bytes(commit=short_commit))
        supporting["test-report"] = report_path
        self.generate_ok(commit=short_commit, supporting=supporting)
        metadata = self.load_metadata()
        self.assertEqual(metadata["source"]["commit"], short_commit)
        self.verify_ok(expected_commit=short_commit, expected_run_id=12345, expected_run_attempt=1)
        self.assert_verify_fails(
            expected_commit=COMMIT,  # 40-hex commit differs from the 7-hex one
            expect="expected commit mismatch",
        )

    def test_verify_does_not_modify_release_directory(self) -> None:
        self.generate_ok()

        def snapshot():
            return {
                item.name: (item.stat().st_size, sha256_file(item))
                for item in sorted(self.output_dir.iterdir())
            }

        before = snapshot()
        self.verify_ok()
        self.assert_verify_fails(allow_unsigned=False)
        self.assertEqual(before, snapshot())
        self.assertEqual({item.name for item in self.output_dir.iterdir()}, set(before))

    def test_checksum_verification_with_unicode_names(self) -> None:
        build_artifacts(
            self.artifacts_dir,
            names=[
                "Auronex Remote Access Studio_0.1.0_aarch64.dmg",
                "Auronex Remote Access Studio_0.1.0_x64.dmg",
                "Auronex Remote Access Studio_0.1.0_x64_en-US.msi",
                "Auronex Remote Access Studio_0.1.0_amd64.deb",
                "Auronex Remote Access Studio-0.1.0-1.x86_64.rpm",
            ],
        )
        self.generate_ok()
        self.verify_ok()


class GenerateFailureTests(ReleaseFixture):
    def assert_no_metadata(self, output_dir=None) -> None:
        directory = Path(output_dir or self.output_dir)
        self.assertFalse(
            (directory / "release-metadata.json").exists(),
            msg="metadata must not be written on structural failure",
        )

    # ---- artifact discovery ---------------------------------------------
    def test_missing_artifact_fails(self) -> None:
        build_artifacts(
            self.artifacts_dir,
            names=[name for name in DEFAULT_ARTIFACT_NAMES if not name.endswith(".deb")],
        )
        self.assert_generate_fails(expect=["missing expected artifact", "deb/linux/x86_64"])
        self.assert_no_metadata()

    def test_extra_duplicate_package_fails(self) -> None:
        build_artifacts(
            self.artifacts_dir,
            names=DEFAULT_ARTIFACT_NAMES
            + ["Auronex Remote Access Studio_0.1.0_x64_extra.msi"],
        )
        self.assert_generate_fails(expect=["duplicate artifact for msi/windows/x86_64"])
        self.assert_no_metadata()

    def test_unsupported_extra_file_fails(self) -> None:
        build_artifacts(self.artifacts_dir)
        (self.artifacts_dir / "artifact-00" / "notes.txt").write_text("extra", encoding="utf-8")
        self.assert_generate_fails(expect="unsupported/extra file in artifacts directory")
        self.assert_no_metadata()

    def test_duplicate_dmg_arch_fails(self) -> None:
        build_artifacts(
            self.artifacts_dir,
            names=[
                "Auronex Remote Access Studio_0.1.0_aarch64.dmg",
                "Auronex Remote Access Studio_0.1.0_arm64.dmg",
                "Auronex Remote Access Studio_0.1.0_x64_en-US.msi",
                "Auronex Remote Access Studio_0.1.0_amd64.deb",
                "Auronex Remote Access Studio-0.1.0-1.x86_64.rpm",
            ],
        )
        self.assert_generate_fails(
            expect=[
                "duplicate artifact for dmg/macos/aarch64",
                "missing expected artifact: dmg/macos/x86_64",
            ]
        )
        self.assert_no_metadata()

    def test_unknown_dmg_arch_fails(self) -> None:
        build_artifacts(
            self.artifacts_dir,
            names=[
                "Auronex Remote Access Studio_0.1.0_aarch64.dmg",
                "Auronex Remote Access Studio_0.1.0.dmg",
                "Auronex Remote Access Studio_0.1.0_x64_en-US.msi",
                "Auronex Remote Access Studio_0.1.0_amd64.deb",
                "Auronex Remote Access Studio-0.1.0-1.x86_64.rpm",
            ],
        )
        self.assert_generate_fails(expect="cannot determine macOS architecture")
        self.assert_no_metadata()

    def test_missing_artifacts_directory_fails(self) -> None:
        self.assert_generate_fails(
            expect="artifacts directory not found",
            artifacts_dir=self.tmp / "does-not-exist",
        )
        self.assert_no_metadata()

    def test_symlinked_artifact_is_rejected(self) -> None:
        build_artifacts(self.artifacts_dir)
        deb_files = list(self.artifacts_dir.rglob("*.deb"))
        self.assertEqual(len(deb_files), 1)
        real = self.tmp / "real.deb"
        shutil.move(str(deb_files[0]), str(real))
        try:
            os.symlink(str(real), str(deb_files[0]))
        except (OSError, NotImplementedError) as exc:  # pragma: no cover
            self.skipTest(f"symlinks unavailable: {exc}")
        self.assert_generate_fails(expect="symlink not allowed")
        self.assert_no_metadata()

    # ---- versions --------------------------------------------------------
    def test_version_mismatch_with_cargo_fails(self) -> None:
        root = write_repo_root(self.tmp / "repo-version", cargo="0.2.0")
        self.assert_generate_fails(
            expect=["version consistency check failed", "Cargo.toml", "0.2.0"],
            repo_root=root,
        )
        self.assert_no_metadata()

    def test_version_mismatch_with_requested_version_fails(self) -> None:
        root = write_repo_root(self.tmp / "repo-version2", package="0.2.0", cargo="0.2.0", tauri="0.2.0")
        self.assert_generate_fails(
            expect=["version mismatch", "package.json", "expected '0.1.0'"],
            version="0.1.0",
            repo_root=root,
        )
        self.assert_no_metadata()

    def test_missing_version_file_fails(self) -> None:
        root = write_repo_root(self.tmp / "repo-version3")
        (root / "src-tauri" / "tauri.conf.json").unlink()
        self.assert_generate_fails(expect="tauri.conf.json", repo_root=root)
        self.assert_no_metadata()

    # ---- supporting files: presence --------------------------------------
    def test_missing_supporting_option_fails(self) -> None:
        for role, flag in SUPPORTING_FLAGS.items():
            with self.subTest(role=role):
                supporting = dict(self.supporting_paths)
                supporting[role] = None
                self.assert_generate_fails(
                    expect=["missing required supporting file option", flag],
                    supporting=supporting,
                )
                self.assert_no_metadata()

    def test_missing_supporting_file_fails(self) -> None:
        supporting = dict(self.supporting_paths)
        supporting["sbom"] = self.tmp / "missing-sbom.cdx.json"
        self.assert_generate_fails(
            expect=["sbom", "file not found"],
            supporting=supporting,
        )
        self.assert_no_metadata()

    def test_structural_supporting_failures_write_no_metadata(self) -> None:
        sbom_missing_component = json.loads(make_sbom_bytes())
        del sbom_missing_component["metadata"]["component"]
        report_missing_commit = json.loads(make_report_bytes())
        del report_missing_commit["commit"]
        report_missing_version = json.loads(make_report_bytes())
        del report_missing_version["version"]
        # (role, bad bytes, expected stderr substring)
        cases = [
            ("sbom", b"{not json", "not valid JSON"),
            ("sbom", make_sbom_bytes(bomFormat="SPDX"), "bomFormat"),
            ("sbom", make_sbom_bytes(specVersion="1.4"), "specVersion"),
            ("sbom", make_sbom_bytes(components=[]), "components"),
            ("sbom", make_sbom_bytes(components=[{"type": "library"}]), "missing a non-empty 'name'"),
            ("sbom", make_sbom_bytes(component_version="9.9.9"), "SBOM metadata.component.version"),
            (
                "sbom",
                json.dumps(sbom_missing_component).encode("utf-8"),
                "'metadata.component' must be an object",
            ),
            ("sbom", b"[]", "root must be a JSON object"),
            ("license-audit", b"{bad", "license audit is not valid JSON"),
            ("license-audit", json.dumps({"summary": {}}).encode(), "summary.blocked"),
            ("license-audit", make_audit_bytes(version="9.9.9"), "license audit version"),
            ("test-report", b"{bad", "test report is not valid JSON"),
            ("test-report", json.dumps({"allPassed": "yes", "summary": {"failed": 0}}).encode(), "allPassed"),
            ("test-report", json.dumps({"allPassed": True, "summary": {"failed": "0"}}).encode(), "summary.failed"),
            ("test-report", make_report_bytes(version="9.9.9"), "test report version"),
            ("test-report", make_report_bytes(commit="deadbeef" * 5), "test report commit"),
            ("test-report", make_report_bytes(commit="unknown"), "does not identify the source commit"),
            (
                "test-report",
                json.dumps(report_missing_commit).encode("utf-8"),
                "test report 'commit' must be a non-empty string",
            ),
            (
                "test-report",
                json.dumps(report_missing_version).encode("utf-8"),
                "test report 'version' must be a non-empty string",
            ),
            ("third-party-notices", b"", "third-party notices"),
            ("third-party-notices", b"x" * 1000, "too small"),
            ("release-notes", b"", "release notes are empty"),
            ("release-notes", b"   \n\t\n", "release notes are empty"),
        ]
        base = dict(self.supporting_paths)
        for index, (role, data, expected) in enumerate(cases):
            with self.subTest(role=role, expected=expected):
                supporting = dict(base)
                bad_path = self.tmp / f"bad-supporting-{index}.dat"
                bad_path.write_bytes(data)
                supporting[role] = bad_path
                self.assert_generate_fails(expect=expected, supporting=supporting)
                self.assert_no_metadata()

    # ---- supporting files: semantic gates (metadata still written) -------
    def test_license_audit_blocked_fails_but_writes_metadata(self) -> None:
        blocked_path = self.tmp / "blocked-audit.json"
        blocked_path.write_bytes(make_audit_bytes(blocked=2))
        supporting = dict(self.supporting_paths)
        supporting["license-audit"] = blocked_path
        proc = self.assert_generate_fails(expect=["[FAIL] license-audit", "2 blocked"], supporting=supporting)
        self.assertIn("RESULT: FAIL", proc.stderr)
        metadata = self.load_metadata()
        self.assertEqual(metadata["checks"]["licenseAuditBlocked"], 2)
        self.assertTrue((self.output_dir / "release-metadata.json").is_file())
        self.assert_verify_fails(expect=["license audit reports 2 blocked", "checks.licenseAuditBlocked"])

    def test_test_report_failed_fails_but_writes_metadata(self) -> None:
        failed_suites = [
            {"id": "rust-unit", "status": "failed", "passed": 10, "failed": 2, "ignored": 0, "exitCode": 1},
            {"id": "frontend-unit", "status": "passed", "passed": 5, "failed": 0, "ignored": 0, "exitCode": 0},
        ]
        failed_path = self.tmp / "failed-report.json"
        failed_path.write_bytes(make_report_bytes(all_passed=False, failed=2, suites=failed_suites))
        supporting = dict(self.supporting_paths)
        supporting["test-report"] = failed_path
        proc = self.assert_generate_fails(expect=["[FAIL] test-report", "allPassed"], supporting=supporting)
        self.assertIn("RESULT: FAIL", proc.stderr)
        metadata = self.load_metadata()
        self.assertIs(metadata["checks"]["testReportAllPassed"], False)
        self.assert_verify_fails(
            expect=["test report allPassed is not true", "checks.testReportAllPassed"]
        )

    def test_test_report_inconsistent_counts_fails(self) -> None:
        inconsistent = self.tmp / "inconsistent-report.json"
        inconsistent.write_bytes(make_report_bytes(all_passed=True, failed=3))
        supporting = dict(self.supporting_paths)
        supporting["test-report"] = inconsistent
        self.assert_generate_fails(expect=["summary.failed is 3", "0 required"], supporting=supporting)
        self.assertIs(self.load_metadata()["checks"]["testReportAllPassed"], True)

    def test_failed_test_report_with_failed_cases_is_rejected(self) -> None:
        failed_suites = [
            {
                "id": "rust-unit",
                "status": "failed",
                "passed": 418,
                "failed": 1,
                "ignored": 1,
                "exitCode": 101,
                "failedCases": ["commands::app_commands::tests::third_party_notices_embed"],
                "failedCasesTruncated": False,
            },
            {
                "id": "frontend-unit",
                "status": "passed",
                "passed": 341,
                "failed": 0,
                "ignored": 0,
                "exitCode": 0,
                "failedCases": [],
                "failedCasesTruncated": False,
            },
        ]
        path = self.tmp / "failed-with-cases.json"
        data = make_report_bytes(all_passed=False, failed=1, suites=failed_suites)
        path.write_bytes(data)
        supporting = dict(self.supporting_paths)
        supporting["test-report"] = path
        proc = self.assert_generate_fails(
            expect=["[FAIL] test-report", "allPassed", "failed"],
            supporting=supporting,
        )
        self.assertIn("RESULT: FAIL", proc.stderr)
        metadata = self.load_metadata()
        self.assertIs(metadata["checks"]["testReportAllPassed"], False)
        # The failing report (including identifiers) is copied verbatim for
        # diagnosis and rejected by the verifier.
        self.assertEqual((self.output_dir / "test-report.json").read_bytes(), data)
        self.assert_verify_fails(
            expect=[
                "test report allPassed is not true",
                "checks.testReportAllPassed",
            ]
        )

    def test_failed_test_report_without_failed_cases_is_still_rejected(self) -> None:
        # failedCases is optional metadata: an absence of identifiers never
        # turns a failing report into a pass (no format assumptions).
        old_style = {
            "schemaVersion": 1,
            "version": VERSION,
            "commit": COMMIT,
            "generatedAt": "2026-12-24T00:00:00Z",
            "suites": [
                {"id": "rust-unit", "status": "failed", "passed": 2, "failed": 1, "ignored": 0, "exitCode": 101}
            ],
            "summary": {"passed": 2, "failed": 1, "ignored": 0, "total": 3},
            "allPassed": False,
        }
        path = self.tmp / "old-failed-report.json"
        path.write_bytes(json.dumps(old_style, indent=2).encode("utf-8"))
        supporting = dict(self.supporting_paths)
        supporting["test-report"] = path
        self.assert_generate_fails(expect=["[FAIL] test-report", "allPassed"], supporting=supporting)
        self.assertIs(self.load_metadata()["checks"]["testReportAllPassed"], False)

    def test_legacy_test_report_without_failed_cases_is_accepted(self) -> None:
        # Backward compatibility: an older test-report.json without the
        # additive failedCases fields still passes generate + verify.
        legacy = {
            "schemaVersion": 1,
            "version": VERSION,
            "commit": COMMIT,
            "generatedAt": "2026-12-24T00:00:00Z",
            "platform": {"system": "Linux", "release": "6.8.0", "machine": "x86_64"},
            "suites": [
                {"id": "rust-unit", "status": "passed", "passed": 419, "failed": 0, "ignored": 1, "exitCode": 0},
                {"id": "frontend-unit", "status": "passed", "passed": 340, "failed": 0, "ignored": 0, "exitCode": 0},
                {"id": "scripts-unit", "status": "passed", "passed": 10, "failed": 0, "ignored": 0, "exitCode": 0},
            ],
            "summary": {"passed": 769, "failed": 0, "ignored": 1, "total": 770},
            "allPassed": True,
        }
        path = self.tmp / "legacy-report.json"
        path.write_bytes(json.dumps(legacy, indent=2).encode("utf-8"))
        supporting = dict(self.supporting_paths)
        supporting["test-report"] = path
        self.generate_ok(supporting=supporting)
        self.verify_ok()
        metadata = self.load_metadata()
        self.assertIs(metadata["checks"]["testReportAllPassed"], True)

    # ---- size gate -------------------------------------------------------
    def test_exact_50mb_artifact_passes(self) -> None:
        deb = next(self.artifacts_dir.rglob("*.deb"))
        with open(deb, "wb") as handle:
            handle.truncate(50_000_000)
        self.generate_ok()
        metadata = self.load_metadata()
        deb_entry = self.artifact_entry("deb")
        self.assertEqual(deb_entry["sizeBytes"], 50_000_000)
        self.assertEqual(deb_entry["sizeGate"], "pass")
        self.assertEqual(metadata["checks"]["sizeGate"], "pass")
        self.verify_ok()

    def test_artifact_50mb_plus_one_fails_and_marks_size_gate(self) -> None:
        deb = next(self.artifacts_dir.rglob("*.deb"))
        with open(deb, "wb") as handle:
            handle.truncate(50_000_001)
        proc = self.assert_generate_fails(
            expect=["[FAIL] size gate", "50,000,001 bytes", "RESULT: FAIL"],
        )
        self.assertIn("sizeGate=fail", proc.stdout)
        metadata = self.load_metadata()
        self.assertEqual(metadata["sizeLimit"]["limitBytes"], 50_000_000)
        self.assertEqual(self.artifact_entry("deb")["sizeGate"], "fail")
        self.assertEqual(metadata["checks"]["sizeGate"], "fail")
        self.assert_verify_fails(
            expect=[
                "exceeds size gate",
                "checks.sizeGate must be 'pass'",
                "sizeGate: is 'fail'",
            ]
        )

    def test_lower_custom_limit_only_marks_oversized_artifacts(self) -> None:
        names = list(DEFAULT_ARTIFACT_NAMES)
        contents = [b"x" * 10, b"x" * 10, b"x" * 10, b"x" * 10, b"x" * 100]
        build_artifacts(self.artifacts_dir, names=names, contents=contents)
        proc = self.assert_generate_fails(
            expect=["[FAIL] size gate", "100 bytes"],
            limit="0.00002",  # 20 bytes
        )
        self.assertIn("RESULT: FAIL", proc.stderr)
        metadata = self.load_metadata()
        self.assertEqual(metadata["sizeLimit"], {"unit": "MB", "limit": 0.00002, "limitBytes": 20})
        by_kind = {entry["kind"]: entry for entry in metadata["artifacts"]}
        self.assertEqual(by_kind["rpm"]["sizeGate"], "fail")
        for kind in ("deb", "dmg", "msi"):
            self.assertEqual(by_kind[kind]["sizeGate"], "pass", msg=kind)
        self.assertEqual(metadata["checks"]["sizeGate"], "fail")

    # ---- output directory -------------------------------------------------
    def test_output_dir_must_be_absent_or_empty(self) -> None:
        self.output_dir.mkdir(parents=True)
        (self.output_dir / "stale.txt").write_text("stale", encoding="utf-8")
        self.assert_generate_fails(expect=["--output-dir must be absent or empty", "stale.txt"])
        self.assertEqual((self.output_dir / "stale.txt").read_text(encoding="utf-8"), "stale")
        self.assertFalse((self.output_dir / "release-metadata.json").exists())

    def test_output_dir_inside_artifacts_dir_fails(self) -> None:
        nested = self.artifacts_dir / "nested-output"
        self.assert_generate_fails(
            expect="must not be the artifacts directory or inside it",
            output_dir=nested,
        )
        self.assertFalse(nested.exists())

    def test_existing_empty_output_dir_is_accepted(self) -> None:
        self.output_dir.mkdir(parents=True)
        self.generate_ok()
        self.verify_ok()

    def test_commit_format_is_rejected(self) -> None:
        for bad_commit in (
            "abc123",  # 6 chars (too short)
            "ABCDEF0",  # uppercase hex
            "zzzzzzz",  # non-hex
            "0123456789abcdef0123456789abcdef01234567a",  # 41 chars (too long)
        ):
            with self.subTest(commit=bad_commit):
                proc = self.generate(commit=bad_commit)
                self.assertEqual(proc.returncode, 2, msg=proc.stderr)
                self.assertIn("--commit", proc.stderr)
                self.assertIn("7-40", proc.stderr)
                self.assertFalse((self.output_dir / "release-metadata.json").exists())

    def test_run_id_must_be_positive(self) -> None:
        for bad_run_id in ("0", "-1", "abc", "1.5"):
            with self.subTest(run_id=bad_run_id):
                proc = self.generate(run_id=bad_run_id)
                self.assertEqual(proc.returncode, 2, msg=proc.stderr)
                self.assertIn("--run-id", proc.stderr)
                self.assertFalse((self.output_dir / "release-metadata.json").exists())

    def test_unsigned_with_approved_is_rejected(self) -> None:
        proc = self.generate(
            approval_status="approved",
            approver="QA Lead",
            approved_at="2026-12-24T00:00:00Z",
        )
        self.assertEqual(proc.returncode, 2, msg=proc.stderr)
        self.assertIn("--approval-status approved requires --signature-status signed-notarized", proc.stderr)
        self.assertIn("unsigned-candidate must remain approval pending", proc.stderr)
        self.assertFalse((self.output_dir / "release-metadata.json").exists())

    # ---- argument errors (exit 2) ----------------------------------------
    def test_limit_above_hard_gate_rejected(self) -> None:
        for extra in (["--limit", "60"], ["--unit", "MiB", "--limit", "50"]):
            with self.subTest(extra=extra):
                proc = self.generate(extra=extra)
                self.assertEqual(proc.returncode, 2, msg=proc.stderr)
                self.assertIn("hard 50 MB gate", proc.stderr)
                self.assertFalse((self.output_dir / "release-metadata.json").exists())

    def test_invalid_arguments_exit_two(self) -> None:
        cases = [
            (["--limit", "0"], "limit"),
            (["--limit", "nan"], "limit"),
            (["--unit", "GB"], "unit"),
            (["--run-id", "-1"], "run-id"),
            (["--run-id", "0"], "run-id"),
            (["--run-id", "abc"], "run-id"),
            (["--run-attempt", "0"], "run-attempt"),
            (["--built-at", "not-a-date"], "built-at"),
            (["--approval-status", "approved"], "signed-notarized"),
            (
                ["--signature-status", "signed-notarized", "--approval-status", "approved"],
                "approver",
            ),
            (
                [
                    "--signature-status",
                    "signed-notarized",
                    "--approval-status",
                    "approved",
                    "--approver",
                    "X",
                    "--approved-at",
                    "nope",
                ],
                "approved-at",
            ),
            (["--approver", "X"], "approval-status approved"),
            (["--approved-at", "2026-01-01T00:00:00Z"], "approval-status approved"),
            (["--commit", "   "], "commit"),
            (["--ref", "  "], "ref"),
            (["--event", "  "], "event"),
        ]
        for extra, expected in cases:
            with self.subTest(extra=extra):
                proc = self.generate(extra=extra)
                self.assertEqual(proc.returncode, 2, msg=f"stderr:\n{proc.stderr}")
                self.assertIn(expected, proc.stderr)
                self.assertFalse((self.output_dir / "release-metadata.json").exists())

    def test_missing_required_options_exit_two(self) -> None:
        for missing in ("--artifacts-dir", "--output-dir", "--commit", "--run-id"):
            with self.subTest(missing=missing):
                args = self.make_generate_args()
                index = args.index(missing)
                trimmed = args[:index] + args[index + 2 :]
                proc = run_script(GENERATE, trimmed)
                self.assertEqual(proc.returncode, 2, msg=proc.stderr)
                self.assertFalse((self.output_dir / "release-metadata.json").exists())


class VerifyFailureTests(ReleaseFixture):
    def setUp(self) -> None:
        super().setUp()
        self.generate_ok()

    # ---- artifact tampering ---------------------------------------------
    def test_tampered_artifact_bytes_fails(self) -> None:
        path = self.artifact_path("deb")
        original = path.read_bytes()
        with open(path, "ab") as handle:
            handle.write(b"X")
        self.assert_verify_fails(
            expect=[
                "size mismatch: metadata says",
                "sha256 mismatch: metadata says",
                "SHA256SUMS: hash mismatch for",
            ]
        )
        # Flip one byte in place: size still matches, hash does not.
        flipped = bytearray(original)
        flipped[0] ^= 0xFF
        path.write_bytes(bytes(flipped))
        proc = self.assert_verify_fails(expect=["sha256 mismatch: metadata says", "SHA256SUMS: hash mismatch"])
        self.assertNotIn("size mismatch", proc.stdout)

    def test_tampered_metadata_size_fails(self) -> None:
        def bump_size(metadata):
            metadata["artifacts"][0]["sizeBytes"] += 1

        self.mutate_metadata(bump_size)
        self.assert_verify_fails(expect="size mismatch: metadata says")

    def test_tampered_metadata_hash_fails(self) -> None:
        def zero_hash(metadata):
            metadata["artifacts"][0]["sha256"] = "0" * 64

        self.mutate_metadata(zero_hash)
        self.assert_verify_fails(expect="sha256 mismatch: metadata says")

    def test_missing_artifact_file_fails(self) -> None:
        path = self.artifact_path("msi")
        path.unlink()
        self.assert_verify_fails(
            expect=[
                "file is missing from the release directory",
                "expected file missing from release directory",
                "SHA256SUMS: lists file not present in release directory",
            ]
        )

    def test_extra_file_fails(self) -> None:
        (self.output_dir / "unexpected-extra.bin").write_bytes(b"junk")
        self.assert_verify_fails(
            expect=[
                "unexpected extra file in release directory",
                "SHA256SUMS: missing entry for file",
            ]
        )

    def test_extra_subdirectory_fails(self) -> None:
        (self.output_dir / "subdir").mkdir()
        self.assert_verify_fails(expect="unexpected subdirectory in release directory")

    def test_symlinked_artifact_fails(self) -> None:
        path = self.artifact_path("deb")
        outside = self.tmp / "outside.deb"
        shutil.move(str(path), str(outside))
        try:
            os.symlink(str(outside), str(path))
        except (OSError, NotImplementedError) as exc:  # pragma: no cover
            self.skipTest(f"symlinks unavailable: {exc}")
        self.assert_verify_fails(
            expect=["symlink", "unexpected symlink in release directory"]
        )

    # ---- metadata schema / structure ------------------------------------
    def test_missing_metadata_fails(self) -> None:
        (self.output_dir / "release-metadata.json").unlink()
        self.assert_verify_fails(expect="release-metadata.json not found")

    def test_bad_json_metadata_fails(self) -> None:
        (self.output_dir / "release-metadata.json").write_text("{not json", encoding="utf-8")
        self.assert_verify_fails(expect="release-metadata.json is not valid JSON")

    def test_non_object_metadata_fails(self) -> None:
        (self.output_dir / "release-metadata.json").write_text("[]", encoding="utf-8")
        self.assert_verify_fails(expect="root must be a JSON object")

    def test_release_dir_missing_fails(self) -> None:
        self.assert_verify_fails(
            expect="release directory not found",
            release_dir=self.tmp / "no-such-dir",
        )

    def test_metadata_mutations_fail(self) -> None:
        base = (self.output_dir / "release-metadata.json").read_text(encoding="utf-8")
        cases = [
            ("schemaVersion-2", lambda m: m.__setitem__("schemaVersion", 2), "schemaVersion"),
            ("schemaVersion-bool", lambda m: m.__setitem__("schemaVersion", True), "schemaVersion"),
            ("candidate-false", lambda m: m.__setitem__("candidate", False), "candidate"),
            ("candidate-missing", lambda m: m.pop("candidate"), "candidate"),
            ("candidate-string", lambda m: m.__setitem__("candidate", "true"), "candidate"),
            ("product", lambda m: m.__setitem__("product", "Other Product"), "product"),
            ("version", lambda m: m.__setitem__("version", "9.9.9"), "version mismatch"),
            ("source-runId-str", lambda m: m["source"].__setitem__("runId", "123"), "source.runId"),
            ("source-runId-zero", lambda m: m["source"].__setitem__("runId", 0), "source.runId"),
            ("source-runId-negative", lambda m: m["source"].__setitem__("runId", -1), "source.runId"),
            ("source-runAttempt-zero", lambda m: m["source"].__setitem__("runAttempt", 0), "source.runAttempt"),
            ("source-commit-empty", lambda m: m["source"].__setitem__("commit", " "), "source.commit"),
            ("source-commit-short", lambda m: m["source"].__setitem__("commit", "abc123"), "7-40"),
            (
                "source-commit-uppercase",
                lambda m: m["source"].__setitem__("commit", "0123456789ABCDEF0123456789ABCDEF01234567"),
                "source.commit",
            ),
            ("source-commit-nonhex", lambda m: m["source"].__setitem__("commit", "zzzzzzz"), "source.commit"),
            (
                "source-commit-too-long",
                lambda m: m["source"].__setitem__("commit", "0123456789abcdef0123456789abcdef01234567a"),
                "source.commit",
            ),
            ("source-workflow-empty", lambda m: m["source"].__setitem__("workflow", ""), "source.workflow"),
            ("builtAt-invalid", lambda m: m.__setitem__("builtAt", "yesterday"), "builtAt"),
            ("generatedAt-missing", lambda m: m.pop("generatedAt"), "generatedAt"),
            ("buildEnv-unit", lambda m: m["buildEnvironment"].__setitem__("unit", "GB"), "buildEnvironment.unit"),
            (
                "sizeLimit-raised-60mb",
                lambda m: (
                    m["sizeLimit"].__setitem__("limit", 60),
                    m["sizeLimit"].__setitem__("limitBytes", 60_000_000),
                ),
                "exceeds the hard 50 MB gate",
            ),
            (
                "sizeLimit-inconsistent-bytes",
                lambda m: m["sizeLimit"].__setitem__("limitBytes", 60_000_000),
                "sizeLimit.limitBytes",
            ),
            ("checks-missing", lambda m: m.pop("checks"), "checks must be an object"),
            ("checks-sizeGate", lambda m: m["checks"].__setitem__("sizeGate", "fail"), "checks.sizeGate"),
            ("checks-license", lambda m: m["checks"].__setitem__("licenseAuditBlocked", 1), "checks.licenseAuditBlocked"),
            ("checks-test", lambda m: m["checks"].__setitem__("testReportAllPassed", False), "checks.testReportAllPassed"),
            ("checks-count", lambda m: m["checks"].__setitem__("artifactCount", 4), "checks.artifactCount"),
            ("checks-present", lambda m: m["checks"].__setitem__("allArtifactsPresent", False), "checks.allArtifactsPresent"),
            ("artifact-sizeBytes", lambda m: m["artifacts"][0].__setitem__("sizeBytes", m["artifacts"][0]["sizeBytes"] + 1), "size mismatch: metadata says"),
            ("artifact-sha", lambda m: m["artifacts"][0].__setitem__("sha256", "0" * 64), "sha256 mismatch: metadata says"),
            ("artifact-sizeGate", lambda m: m["artifacts"][0].__setitem__("sizeGate", "fail"), "sizeGate: is 'fail'"),
            ("artifact-arch-duplicate", lambda m: m["artifacts"][3].__setitem__("arch", "aarch64"), "duplicate artifact for dmg/macos/aarch64"),
            ("artifact-missing", lambda m: m["artifacts"].pop(), "expected exactly 5 entries"),
            ("artifact-extra", lambda m: m["artifacts"].append(dict(m["artifacts"][0])), "expected exactly 5 entries"),
            ("artifact-traversal", lambda m: m["artifacts"][0].__setitem__("fileName", "../evil.deb"), "bare basename"),
            ("artifact-sig-mismatch", lambda m: m["artifacts"][0].__setitem__("signatureStatus", "signed-notarized"), "does not match signature.status"),
            (
                "publishReady-true",
                lambda m: (m.__setitem__("publishReady", True), m["signature"].__setitem__("publishReady", True)),
                "publishReady must be false",
            ),
            ("sig-signed-true", lambda m: m["signature"].__setitem__("signed", True), "signature.signed must be false"),
            ("sig-notarized-true", lambda m: m["signature"].__setitem__("notarized", True), "signature.notarized must be false"),
            ("sig-status-signed", lambda m: m["signature"].__setitem__("status", "signed-notarized"), "--allow-unsigned only accepts"),
            ("sig-unknown-status", lambda m: m["signature"].__setitem__("status", "maybe-signed"), "signature.status"),
            ("blockers-empty", lambda m: m.__setitem__("releaseBlockers", []), "releaseBlockers must be"),
            (
                "blockers-extra",
                lambda m: m.__setitem__(
                    "releaseBlockers",
                    ["signing-notarization-pending", "human-approval-pending", "extra-blocker"],
                ),
                "releaseBlockers must be",
            ),
            ("blockers-not-list", lambda m: m.__setitem__("releaseBlockers", "nope"), "releaseBlockers"),
            (
                "approval-approved-no-approver",
                lambda m: (m["approval"].__setitem__("status", "approved"), m["approval"].__setitem__("approver", "")),
                "approver is empty",
            ),
            (
                "approval-approved-no-approvedAt",
                lambda m: (
                    m["approval"].__setitem__("status", "approved"),
                    m["approval"].__setitem__("approver", "Release Manager"),
                    m["approval"].__setitem__("approvedAt", None),
                ),
                "approvedAt is missing or empty",
            ),
            (
                "approval-approved-bad-approvedAt",
                lambda m: (
                    m["approval"].__setitem__("status", "approved"),
                    m["approval"].__setitem__("approver", "Release Manager"),
                    m["approval"].__setitem__("approvedAt", "yesterday"),
                ),
                "not a valid ISO-8601 timestamp",
            ),
            (
                "approval-approved-valid-on-unsigned",
                lambda m: (
                    m["approval"].__setitem__("status", "approved"),
                    m["approval"].__setitem__("approver", "Release Manager"),
                    m["approval"].__setitem__("approvedAt", "2026-12-24T00:00:00Z"),
                ),
                "only valid for signed-notarized",
            ),
            (
                "approval-pending-with-approver",
                lambda m: m["approval"].__setitem__("approver", "Someone"),
                "approver is set",
            ),
            (
                "approval-pending-with-approvedAt",
                lambda m: m["approval"].__setitem__("approvedAt", "2026-12-24T00:00:00Z"),
                "approvedAt is set",
            ),
            (
                "approval-unknown-status",
                lambda m: m["approval"].__setitem__("status", "blessed"),
                "approval.status",
            ),
            ("signature-missing", lambda m: m.pop("signature"), "signature must be an object"),
            ("approval-missing", lambda m: m.pop("approval"), "approval must be an object"),
        ]
        try:
            for label, mutator, expected in cases:
                with self.subTest(case=label):
                    metadata = json.loads(base)
                    mutator(metadata)
                    self.save_metadata(metadata)
                    self.assert_verify_fails(expect=expected)
        finally:
            (self.output_dir / "release-metadata.json").write_text(base, encoding="utf-8")

    # ---- version files vs metadata --------------------------------------
    def test_verify_version_mismatch_with_repo_files_fails(self) -> None:
        other_root = write_repo_root(self.tmp / "repo-other", package="0.2.0", cargo="0.2.0", tauri="0.2.0")
        self.assert_verify_fails(
            expect=["version mismatch", "package.json", "expected '0.1.0'"],
            repo_root=other_root,
        )

    # ---- supporting content semantics -----------------------------------
    def test_invalid_sbom_content_fails(self) -> None:
        cases = [
            (b"{bad", "SBOM is not valid JSON"),
            (b"[]", "root must be a JSON object"),
            (make_sbom_bytes(bomFormat="SPDX"), "bomFormat must be 'CycloneDX'"),
            (make_sbom_bytes(specVersion="1.4"), "specVersion must be '1.5'"),
            (make_sbom_bytes(components=[]), "components' must be a non-empty list"),
            (make_sbom_bytes(components=[{"version": "1.0.0"}]), "missing a non-empty 'name'"),
        ]
        for data, expected in cases:
            with self.subTest(expected=expected):
                self.rewrite_supporting("sbom", data)
                self.assert_verify_fails(expect=["content check failed", expected])

    def test_license_audit_blocked_fails(self) -> None:
        self.rewrite_supporting("license-audit", make_audit_bytes(blocked=3))
        self.assert_verify_fails(expect=["license audit reports 3 blocked", "0 required"])
        # blocked summary says 0 but the blocked list is non-empty.
        self.rewrite_supporting(
            "license-audit",
            make_audit_bytes(blocked=0, blocked_list=[{"name": "sneaky", "version": "1.0.0"}]),
        )
        self.assert_verify_fails(expect="blocked' list is non-empty")

    def test_test_report_content_failures(self) -> None:
        failed_suites = [
            {"id": "rust-unit", "status": "failed", "passed": 10, "failed": 2, "ignored": 0, "exitCode": 1},
            {"id": "frontend-unit", "status": "passed", "passed": 5, "failed": 0, "ignored": 0, "exitCode": 0},
        ]
        self.rewrite_supporting(
            "test-report",
            make_report_bytes(all_passed=False, failed=2, suites=failed_suites),
        )
        self.assert_verify_fails(
            expect=["test report allPassed is not true", "summary.failed is 2", "failed suites"]
        )
        # allPassed true but summary.failed > 0.
        self.rewrite_supporting("test-report", make_report_bytes(all_passed=True, failed=1))
        self.assert_verify_fails(expect="summary.failed is 1")
        # allPassed true, summary.failed 0, but a suite claims failed status.
        self.rewrite_supporting(
            "test-report",
            make_report_bytes(all_passed=True, failed=0, suites=failed_suites),
        )
        self.assert_verify_fails(expect="failed suites")
        # schemaVersion mismatch when present.
        self.rewrite_supporting("test-report", make_report_bytes(schemaVersion=2))
        self.assert_verify_fails(expect="schemaVersion")

    def test_notices_boundary_and_empty_fails(self) -> None:
        self.rewrite_supporting("third-party-notices", b"")
        self.assert_verify_fails(expect=["third-party notices are too small", "empty"])
        self.rewrite_supporting("third-party-notices", b"x" * 1000)
        self.assert_verify_fails(expect="too small (1000 bytes")
        self.rewrite_supporting("third-party-notices", b"   \n\t  ")
        self.assert_verify_fails(expect="too small")
        self.rewrite_supporting("third-party-notices", b"x" * 1001)
        self.verify_ok()
        # invalid UTF-8
        self.rewrite_supporting("third-party-notices", b"\xff\xfe" + b"x" * 1200)
        self.assert_verify_fails(expect="not valid UTF-8")

    def test_release_notes_empty_fails(self) -> None:
        for data in (b"", b"   \n\t\n", b"\xef\xbb\xbf\n"):
            with self.subTest(data=data):
                self.rewrite_supporting("release-notes", data)
                self.assert_verify_fails(expect="release notes are empty")

    def test_missing_supporting_file_fails(self) -> None:
        sbom = self.output_dir / "sbom.cdx.json"
        sbom.unlink()
        self.assert_verify_fails(
            expect=[
                "supporting file 'sbom.cdx.json' (role=sbom): file is missing",
                "expected file missing from release directory",
                "SHA256SUMS: lists file not present in release directory",
            ]
        )

    def test_missing_supporting_role_in_metadata_fails(self) -> None:
        metadata = self.load_metadata()
        entry = next(item for item in metadata["supportingFiles"] if item["role"] == "test-report")
        metadata["supportingFiles"] = [item for item in metadata["supportingFiles"] if item["role"] != "test-report"]
        self.save_metadata(metadata)
        (self.output_dir / entry["fileName"]).unlink()
        self.recompute_sums()
        self.assert_verify_fails(
            expect=["missing required supporting file role 'test-report'"]
        )

    def test_unknown_supporting_role_fails(self) -> None:
        extra_file = self.output_dir / "extra-report.json"
        extra_file.write_bytes(make_report_bytes())
        metadata = self.load_metadata()
        metadata["supportingFiles"].append(
            {
                "fileName": "extra-report.json",
                "role": "extra-report",
                "sizeBytes": extra_file.stat().st_size,
                "sha256": sha256_file(extra_file),
            }
        )
        self.save_metadata(metadata)
        self.recompute_sums()
        self.assert_verify_fails(
            expect=[
                "unexpected role 'extra-report'",
                "SHA256SUMS: entry 'extra-report.json' is not declared",
            ]
        )

    def test_supporting_file_tampering_fails(self) -> None:
        path = self.output_dir / "license-audit.json"
        original = path.read_bytes()
        path.write_bytes(original + b" ")
        self.assert_verify_fails(
            expect=["supporting file 'license-audit.json'", "size mismatch", "sha256 mismatch"]
        )
        path.write_bytes(original)
        self.verify_ok()

    def test_non_canonical_supporting_file_name_is_accepted(self) -> None:
        old = self.output_dir / "sbom.cdx.json"
        new = self.output_dir / "my-sbom.cdx.json"
        old.rename(new)
        metadata = self.load_metadata()
        entry = next(item for item in metadata["supportingFiles"] if item["role"] == "sbom")
        entry["fileName"] = "my-sbom.cdx.json"
        self.save_metadata(metadata)
        self.recompute_sums()
        self.verify_ok()

    # ---- SHA256SUMS ------------------------------------------------------
    def test_sha256sums_tampering_fails(self) -> None:
        sums_path = self.output_dir / "SHA256SUMS"
        base = sums_path.read_text(encoding="utf-8")
        lines = base.splitlines()
        first_hash = lines[0].split("  ")[0]
        cases = [
            ("hash", base.replace(first_hash, "0" * 64, 1), "hash mismatch for"),
            ("drop-line", "\n".join(lines[:-1]) + "\n", "missing entry for file"),
            ("extra-line", base + f"{'0' * 64}  ghost.bin\n", "lists file not present in release directory"),
            ("blank-line", base + "\n", "blank line"),
            ("malformed", base + "deadbeef  bad.bin\n", "malformed entry"),
            ("single-space", base + f"{'0' * 64} single.txt\n", "malformed entry"),
            ("list-metadata", base + f"{'0' * 64}  release-metadata.json\n", "must not be listed"),
            ("duplicate", base + lines[0] + "\n", "duplicate entry"),
            ("crlf", base.replace("\n", "\r\n"), "LF line endings"),
        ]
        try:
            for label, text, expected in cases:
                with self.subTest(case=label):
                    sums_path.write_bytes(text.encode("utf-8"))
                    self.assert_verify_fails(expect=["SHA256SUMS", expected])
        finally:
            sums_path.write_text(base, encoding="utf-8")
        self.verify_ok()
        sums_path.unlink()
        self.assert_verify_fails(expect="SHA256SUMS not found in release directory")

    # ---- signature modes -------------------------------------------------
    def test_strict_mode_rejects_unsigned_candidate(self) -> None:
        self.assertIs(self.load_metadata()["candidate"], True)
        proc = self.assert_verify_fails(
            allow_unsigned=False,
            expect=[
                "正式发布需要签名/公证",
                "--allow-unsigned",
                "approval.status == 'approved'",
                "candidate == false",
            ],
        )
        self.assertIn("strict release mode", proc.stdout)

    def test_signed_notarized_with_pending_approval_fails_strict_mode(self) -> None:
        out = self.tmp / "signed-pending"
        self.generate_ok(output_dir=out, signature_status="signed-notarized")
        metadata = self.load_metadata(out)
        self.assertEqual(
            metadata["signature"]["status"],
            "signed-notarized",
        )
        self.assertIs(metadata["signature"]["signed"], True)
        self.assertIs(metadata["signature"]["notarized"], True)
        self.assertIs(metadata["signature"]["publishReady"], True)
        self.assertIs(metadata["publishReady"], True)
        self.assertIs(metadata["candidate"], False)
        self.assertEqual(metadata["approval"]["status"], "pending")
        self.assertEqual(metadata["releaseBlockers"], ["human-approval-pending"])
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=False,
            expect=["人工批准", "approval.status == 'approved'", "releaseBlockers 为空"],
        )
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=True,
            expect=["--allow-unsigned only accepts", "candidate == true"],
        )

    def test_allow_unsigned_rejects_signed_bundle(self) -> None:
        out = self.tmp / "signed-approved2"
        self.generate_ok(
            output_dir=out,
            signature_status="signed-notarized",
            approval_status="approved",
            approver="Release Manager",
            approved_at="2026-12-24T00:00:00Z",
        )
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=True,
            expect=[
                "--allow-unsigned only accepts signature.status 'unsigned-candidate'",
                "candidate == true",
            ],
        )

    def test_strict_mode_rejects_signed_with_signature_blocker(self) -> None:
        out = self.tmp / "signed-approved3"
        self.generate_ok(
            output_dir=out,
            signature_status="signed-notarized",
            approval_status="approved",
            approver="Release Manager",
            approved_at="2026-12-24T00:00:00Z",
        )

        def add_blocker(metadata):
            metadata["releaseBlockers"] = ["signing-notarization-pending"]

        self.mutate_metadata(add_blocker, out)
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=False,
            expect=["releaseBlockers must be []", "releaseBlockers 为空"],
        )

    def test_signed_notarized_with_candidate_true_fails(self) -> None:
        out = self.tmp / "signed-approved-candidate-true"
        self.generate_ok(
            output_dir=out,
            signature_status="signed-notarized",
            approval_status="approved",
            approver="Release Manager",
            approved_at="2026-12-24T00:00:00Z",
        )

        def force_candidate_true(metadata):
            metadata["candidate"] = True

        self.mutate_metadata(force_candidate_true, out)
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=False,
            expect=[
                "candidate must be false for signature.status 'signed-notarized'",
                "正式发布要求 candidate == false",
            ],
        )
        self.assert_verify_fails(
            release_dir=out,
            allow_unsigned=True,
            expect=["--allow-unsigned only accepts", "candidate"],
        )

    def test_allow_unsigned_rejects_candidate_false(self) -> None:
        self.mutate_metadata(lambda metadata: metadata.__setitem__("candidate", False))
        self.assert_verify_fails(
            allow_unsigned=True,
            expect=[
                "candidate must be true for signature.status 'unsigned-candidate'",
                "--allow-unsigned requires candidate == true",
            ],
        )

    def test_approved_without_valid_approved_at_fails(self) -> None:
        out = self.tmp / "signed-approved-bad-at"
        self.generate_ok(
            output_dir=out,
            signature_status="signed-notarized",
            approval_status="approved",
            approver="Release Manager",
            approved_at="2026-12-24T00:00:00Z",
        )
        base = (out / "release-metadata.json").read_text(encoding="utf-8")
        try:
            for label, bad_value in (
                ("null", None),
                ("empty", ""),
                ("whitespace", "   "),
                ("not-iso", "yesterday"),
                ("out-of-range", "2026-13-40T99:99:99Z"),
            ):
                with self.subTest(case=label):
                    metadata = json.loads(base)
                    metadata["approval"]["approvedAt"] = bad_value
                    self.save_metadata(metadata, out)
                    self.assert_verify_fails(
                        release_dir=out,
                        allow_unsigned=False,
                        expect=[
                            "approvedAt is missing or empty" if label in ("null", "empty", "whitespace") else "not a valid ISO-8601 timestamp",
                            "正式发布需要非空且合法的 approval.approvedAt",
                        ],
                    )
        finally:
            (out / "release-metadata.json").write_text(base, encoding="utf-8")
        self.verify_ok(release_dir=out, allow_unsigned=False)

    def test_approved_without_approver_fails(self) -> None:
        out = self.tmp / "signed-approved-bad-approver"
        self.generate_ok(
            output_dir=out,
            signature_status="signed-notarized",
            approval_status="approved",
            approver="Release Manager",
            approved_at="2026-12-24T00:00:00Z",
        )
        base = (out / "release-metadata.json").read_text(encoding="utf-8")
        try:
            for bad_approver in (None, "", "   "):
                with self.subTest(approver=bad_approver):
                    metadata = json.loads(base)
                    metadata["approval"]["approver"] = bad_approver
                    self.save_metadata(metadata, out)
                    self.assert_verify_fails(
                        release_dir=out,
                        allow_unsigned=False,
                        expect=[
                            "approver is empty",
                            "正式发布需要非空的 approval.approver",
                        ],
                    )
        finally:
            (out / "release-metadata.json").write_text(base, encoding="utf-8")

    def test_unsigned_with_approved_metadata_fails(self) -> None:
        def approve_unsigned(metadata):
            metadata["approval"] = {
                "status": "approved",
                "approver": "Release Manager",
                "approvedAt": "2026-12-24T00:00:00Z",
            }

        self.mutate_metadata(approve_unsigned)
        self.assert_verify_fails(
            allow_unsigned=True,
            expect="only valid for signed-notarized releases",
        )
        self.assert_verify_fails(
            allow_unsigned=False,
            expect=["only valid for signed-notarized releases", "正式发布需要签名/公证"],
        )

    # ---- CI environment bindings (--expected-*) ---------------------------
    def test_expected_ci_bindings_match_passes(self) -> None:
        proc = self.verify_ok(
            expected_commit=COMMIT,
            expected_run_id=12345,
            expected_run_attempt=1,
        )
        self.assertIn("expected commit", proc.stdout)
        self.assertIn("expected run-id", proc.stdout)
        self.assertIn("expected run-attempt", proc.stdout)

    def test_expected_ci_bindings_mismatch_fails(self) -> None:
        self.assert_verify_fails(
            expected_commit="f" * 40,
            expect=["expected commit mismatch", COMMIT],
        )
        self.assert_verify_fails(
            expected_run_id=999,
            expect=["expected run-id mismatch", "12345"],
        )
        self.assert_verify_fails(
            expected_run_attempt=2,
            expect=["expected run-attempt mismatch"],
        )
        proc = self.assert_verify_fails(
            expected_commit="f" * 40,
            expected_run_id=999,
            expected_run_attempt=9,
            expect=[
                "expected commit mismatch",
                "expected run-id mismatch",
                "expected run-attempt mismatch",
            ],
        )
        self.assertIn("RESULT: FAIL", proc.stdout)

    def test_expected_arguments_are_validated_as_arguments(self) -> None:
        base = ["--release-dir", str(self.output_dir), "--repo-root", str(self.repo_root)]
        cases = [
            (["--expected-commit", "xyz"], "expected-commit"),
            (["--expected-commit", "abc123"], "expected-commit"),
            (["--expected-commit", "ABCDEF0"], "expected-commit"),
            (["--expected-run-id", "0"], "expected-run-id"),
            (["--expected-run-id", "abc"], "expected-run-id"),
            (["--expected-run-attempt", "0"], "expected-run-attempt"),
        ]
        for extra, expected in cases:
            with self.subTest(extra=extra):
                proc = run_script(VERIFY, base + extra)
                self.assertEqual(proc.returncode, 2, msg=proc.stderr)
                self.assertIn(expected, proc.stderr)

    # ---- cross-file bindings ---------------------------------------------
    def test_cross_file_binding_mismatches_fail(self) -> None:
        report_no_version = json.loads(make_report_bytes())
        report_no_version.pop("version")
        report_no_commit = json.loads(make_report_bytes())
        report_no_commit.pop("commit")
        cases = [
            (
                "sbom",
                make_sbom_bytes(component_version="9.9.9"),
                ["content check failed", "SBOM metadata.component.version", "9.9.9"],
            ),
            (
                "test-report",
                make_report_bytes(version="9.9.9"),
                ["content check failed", "test report version", "9.9.9"],
            ),
            (
                "test-report",
                make_report_bytes(commit="deadbeef" * 5),
                ["content check failed", "test report commit", "does not match"],
            ),
            (
                "test-report",
                make_report_bytes(commit="unknown"),
                ["content check failed", "does not identify the source commit"],
            ),
            (
                "test-report",
                json.dumps(report_no_version).encode("utf-8"),
                ["content check failed", "test report 'version' must be a non-empty string"],
            ),
            (
                "test-report",
                json.dumps(report_no_commit).encode("utf-8"),
                ["content check failed", "test report 'commit' must be a non-empty string"],
            ),
            (
                "license-audit",
                make_audit_bytes(version="9.9.9"),
                ["content check failed", "license audit version", "9.9.9"],
            ),
        ]
        for role, data, expected in cases:
            with self.subTest(role=role, expected=expected[1]):
                self.rewrite_supporting(role, data)
                self.assert_verify_fails(expect=expected)

    def test_sbom_missing_component_fails_and_audit_version_is_optional(self) -> None:
        sbom = json.loads(make_sbom_bytes())
        del sbom["metadata"]["component"]
        self.rewrite_supporting("sbom", json.dumps(sbom).encode("utf-8"))
        self.assert_verify_fails(
            expect=["content check failed", "'metadata.component' must be an object"]
        )
        # Restore a valid SBOM; an audit without a version field is tolerated
        # (A's audit includes version, which is enforced when present).
        self.rewrite_supporting("sbom", make_sbom_bytes())
        self.rewrite_supporting("license-audit", make_audit_bytes(omit_version=True))
        self.verify_ok()
        # When the version field is present it must match the release version.
        self.rewrite_supporting("license-audit", make_audit_bytes(version="0.2.0"))
        self.assert_verify_fails(expect=["license audit version", "does not match"])

    # ---- CLI argument errors --------------------------------------------
    def test_missing_release_dir_argument_exits_two(self) -> None:
        proc = run_script(VERIFY, ["--allow-unsigned"])
        self.assertEqual(proc.returncode, 2)

    def test_unknown_argument_exits_two(self) -> None:
        proc = run_script(VERIFY, ["--release-dir", str(self.output_dir), "--bogus"])
        self.assertEqual(proc.returncode, 2)


if __name__ == "__main__":
    unittest.main()
