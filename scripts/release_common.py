#!/usr/bin/env python3
"""Shared helpers for the stage-10 release manifest and verification scripts.

Owned by the release-manifest workstream (``scripts/release_*.py``).
Python 3.9+, standard library only, no network access.

Conventions (see /tmp/stage10-contract.md and docs/RELEASE.md):
- Package size unit: decimal MB, hard gate 50,000,000 bytes (Q-07 candidate).
- Expected artifacts (exactly 5):
    macOS aarch64 DMG, macOS x86_64 DMG, Windows x86_64 MSI,
    Linux x86_64 DEB, Linux x86_64 RPM.
- Signature states:
    ``unsigned-candidate`` -> signed=false, notarized=false, publishReady=false
    ``signed-notarized``   -> signed=true,  notarized=true,  publishReady=true
  ``publishReady`` follows the signature state (contract section 3.1); human
  approval is tracked separately via ``approval`` and ``releaseBlockers``.
"""

from __future__ import annotations

import hashlib
import json
import math
import os
import re
from datetime import datetime, timezone
from typing import Any, Dict, Iterable, List, Optional, Tuple

PRODUCT = "Auronex Remote Access Studio"
DEFAULT_VERSION = "0.1.0"
WORKFLOW_NAME = "CI"
SCHEMA_VERSION = 1

DEFAULT_UNIT = "MB"
DEFAULT_LIMIT = 50
# Hard ceiling fixed by the contract (Q-07 candidate: decimal MB, 50,000,000 bytes).
HARD_LIMIT_BYTES = 50_000_000
UNIT_MULTIPLIERS = {"MB": 1_000_000, "MiB": 1024 * 1024}

PACKAGE_EXTENSIONS = ("dmg", "msi", "deb", "rpm")

# (kind, platform, arch)
EXPECTED_ARTIFACTS: Tuple[Tuple[str, str, str], ...] = (
    ("dmg", "macos", "aarch64"),
    ("dmg", "macos", "x86_64"),
    ("msi", "windows", "x86_64"),
    ("deb", "linux", "x86_64"),
    ("rpm", "linux", "x86_64"),
)
EXPECTED_ARTIFACT_KEYS = frozenset(EXPECTED_ARTIFACTS)

SUPPORTING_ROLES: Tuple[str, ...] = (
    "sbom",
    "license-audit",
    "third-party-notices",
    "release-notes",
    "test-report",
)
SUPPORTING_ROLE_FILES = {
    "sbom": "sbom.cdx.json",
    "license-audit": "license-audit.json",
    "third-party-notices": "THIRD-PARTY-NOTICES.md",
    "release-notes": "release-notes.md",
    "test-report": "test-report.json",
}
METADATA_FILE_NAME = "release-metadata.json"
CHECKSUMS_FILE_NAME = "SHA256SUMS"
RESERVED_FILE_NAMES = frozenset({METADATA_FILE_NAME, CHECKSUMS_FILE_NAME})

SIGNATURE_UNSIGNED = "unsigned-candidate"
SIGNATURE_SIGNED = "signed-notarized"
SIGNATURE_STATUSES = (SIGNATURE_UNSIGNED, SIGNATURE_SIGNED)
SIGNATURE_NOTE_UNSIGNED = "Q-16 证书未配置；仅候选发布，正式发布前必须签名/公证"
SIGNATURE_NOTE_SIGNED = "已签名并公证（自动检查通过）；仍需人工批准后方可正式发布"
APPROVAL_STATUSES = ("pending", "approved")
BLOCKER_SIGNING = "signing-notarization-pending"
BLOCKER_APPROVAL = "human-approval-pending"

MIN_NOTICES_BYTES = 1000
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
# Git commit id binding: 7-40 lowercase hexadecimal characters (short or full SHA-1).
COMMIT_RE = re.compile(r"^[0-9a-f]{7,40}$")


def dump_json(obj: Any) -> str:
    """Serialize JSON deterministically (2-space indent, UTF-8, trailing LF)."""
    return json.dumps(obj, indent=2, ensure_ascii=False) + "\n"


def is_int(value: Any) -> bool:
    """True for real integers (booleans are not integers here)."""
    return type(value) is int


def clean_number(value: float) -> Any:
    """Render integral floats as ints so metadata reads ``50`` not ``50.0``."""
    number = float(value)
    if number.is_integer():
        return int(number)
    return number


def limit_bytes(limit_value: float, unit: str) -> int:
    """Convert a numeric limit in MB/MiB to bytes (same math as check_package_size)."""
    if unit not in UNIT_MULTIPLIERS:
        raise ValueError(f"unsupported unit {unit!r}; expected one of {list(UNIT_MULTIPLIERS)}")
    if (
        isinstance(limit_value, bool)
        or not isinstance(limit_value, (int, float))
        or not math.isfinite(float(limit_value))
        or float(limit_value) <= 0
    ):
        raise ValueError("limit must be a positive finite number")
    return int(float(limit_value) * UNIT_MULTIPLIERS[unit])


# ---------------------------------------------------------------------------
# Timestamps
# ---------------------------------------------------------------------------


def now_utc() -> datetime:
    return datetime.now(timezone.utc).replace(microsecond=0)


def format_iso_utc(dt: datetime) -> str:
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=timezone.utc)
    return dt.astimezone(timezone.utc).replace(microsecond=0).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_iso8601(value: Any) -> Optional[datetime]:
    """Parse an ISO-8601 timestamp (``Z`` suffix supported) into aware UTC."""
    if not isinstance(value, str) or not value.strip():
        return None
    raw = value.strip()
    normalized = raw[:-1] + "+00:00" if raw.endswith(("Z", "z")) else raw
    try:
        parsed = datetime.fromisoformat(normalized)
    except ValueError:
        return None
    if parsed.tzinfo is None:
        parsed = parsed.replace(tzinfo=timezone.utc)
    return parsed.astimezone(timezone.utc)


def normalize_iso8601(value: Any) -> Optional[str]:
    parsed = parse_iso8601(value)
    return format_iso_utc(parsed) if parsed is not None else None


def now_iso() -> str:
    return format_iso_utc(now_utc())


def source_date_epoch_iso() -> Optional[str]:
    """Return SOURCE_DATE_EPOCH as UTC ISO-8601, or None when unset/invalid."""
    raw = os.environ.get("SOURCE_DATE_EPOCH", "").strip()
    if not raw:
        return None
    try:
        epoch = int(raw)
    except ValueError:
        return None
    if epoch < 0:
        return None
    try:
        return format_iso_utc(datetime.fromtimestamp(epoch, tz=timezone.utc))
    except (OverflowError, OSError, ValueError):
        return None


def default_repo_root(script_file: str) -> str:
    """Repository root derived from ``scripts/<script>.py``."""
    return os.path.dirname(os.path.dirname(os.path.realpath(script_file)))


# ---------------------------------------------------------------------------
# Hashing
# ---------------------------------------------------------------------------


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


# ---------------------------------------------------------------------------
# File names and artifact classification
# ---------------------------------------------------------------------------


def validate_basename(name: Any, allow_reserved: bool = False) -> Optional[str]:
    """Validate that ``name`` is a safe bare basename. Returns an error or None."""
    if not isinstance(name, str) or not name:
        return "file name must be a non-empty string"
    if name in (".", ".."):
        return f"invalid file name: {name!r}"
    if "/" in name or "\\" in name:
        return f"file name must be a bare basename without path separators: {name!r}"
    if any(ord(ch) < 32 or ord(ch) == 127 for ch in name):
        return f"file name contains control characters: {name!r}"
    if name != name.strip():
        return f"file name must not have leading/trailing whitespace: {name!r}"
    if not allow_reserved and name in RESERVED_FILE_NAMES:
        return f"file name is reserved: {name!r}"
    return None


def validate_commit_sha(value: Any) -> Optional[str]:
    """Validate a git commit SHA (7-40 lowercase hex chars). Returns error or None."""
    if not isinstance(value, str) or not COMMIT_RE.match(value):
        return (
            f"must be 7-40 lowercase hexadecimal characters matching "
            f"^[0-9a-f]{{7,40}}$, got {value!r}"
        )
    return None


def package_kind(file_name: str) -> Optional[str]:
    lower = file_name.lower()
    for extension in PACKAGE_EXTENSIONS:
        if lower.endswith("." + extension):
            return extension
    return None


def detect_dmg_arch(file_name: str) -> Tuple[Optional[str], Optional[str]]:
    """Map a DMG file name to a macOS architecture token.

    Returns ``(arch, error)``. Ambiguous names (both arm and x86 tokens) fail.
    """
    lower = file_name.lower()
    has_arm = "aarch64" in lower or "arm64" in lower
    has_x86 = "x64" in lower or "x86_64" in lower or "x86-64" in lower or "amd64" in lower
    if has_arm and has_x86:
        return None, f"ambiguous macOS architecture tokens in {file_name!r} (both arm and x86 markers)"
    if has_arm:
        return "aarch64", None
    if has_x86:
        return "x86_64", None
    return None, (
        f"cannot determine macOS architecture (aarch64/arm64/x64/x86_64/amd64) from {file_name!r}"
    )


def classify_artifact_name(file_name: str) -> Tuple[Optional[Tuple[str, str, str]], Optional[str]]:
    """Classify an artifact file name into ``(kind, platform, arch)``.

    Rules (contract section 1):
    - ``.dmg``: ``aarch64``/``arm64`` -> macOS aarch64; ``x64``/``x86_64``/``amd64``
      -> macOS x86_64. Exactly one architecture marker is required.
    - ``.msi`` -> Windows x86_64; ``.deb``/``.rpm`` -> Linux x86_64.
      Explicit arm markers in non-DMG names are rejected.
    """
    base_error = validate_basename(file_name)
    if base_error:
        return None, base_error
    kind = package_kind(file_name)
    if kind is None:
        return None, f"unsupported artifact type (expected .dmg/.msi/.deb/.rpm): {file_name!r}"
    lower = file_name.lower()
    if kind == "dmg":
        arch, arch_error = detect_dmg_arch(file_name)
        if arch_error or arch is None:
            return None, arch_error
        return ("dmg", "macos", arch), None
    if "aarch64" in lower or "arm64" in lower:
        return None, (
            f"unexpected arm architecture marker in {kind} artifact name "
            f"(only x86_64 is expected): {file_name!r}"
        )
    if kind == "msi":
        return ("msi", "windows", "x86_64"), None
    if kind == "deb":
        return ("deb", "linux", "x86_64"), None
    return ("rpm", "linux", "x86_64"), None


# ---------------------------------------------------------------------------
# Version files
# ---------------------------------------------------------------------------

VERSION_FILE_KEYS = ("package.json", "src-tauri/Cargo.toml", "src-tauri/tauri.conf.json")


def _read_json_version(path: str, label: str) -> Tuple[Optional[str], Optional[str]]:
    try:
        with open(path, "rb") as handle:
            raw = handle.read()
    except OSError as exc:
        return None, f"{label}: cannot read {path}: {exc}"
    try:
        text = raw.decode("utf-8")
        obj = json.loads(text)
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        return None, f"{label}: not valid JSON ({exc})"
    if not isinstance(obj, dict):
        return None, f"{label}: root must be a JSON object"
    version = obj.get("version")
    if not isinstance(version, str) or not version.strip():
        return None, f"{label}: missing non-empty 'version' string"
    return version.strip(), None


def _read_cargo_package_version(path: str) -> Tuple[Optional[str], Optional[str]]:
    try:
        with open(path, "rb") as handle:
            text = handle.read().decode("utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        return None, f"src-tauri/Cargo.toml: cannot read {path}: {exc}"
    section: Optional[str] = None
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        header = re.match(r"^\[([^\]]+)\]\s*(?:#.*)?$", line)
        if header:
            section = header.group(1).strip()
            continue
        if section == "package":
            match = re.match(r"""^version\s*=\s*["']([^"']+)["']\s*(?:#.*)?$""", line)
            if match:
                value = match.group(1).strip()
                if value:
                    return value, None
    return None, f"src-tauri/Cargo.toml: could not find [package] version in {path}"


def read_version_files(repo_root: str) -> Tuple[Dict[str, Optional[str]], List[str]]:
    """Read the three version declarations. Returns (versions, errors)."""
    versions: Dict[str, Optional[str]] = {}
    errors: List[str] = []
    package_path = os.path.join(repo_root, "package.json")
    tauri_path = os.path.join(repo_root, "src-tauri", "tauri.conf.json")
    cargo_path = os.path.join(repo_root, "src-tauri", "Cargo.toml")
    value, error = _read_json_version(package_path, "package.json")
    versions["package.json"] = value
    if error:
        errors.append(error)
    value, error = _read_cargo_package_version(cargo_path)
    versions["src-tauri/Cargo.toml"] = value
    if error:
        errors.append(error)
    value, error = _read_json_version(tauri_path, "src-tauri/tauri.conf.json")
    versions["src-tauri/tauri.conf.json"] = value
    if error:
        errors.append(error)
    return versions, errors


def check_version_consistency(
    repo_root: str, expected_version: str
) -> Tuple[bool, Dict[str, Optional[str]], List[str]]:
    """Require package.json == Cargo.toml == tauri.conf.json == expected_version."""
    versions, errors = read_version_files(repo_root)
    for key in VERSION_FILE_KEYS:
        value = versions.get(key)
        if value is not None and value != expected_version:
            errors.append(
                f"version mismatch: {key} declares {value!r}, expected {expected_version!r}"
            )
    consistent = not errors and all(versions.get(key) == expected_version for key in VERSION_FILE_KEYS)
    return consistent, versions, errors


# ---------------------------------------------------------------------------
# Supporting file content validation
# ---------------------------------------------------------------------------


def _parse_json_object(data: bytes, label: str) -> Tuple[Optional[Dict[str, Any]], List[str]]:
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as exc:
        return None, [f"{label} is not valid UTF-8: {exc}"]
    try:
        obj = json.loads(text)
    except json.JSONDecodeError as exc:
        return None, [f"{label} is not valid JSON: {exc}"]
    if not isinstance(obj, dict):
        return None, [f"{label} root must be a JSON object"]
    return obj, []


def parse_sbom(data: bytes) -> Tuple[Optional[Dict[str, Any]], List[str]]:
    """Validate a CycloneDX 1.5 JSON SBOM. Returns (obj_or_none, errors)."""
    obj, errors = _parse_json_object(data, "SBOM")
    if obj is None:
        return None, errors
    if obj.get("bomFormat") != "CycloneDX":
        errors.append(f"SBOM bomFormat must be 'CycloneDX', got {obj.get('bomFormat')!r}")
    if obj.get("specVersion") != "1.5":
        errors.append(f"SBOM specVersion must be '1.5', got {obj.get('specVersion')!r}")
    components = obj.get("components")
    if not isinstance(components, list) or not components:
        errors.append("SBOM 'components' must be a non-empty list")
    else:
        bad_indexes = []
        for index, component in enumerate(components):
            if (
                not isinstance(component, dict)
                or not isinstance(component.get("name"), str)
                or not component.get("name").strip()
            ):
                bad_indexes.append(str(index))
        if bad_indexes:
            shown = ", ".join(bad_indexes[:5])
            suffix = "..." if len(bad_indexes) > 5 else ""
            errors.append(f"SBOM components missing a non-empty 'name' at indexes: {shown}{suffix}")
    return obj, errors


def sbom_binding_errors(
    obj: Optional[Dict[str, Any]], expected_version: Optional[str]
) -> List[str]:
    """Cross-file binding: SBOM metadata.component.version == release version."""
    if obj is None or expected_version is None:
        return []
    errors: List[str] = []
    metadata = obj.get("metadata")
    if not isinstance(metadata, dict):
        errors.append(
            "SBOM 'metadata' must be an object containing component.version for version binding"
        )
        return errors
    component = metadata.get("component")
    if not isinstance(component, dict):
        errors.append(
            "SBOM 'metadata.component' must be an object containing the application version"
        )
        return errors
    actual = component.get("version")
    if not isinstance(actual, str) or not actual.strip():
        errors.append("SBOM 'metadata.component.version' must be a non-empty string")
    elif actual != expected_version:
        errors.append(
            f"SBOM metadata.component.version {actual!r} does not match "
            f"release version {expected_version!r}"
        )
    return errors


def parse_license_audit(
    data: bytes,
) -> Tuple[Optional[Dict[str, Any]], Optional[int], List[str]]:
    """Structurally validate license-audit.json.

    Returns ``(obj, blocked_count, structural_errors)``. ``blocked_count`` is
    ``summary.blocked`` when present as a non-negative integer, otherwise None.
    """
    obj, errors = _parse_json_object(data, "license audit")
    if obj is None:
        return None, None, errors
    blocked: Optional[int] = None
    summary = obj.get("summary")
    if not isinstance(summary, dict):
        errors.append("license audit 'summary' must be an object")
    else:
        raw_blocked = summary.get("blocked")
        if not is_int(raw_blocked):
            errors.append(
                f"license audit 'summary.blocked' must be an integer, got {raw_blocked!r}"
            )
        elif raw_blocked < 0:
            errors.append(
                f"license audit 'summary.blocked' must be >= 0, got {raw_blocked}"
            )
        else:
            blocked = raw_blocked
    if "blocked" in obj and not isinstance(obj.get("blocked"), list):
        errors.append("license audit 'blocked' must be a list when present")
    return obj, blocked, errors


def license_audit_gate_errors(
    obj: Optional[Dict[str, Any]], blocked: Optional[int]
) -> List[str]:
    """Semantic gate: zero blocked components, and no blocked entries listed."""
    errors: List[str] = []
    if blocked is None:
        errors.append("license audit did not expose summary.blocked")
    elif blocked > 0:
        errors.append(f"license audit reports {blocked} blocked component(s); 0 required")
    blocked_list = obj.get("blocked") if isinstance(obj, dict) else None
    if isinstance(blocked_list, list) and blocked_list:
        names: List[str] = []
        for item in blocked_list[:5]:
            if isinstance(item, dict):
                names.append(f"{item.get('name', '?')}@{item.get('version', '?')}")
            else:
                names.append(str(item))
        suffix = ", ..." if len(blocked_list) > 5 else ""
        errors.append(
            f"license audit 'blocked' list is non-empty ({len(blocked_list)}): "
            f"{', '.join(names)}{suffix}"
        )
    return errors


def license_audit_binding_errors(
    obj: Optional[Dict[str, Any]], expected_version: Optional[str]
) -> List[str]:
    """Cross-file binding: license audit version (when present) == release version."""
    if not isinstance(obj, dict) or expected_version is None:
        return []
    if "version" not in obj:
        return []
    actual = obj.get("version")
    if not isinstance(actual, str) or not actual.strip():
        return ["license audit 'version' must be a non-empty string when present"]
    if actual != expected_version:
        return [
            f"license audit version {actual!r} does not match "
            f"release version {expected_version!r}"
        ]
    return []


def parse_test_report(
    data: bytes,
) -> Tuple[Optional[Dict[str, Any]], Optional[bool], List[str]]:
    """Structurally validate test-report.json.

    Returns ``(obj, all_passed, structural_errors)``. ``all_passed`` is
    ``allPassed`` when present as a boolean, otherwise None.
    """
    obj, errors = _parse_json_object(data, "test report")
    if obj is None:
        return None, None, errors
    all_passed: Optional[bool] = None
    raw_all_passed = obj.get("allPassed")
    if type(raw_all_passed) is not bool:
        errors.append(f"test report 'allPassed' must be a boolean, got {raw_all_passed!r}")
    else:
        all_passed = raw_all_passed
    summary = obj.get("summary")
    if not isinstance(summary, dict):
        errors.append("test report 'summary' must be an object")
    else:
        raw_failed = summary.get("failed")
        if not is_int(raw_failed):
            errors.append(
                f"test report 'summary.failed' must be an integer, got {raw_failed!r}"
            )
        elif raw_failed < 0:
            errors.append(f"test report 'summary.failed' must be >= 0, got {raw_failed}")
    if "schemaVersion" in obj and obj.get("schemaVersion") != 1:
        errors.append(
            f"test report 'schemaVersion' must be 1 when present, got {obj.get('schemaVersion')!r}"
        )
    if "suites" in obj:
        suites = obj.get("suites")
        if not isinstance(suites, list):
            errors.append("test report 'suites' must be a list when present")
        else:
            for index, suite in enumerate(suites):
                if not isinstance(suite, dict):
                    errors.append(f"test report suites[{index}] must be an object")
                    continue
                if "status" in suite and suite.get("status") not in ("passed", "failed"):
                    errors.append(
                        f"test report suites[{index}].status must be 'passed' or 'failed', "
                        f"got {suite.get('status')!r}"
                    )
                if "failed" in suite and (
                    not is_int(suite.get("failed")) or suite.get("failed") < 0
                ):
                    errors.append(
                        f"test report suites[{index}].failed must be a non-negative integer"
                    )
    return obj, all_passed, errors


def test_report_gate_errors(
    obj: Optional[Dict[str, Any]], all_passed: Optional[bool]
) -> List[str]:
    """Semantic gate: allPassed true, failed == 0, no failed suites."""
    errors: List[str] = []
    if all_passed is not True:
        errors.append("test report allPassed is not true")
    if isinstance(obj, dict):
        summary = obj.get("summary")
        if isinstance(summary, dict):
            failed = summary.get("failed")
            if is_int(failed) and failed != 0:
                errors.append(f"test report summary.failed is {failed}; 0 required")
        suites = obj.get("suites")
        if isinstance(suites, list):
            failed_suites: List[str] = []
            for suite in suites:
                if not isinstance(suite, dict):
                    continue
                suite_id = str(suite.get("id", "?"))
                if suite.get("status") == "failed":
                    failed_suites.append(suite_id)
                suite_failed = suite.get("failed")
                if is_int(suite_failed) and suite_failed > 0:
                    failed_suites.append(f"{suite_id}(failed={suite_failed})")
            if failed_suites:
                errors.append(
                    "test report contains failed suites: " + ", ".join(failed_suites)
                )
    return errors


def test_report_binding_errors(
    obj: Optional[Dict[str, Any]],
    expected_version: Optional[str],
    expected_commit: Optional[str],
) -> List[str]:
    """Cross-file binding: test report version/commit must match the release."""
    if not isinstance(obj, dict):
        return []
    errors: List[str] = []
    if expected_version is not None:
        actual_version = obj.get("version")
        if not isinstance(actual_version, str) or not actual_version.strip():
            errors.append("test report 'version' must be a non-empty string")
        elif actual_version != expected_version:
            errors.append(
                f"test report version {actual_version!r} does not match "
                f"release version {expected_version!r}"
            )
    if expected_commit is not None:
        actual_commit = obj.get("commit")
        if not isinstance(actual_commit, str) or not actual_commit.strip():
            errors.append(
                "test report 'commit' must be a non-empty string matching metadata.source.commit"
            )
        elif actual_commit.strip() in ("unknown", "local", "none"):
            errors.append(
                f"test report commit {actual_commit!r} does not identify the source commit; "
                f"expected {expected_commit!r}"
            )
        elif actual_commit != expected_commit:
            errors.append(
                f"test report commit {actual_commit!r} does not match "
                f"metadata.source.commit {expected_commit!r}"
            )
    return errors


def validate_notices_bytes(data: bytes) -> List[str]:
    """Third-party notices must be non-trivial UTF-8 text (> 1000 bytes)."""
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as exc:
        return [f"third-party notices are not valid UTF-8: {exc}"]
    errors: List[str] = []
    if len(data) <= MIN_NOTICES_BYTES:
        errors.append(
            f"third-party notices are too small ({len(data)} bytes; "
            f"require > {MIN_NOTICES_BYTES} bytes)"
        )
    if not text.strip():
        errors.append("third-party notices are empty")
    return errors


def validate_release_notes_bytes(data: bytes) -> List[str]:
    """Release notes must contain non-whitespace UTF-8 text."""
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as exc:
        return [f"release notes are not valid UTF-8: {exc}"]
    if not text.lstrip("\ufeff").strip():
        return ["release notes are empty"]
    return []


def validate_supporting_bytes(
    role: str,
    data: bytes,
    expected_version: Optional[str] = None,
    expected_commit: Optional[str] = None,
) -> List[str]:
    """Validate a supporting file's content according to its role.

    When ``expected_version`` / ``expected_commit`` are supplied, cross-file
    bindings are enforced as well: SBOM ``metadata.component.version`` and
    license audit ``version`` (when present) must equal ``expected_version``;
    test report ``version`` must equal ``expected_version`` and test report
    ``commit`` must equal ``expected_commit``.
    """
    if role == "sbom":
        obj, errors = parse_sbom(data)
        if errors:
            return errors
        return sbom_binding_errors(obj, expected_version)
    if role == "license-audit":
        obj, blocked, errors = parse_license_audit(data)
        if errors:
            return errors
        errors = license_audit_gate_errors(obj, blocked)
        errors.extend(license_audit_binding_errors(obj, expected_version))
        return errors
    if role == "test-report":
        obj, all_passed, errors = parse_test_report(data)
        if errors:
            return errors
        errors = test_report_gate_errors(obj, all_passed)
        if expected_version is not None or expected_commit is not None:
            errors.extend(
                test_report_binding_errors(obj, expected_version, expected_commit)
            )
        return errors
    if role == "third-party-notices":
        return validate_notices_bytes(data)
    if role == "release-notes":
        return validate_release_notes_bytes(data)
    return [f"unknown supporting file role: {role!r}"]


# ---------------------------------------------------------------------------
# SHA256SUMS
# ---------------------------------------------------------------------------


def parse_sha256sums(text: str) -> Tuple[List[Tuple[str, str]], List[str]]:
    """Parse ``<sha256>  <fileName>`` lines. Returns ([(name, digest)], errors)."""
    entries: List[Tuple[str, str]] = []
    errors: List[str] = []
    if not isinstance(text, str):
        return entries, ["SHA256SUMS content is not text"]
    if "\r" in text:
        errors.append("SHA256SUMS must use LF line endings (found CR)")
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines = lines[:-1]
    seen = set()
    for index, line in enumerate(lines, start=1):
        if line == "":
            errors.append(f"line {index}: blank line is not allowed")
            continue
        match = re.match(r"^([0-9a-f]{64})  (.+)$", line)
        if not match:
            errors.append(
                f"line {index}: malformed entry (expected '<sha256>  <fileName>'): {line!r}"
            )
            continue
        digest, name = match.group(1), match.group(2)
        if name in RESERVED_FILE_NAMES:
            errors.append(f"line {index}: {name} must not be listed in SHA256SUMS")
            continue
        base_error = validate_basename(name, allow_reserved=True)
        if base_error:
            errors.append(f"line {index}: {base_error}")
            continue
        if name in seen:
            errors.append(f"line {index}: duplicate entry for {name!r}")
            continue
        seen.add(name)
        entries.append((name, digest))
    return entries, errors


def build_sha256sums(entries: Iterable[Tuple[str, str]]) -> str:
    """Build SHA256SUMS content sorted by file name from (name, digest) pairs."""
    ordered = sorted(entries, key=lambda item: item[0])
    return "".join(f"{digest}  {name}\n" for name, digest in ordered)


# ---------------------------------------------------------------------------
# Signature / approval / release blockers
# ---------------------------------------------------------------------------


def build_signature(signature_status: str) -> Dict[str, Any]:
    if signature_status == SIGNATURE_UNSIGNED:
        return {
            "status": SIGNATURE_UNSIGNED,
            "signed": False,
            "notarized": False,
            "publishReady": False,
            "note": SIGNATURE_NOTE_UNSIGNED,
        }
    if signature_status == SIGNATURE_SIGNED:
        return {
            "status": SIGNATURE_SIGNED,
            "signed": True,
            "notarized": True,
            "publishReady": True,
            "note": SIGNATURE_NOTE_SIGNED,
        }
    raise ValueError(f"unsupported signature status: {signature_status!r}")


def build_approval(
    approval_status: str, approver: Optional[str] = None, approved_at: Optional[str] = None
) -> Dict[str, Any]:
    if approval_status == "pending":
        return {"status": "pending", "approver": None, "approvedAt": None}
    if approval_status == "approved":
        return {"status": "approved", "approver": approver, "approvedAt": approved_at}
    raise ValueError(f"unsupported approval status: {approval_status!r}")


def build_release_blockers(signature_status: str, approval_status: str) -> List[str]:
    """Derive the fixed releaseBlockers list from signature/approval state.

    - unsigned-candidate (must be approval pending): [signing, human-approval]
    - signed-notarized + approval pending: [human-approval]
    - signed-notarized + approval approved: []
    """
    if signature_status == SIGNATURE_UNSIGNED:
        if approval_status != "pending":
            raise ValueError(
                "unsigned-candidate requires approval status 'pending' "
                "(approval is only valid for signed-notarized releases)"
            )
        return [BLOCKER_SIGNING, BLOCKER_APPROVAL]
    if signature_status == SIGNATURE_SIGNED:
        if approval_status == "pending":
            return [BLOCKER_APPROVAL]
        if approval_status == "approved":
            return []
        raise ValueError(f"unsupported approval status: {approval_status!r}")
    raise ValueError(f"unsupported signature status: {signature_status!r}")


def validate_signature_policy(metadata: Dict[str, Any], allow_unsigned: bool) -> List[str]:
    """Validate signature/approval/candidate/publishReady/releaseBlockers.

    State machine (contract section 3.1 + stage-10 hardening):
    - unsigned-candidate: candidate=true, signed=false, notarized=false,
      publishReady=false, approval pending with empty approver/approvedAt,
      releaseBlockers=[signing-notarization-pending, human-approval-pending].
    - signed-notarized + approval pending: candidate=false, signed/notarized/
      publishReady=true, approver/approvedAt empty,
      releaseBlockers=[human-approval-pending].
    - signed-notarized + approval approved: candidate=false, signed/notarized/
      publishReady=true, non-empty approver and non-empty valid ISO-8601
      approvedAt, releaseBlockers=[].

    Strict mode (default) requires signed-notarized + approval approved
    (candidate false, releaseBlockers empty). Candidate mode
    (``--allow-unsigned``) requires unsigned-candidate (candidate true,
    publishReady false).
    """
    errors: List[str] = []
    signature = metadata.get("signature")
    approval = metadata.get("approval")
    blockers_value = metadata.get("releaseBlockers")
    top_publish_ready = metadata.get("publishReady")
    candidate = metadata.get("candidate")

    # (signed, notarized, publishReady, candidate)
    expected_flags = {
        SIGNATURE_UNSIGNED: (False, False, False, True),
        SIGNATURE_SIGNED: (True, True, True, False),
    }

    if type(candidate) is not bool:
        errors.append(f"candidate must be a boolean, got {candidate!r}")

    status: Optional[str] = None
    if not isinstance(signature, dict):
        errors.append("signature must be an object")
    else:
        raw_status = signature.get("status")
        if raw_status not in SIGNATURE_STATUSES:
            errors.append(
                f"signature.status must be one of {list(SIGNATURE_STATUSES)}, got {raw_status!r}"
            )
        else:
            status = raw_status
            (
                expected_signed,
                expected_notarized,
                expected_publish,
                expected_candidate,
            ) = expected_flags[status]
            for key, expected_value in (
                ("signed", expected_signed),
                ("notarized", expected_notarized),
                ("publishReady", expected_publish),
            ):
                actual = signature.get(key)
                if type(actual) is not bool:
                    errors.append(f"signature.{key} must be a boolean, got {actual!r}")
                elif actual != expected_value:
                    errors.append(
                        f"signature.{key} must be {str(expected_value).lower()} for status "
                        f"{status!r}, got {str(actual).lower()}"
                    )
            if type(candidate) is bool and candidate != expected_candidate:
                errors.append(
                    f"candidate must be {str(expected_candidate).lower()} for signature.status "
                    f"{status!r}, got {str(candidate).lower()}"
                )
        if not isinstance(signature.get("note"), str):
            errors.append("signature.note must be a string")

    if type(top_publish_ready) is not bool:
        errors.append(f"publishReady must be a boolean, got {top_publish_ready!r}")
    elif status is not None:
        expected_publish = expected_flags[status][2]
        if top_publish_ready != expected_publish:
            errors.append(
                f"publishReady must be {str(expected_publish).lower()} for signature.status "
                f"{status!r}, got {str(top_publish_ready).lower()}"
            )
        if isinstance(signature, dict) and type(signature.get("publishReady")) is bool:
            if top_publish_ready != signature.get("publishReady"):
                errors.append("publishReady does not match signature.publishReady")

    approval_status: Optional[str] = None
    approver: Any = None
    if not isinstance(approval, dict):
        errors.append("approval must be an object")
    else:
        raw_approval_status = approval.get("status")
        approver = approval.get("approver")
        approved_at = approval.get("approvedAt")
        if raw_approval_status not in APPROVAL_STATUSES:
            errors.append(
                f"approval.status must be one of {list(APPROVAL_STATUSES)}, "
                f"got {raw_approval_status!r}"
            )
        else:
            approval_status = raw_approval_status
            if approval_status == "pending":
                if approver not in (None, ""):
                    errors.append("approval.status is 'pending' but approval.approver is set")
                if approved_at not in (None, ""):
                    errors.append("approval.status is 'pending' but approval.approvedAt is set")
            else:
                if not isinstance(approver, str) or not approver.strip():
                    errors.append("approval.status is 'approved' but approval.approver is empty")
                if not isinstance(approved_at, str) or not approved_at.strip():
                    errors.append(
                        "approval.status is 'approved' but approval.approvedAt is missing or empty"
                    )
                elif parse_iso8601(approved_at) is None:
                    errors.append(
                        "approval.status is 'approved' but approval.approvedAt is not a valid "
                        f"ISO-8601 timestamp: {approved_at!r}"
                    )

    # Unsigned candidates are never approved; human approval only applies to
    # signed-notarized releases.
    if status == SIGNATURE_UNSIGNED and approval_status == "approved":
        errors.append(
            "approval.status 'approved' is only valid for signed-notarized releases; "
            "unsigned-candidate must remain pending"
        )

    blockers: List[str] = []
    if not isinstance(blockers_value, list) or any(
        not isinstance(item, str) for item in blockers_value
    ):
        errors.append("releaseBlockers must be a list of strings")
    else:
        blockers = list(blockers_value)
        if len(set(blockers)) != len(blockers):
            errors.append("releaseBlockers contains duplicate entries")
        if status == SIGNATURE_UNSIGNED:
            expected_blockers = [BLOCKER_SIGNING, BLOCKER_APPROVAL]
            if blockers != expected_blockers:
                errors.append(
                    f"releaseBlockers must be {expected_blockers} for unsigned-candidate, "
                    f"got {blockers}"
                )
        elif status == SIGNATURE_SIGNED:
            if approval_status == "pending":
                expected_blockers = [BLOCKER_APPROVAL]
                if blockers != expected_blockers:
                    errors.append(
                        f"releaseBlockers must be {expected_blockers} for signed-notarized "
                        f"with approval pending, got {blockers}"
                    )
            elif approval_status == "approved":
                if blockers:
                    errors.append(
                        "releaseBlockers must be [] for signed-notarized with approval approved, "
                        f"got {blockers}"
                    )
            else:
                signing_like = [
                    item
                    for item in blockers
                    if "sign" in item.lower()
                    or "notar" in item.lower()
                    or "unsigned" in item.lower()
                ]
                if signing_like:
                    errors.append(
                        "releaseBlockers must not list signing/notarization blockers for "
                        f"signed-notarized: {signing_like}"
                    )

    if allow_unsigned:
        if status != SIGNATURE_UNSIGNED:
            errors.append(
                f"--allow-unsigned only accepts signature.status {SIGNATURE_UNSIGNED!r}; "
                f"got {status!r} (use strict mode for signed releases)"
            )
        if type(candidate) is bool and candidate is not True:
            errors.append("--allow-unsigned requires candidate == true (unsigned-candidate)")
    else:
        if status != SIGNATURE_SIGNED:
            errors.append(
                f"正式发布需要签名/公证（signature.status == {SIGNATURE_SIGNED!r}）；"
                "候选发布请加 --allow-unsigned"
            )
        if type(candidate) is bool and candidate is not False:
            errors.append("正式发布要求 candidate == false（signed-notarized）")
        if approval_status != "approved":
            errors.append("正式发布需要人工批准（approval.status == 'approved'）")
        else:
            if not isinstance(approver, str) or not approver.strip():
                errors.append("正式发布需要非空的 approval.approver")
            approved_at_value = (
                approval.get("approvedAt") if isinstance(approval, dict) else None
            )
            if (
                not isinstance(approved_at_value, str)
                or parse_iso8601(approved_at_value) is None
            ):
                errors.append("正式发布需要非空且合法的 approval.approvedAt")
        if blockers:
            errors.append(f"正式发布要求 releaseBlockers 为空，当前为 {blockers}")
    return errors


def validate_checks_block(checks: Any, artifact_count: Optional[int]) -> List[str]:
    """Validate the ``checks`` summary block against expected gate results."""
    if not isinstance(checks, dict):
        return ["checks must be an object"]
    errors: List[str] = []
    expected: Dict[str, Any] = {
        "artifactCount": len(EXPECTED_ARTIFACTS),
        "expectedArtifactCount": len(EXPECTED_ARTIFACTS),
        "sizeGate": "pass",
        "allArtifactsPresent": True,
        "allSupportingFilesPresent": True,
        "versionConsistent": True,
        "testReportAllPassed": True,
        "licenseAuditBlocked": 0,
    }
    for key, expected_value in expected.items():
        actual = checks.get(key)
        if key in ("artifactCount", "expectedArtifactCount", "licenseAuditBlocked"):
            if not is_int(actual):
                errors.append(f"checks.{key} must be an integer, got {actual!r}")
            elif actual != expected_value:
                errors.append(f"checks.{key} must be {expected_value}, got {actual}")
        elif key == "sizeGate":
            if actual != "pass":
                errors.append(f"checks.sizeGate must be 'pass', got {actual!r}")
        else:
            if actual is not True:
                errors.append(f"checks.{key} must be true, got {actual!r}")
    if (
        artifact_count is not None
        and is_int(checks.get("artifactCount"))
        and checks.get("artifactCount") != artifact_count
    ):
        errors.append(
            f"checks.artifactCount ({checks.get('artifactCount')}) does not match "
            f"artifacts length ({artifact_count})"
        )
    return errors
