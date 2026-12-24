#!/usr/bin/env python3
"""Self-contained, read-only verification of a release-candidate bundle.

Usage:
    python3 scripts/verify_release.py --release-dir DIR [--allow-unsigned] \\
      [--repo-root DIR] [--expected-commit SHA] [--expected-run-id N] \\
      [--expected-run-attempt N]

``DIR`` is the output of ``scripts/generate_release_metadata.py --output-dir DIR``.
The verifier never writes to ``DIR``, never uses the network, and only needs
the Python standard library. It reads the three version files from the
repository checkout (default: the parent of ``scripts/``; override with
``--repo-root`` for a different checkout or test fixture).

Checks (contract section 3.2):
- release-metadata.json: valid JSON object, schemaVersion 1, product,
  version, source (commit 7-40 lowercase hex; runId/runAttempt positive
  integers), timestamps, buildEnvironment, sizeLimit, checks block, candidate.
- Version: package.json == src-tauri/Cargo.toml == src-tauri/tauri.conf.json
  == metadata.version.
- Cross-file bindings: SBOM ``metadata.component.version`` == metadata.version;
  license audit ``version`` (when present) == metadata.version;
  test report ``version`` == metadata.version and test report ``commit`` ==
  metadata.source.commit (both modes; "unknown"/missing commits fail).
- Artifacts: exactly 5, mapping exactly {2 DMG (macos aarch64 + x86_64),
  MSI (windows x86_64), DEB + RPM (linux x86_64)}; bare unique file names;
  each file exists, actual size/SHA-256 match metadata, sizeGate == pass,
  size <= limitBytes and <= the hard 50,000,000-byte gate; file name implies
  the declared kind/arch; no symlinks.
- Supporting files: exactly the 5 required roles (sbom, license-audit,
  third-party-notices, release-notes, test-report); each file exists, size
  and SHA-256 match; SBOM is CycloneDX 1.5 with components; license audit
  summary.blocked == 0 and no blocked entries; test report allPassed == true,
  summary.failed == 0 and no failed suites; notices are UTF-8 text > 1000
  bytes; release notes are non-empty UTF-8 text.
- Directory: exactly the declared files (no extras, subdirectories, or
  symlinks); SHA256SUMS exists, format ``<sha256>  <fileName>``, and covers
  exactly all files except release-metadata.json and SHA256SUMS with matching
  hashes.
- Signature/approval:
    strict (default): signature.status == "signed-notarized",
      candidate == false, signed/notarized/publishReady == true,
      approval.status == "approved" with non-empty approver and non-empty valid
      ISO-8601 approvedAt, releaseBlockers == [].
    candidate (``--allow-unsigned``): signature.status == "unsigned-candidate",
      candidate == true, signed/notarized/publishReady == false, approval
      pending (approver/approvedAt null), releaseBlockers ==
      ["signing-notarization-pending", "human-approval-pending"].
    signed-notarized + approval pending is a valid metadata state
    (candidate=false, publishReady=true, releaseBlockers=["human-approval-pending"])
    but fails strict mode until approval is recorded.
  publishReady semantics follow contract section 3.1: it tracks signature
  readiness (true for signed-notarized even while human approval is pending);
  human approval is enforced separately via approval/releaseBlockers.

Optional CI bindings (read-only, no files written): ``--expected-commit``
(7-40 hex), ``--expected-run-id``, ``--expected-run-attempt`` must each equal
metadata.source.commit / runId / runAttempt, otherwise [FAIL] and exit 1.
They are validated as arguments (bad formats exit 2). CI passes them to bind
the verified bundle to the actual workflow run; without them only format and
internal consistency checks apply.

Output: one ``[PASS]``/``[FAIL]`` line per check, then a RESULT summary.
Exit codes: 0 all checks passed; 1 verification failure; 2 invalid arguments.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
from typing import Any, Dict, List, Optional

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from release_common import (  # noqa: E402
    CHECKSUMS_FILE_NAME,
    EXPECTED_ARTIFACTS,
    EXPECTED_ARTIFACT_KEYS,
    HARD_LIMIT_BYTES,
    METADATA_FILE_NAME,
    PRODUCT,
    RESERVED_FILE_NAMES,
    SCHEMA_VERSION,
    SHA256_RE,
    SIGNATURE_STATUSES,
    SUPPORTING_ROLES,
    UNIT_MULTIPLIERS,
    check_version_consistency,
    classify_artifact_name,
    default_repo_root,
    parse_iso8601,
    parse_sha256sums,
    sha256_bytes,
    sha256_file,
    validate_basename,
    validate_checks_block,
    validate_commit_sha,
    validate_signature_policy,
    validate_supporting_bytes,
)


class Checker:
    def __init__(self) -> None:
        self.failures: List[str] = []
        self.pass_count = 0

    def ok(self, message: str) -> None:
        print(f"[PASS] {message}")
        self.pass_count += 1

    def fail(self, message: str) -> None:
        print(f"[FAIL] {message}")
        self.failures.append(message)

    def group(self, errors: List[str], pass_message: str) -> None:
        if errors:
            for error in errors:
                self.fail(error)
        else:
            self.ok(pass_message)

    def finish(self, label: str) -> int:
        if self.failures:
            print(f"RESULT: FAIL — {len(self.failures)} check(s) failed ({label})")
            return 1
        print(f"RESULT: PASS — {self.pass_count} checks passed ({label})")
        return 0


def _commit_arg(value: str) -> str:
    error = validate_commit_sha(value)
    if error:
        raise argparse.ArgumentTypeError(f"--expected-commit {error}")
    return value


def _positive_int_arg(value: str) -> int:
    try:
        parsed = int(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError(f"not an integer: {value!r}") from exc
    if parsed < 1:
        raise argparse.ArgumentTypeError("must be a positive integer (>= 1)")
    return parsed


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Verify a self-contained release-candidate bundle (read-only).",
    )
    parser.add_argument("--release-dir", required=True, help="release directory produced by generate_release_metadata.py")
    parser.add_argument(
        "--allow-unsigned",
        action="store_true",
        help="candidate mode: accept unsigned-candidate bundles with publishReady=false (approval pending allowed)",
    )
    parser.add_argument(
        "--repo-root",
        default=None,
        help="repository root containing package.json / src-tauri version files (default: derived from script location)",
    )
    parser.add_argument(
        "--expected-commit",
        type=_commit_arg,
        default=None,
        help="expected source commit SHA (7-40 lowercase hex); must equal metadata.source.commit",
    )
    parser.add_argument(
        "--expected-run-id",
        type=_positive_int_arg,
        default=None,
        help="expected CI run id (positive integer); must equal metadata.source.runId",
    )
    parser.add_argument(
        "--expected-run-attempt",
        type=_positive_int_arg,
        default=None,
        help="expected CI run attempt (positive integer); must equal metadata.source.runAttempt",
    )
    return parser


def _validate_metadata_schema(metadata: Dict[str, Any]) -> List[str]:
    """Validate top-level manifest schema; returns errors."""
    errors: List[str] = []
    schema_version = metadata.get("schemaVersion")
    if type(schema_version) is not int or schema_version != SCHEMA_VERSION:
        errors.append(f"schemaVersion: expected {SCHEMA_VERSION}, got {schema_version!r}")
    if type(metadata.get("candidate")) is not bool:
        errors.append(f"candidate: must be a boolean, got {metadata.get('candidate')!r}")
    if metadata.get("product") != PRODUCT:
        errors.append(f"product: expected {PRODUCT!r}, got {metadata.get('product')!r}")
    version = metadata.get("version")
    if not isinstance(version, str) or not version.strip():
        errors.append(f"version: must be a non-empty string, got {version!r}")

    source = metadata.get("source")
    if not isinstance(source, dict):
        errors.append("source: must be an object")
    else:
        commit_error = validate_commit_sha(source.get("commit"))
        if commit_error:
            errors.append(f"source.commit: {commit_error}")
        if not isinstance(source.get("ref"), str):
            errors.append("source.ref: must be a string")
        if type(source.get("runId")) is not int or source.get("runId") < 1:
            errors.append(f"source.runId: must be a positive integer (>= 1), got {source.get('runId')!r}")
        if type(source.get("runAttempt")) is not int or source.get("runAttempt") < 1:
            errors.append(f"source.runAttempt: must be a positive integer (>= 1), got {source.get('runAttempt')!r}")
        if not isinstance(source.get("event"), str) or not source.get("event").strip():
            errors.append("source.event: must be a non-empty string")
        if not isinstance(source.get("workflow"), str) or not source.get("workflow").strip():
            errors.append("source.workflow: must be a non-empty string")

    for key in ("builtAt", "generatedAt"):
        value = metadata.get(key)
        if not isinstance(value, str) or parse_iso8601(value) is None:
            errors.append(f"{key}: must be an ISO-8601 timestamp string, got {value!r}")

    build_env = metadata.get("buildEnvironment")
    if not isinstance(build_env, dict):
        errors.append("buildEnvironment: must be an object")
    else:
        for key in ("os", "runner"):
            if not isinstance(build_env.get(key), str) or not build_env.get(key).strip():
                errors.append(f"buildEnvironment.{key}: must be a non-empty string")
        if build_env.get("unit") not in UNIT_MULTIPLIERS:
            errors.append(
                f"buildEnvironment.unit: must be one of {list(UNIT_MULTIPLIERS)}, "
                f"got {build_env.get('unit')!r}"
            )

    size_limit = metadata.get("sizeLimit")
    if not isinstance(size_limit, dict):
        errors.append("sizeLimit: must be an object")
    else:
        unit = size_limit.get("unit")
        limit_value = size_limit.get("limit")
        raw_bytes = size_limit.get("limitBytes")
        if unit not in UNIT_MULTIPLIERS:
            errors.append(f"sizeLimit.unit: must be one of {list(UNIT_MULTIPLIERS)}, got {unit!r}")
        if (
            isinstance(limit_value, bool)
            or not isinstance(limit_value, (int, float))
            or not math.isfinite(float(limit_value))
            or float(limit_value) <= 0
        ):
            errors.append(f"sizeLimit.limit: must be a positive number, got {limit_value!r}")
        elif unit in UNIT_MULTIPLIERS:
            expected_bytes = int(float(limit_value) * UNIT_MULTIPLIERS[unit])
            if type(raw_bytes) is not int or raw_bytes != expected_bytes:
                errors.append(
                    f"sizeLimit.limitBytes: expected {expected_bytes} for {limit_value} {unit}, "
                    f"got {raw_bytes!r}"
                )
        if type(raw_bytes) is not int or raw_bytes <= 0:
            errors.append(f"sizeLimit.limitBytes: must be a positive integer, got {raw_bytes!r}")
        elif raw_bytes > HARD_LIMIT_BYTES:
            errors.append(
                f"sizeLimit.limitBytes ({raw_bytes:,}) exceeds the hard 50 MB gate "
                f"({HARD_LIMIT_BYTES:,} bytes)"
            )
        if (
            isinstance(build_env, dict)
            and unit in UNIT_MULTIPLIERS
            and build_env.get("unit") != unit
        ):
            errors.append(
                f"buildEnvironment.unit ({build_env.get('unit')!r}) does not match "
                f"sizeLimit.unit ({unit!r})"
            )

    if not isinstance(metadata.get("publishReady"), bool):
        errors.append(f"publishReady: must be a boolean, got {metadata.get('publishReady')!r}")
    blockers = metadata.get("releaseBlockers")
    if not isinstance(blockers, list) or any(not isinstance(item, str) for item in blockers):
        errors.append("releaseBlockers: must be a list of strings")
    if not isinstance(metadata.get("signature"), dict):
        errors.append("signature: must be an object")
    if not isinstance(metadata.get("approval"), dict):
        errors.append("approval: must be an object")
    return errors


def verify_release(
    release_dir: str,
    repo_root: str,
    allow_unsigned: bool,
    expected_commit: Optional[str] = None,
    expected_run_id: Optional[int] = None,
    expected_run_attempt: Optional[int] = None,
) -> int:
    checker = Checker()
    mode_label = "candidate mode --allow-unsigned" if allow_unsigned else "strict release mode"

    if not os.path.isdir(release_dir):
        checker.fail(f"release directory not found or not a directory: {release_dir}")
        return checker.finish(mode_label)

    metadata_path = os.path.join(release_dir, METADATA_FILE_NAME)
    if os.path.islink(metadata_path) or not os.path.isfile(metadata_path):
        checker.fail(f"{METADATA_FILE_NAME} not found in release directory: {release_dir}")
        return checker.finish(mode_label)
    try:
        with open(metadata_path, "rb") as handle:
            raw_metadata = handle.read()
        metadata = json.loads(raw_metadata.decode("utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        checker.fail(f"{METADATA_FILE_NAME} is not valid JSON: {exc}")
        return checker.finish(mode_label)
    if not isinstance(metadata, dict):
        checker.fail(f"{METADATA_FILE_NAME} root must be a JSON object")
        return checker.finish(mode_label)

    # ---- schema ----------------------------------------------------------
    schema_errors = _validate_metadata_schema(metadata)
    version = metadata.get("version")
    checker.group(
        schema_errors,
        f"manifest schema: schemaVersion=1, product={PRODUCT!r}, version={version!r}, "
        "source/timestamps/buildEnvironment/sizeLimit/signature/approval present",
    )

    artifacts_value = metadata.get("artifacts")
    artifact_count = len(artifacts_value) if isinstance(artifacts_value, list) else None
    checks_errors = validate_checks_block(metadata.get("checks"), artifact_count)
    checker.group(
        checks_errors,
        "checks block: 5/5 artifacts, sizeGate=pass, all present, version consistent, "
        "test report passed, 0 blocked licenses",
    )

    # ---- version consistency --------------------------------------------
    version_errors: List[str] = []
    repo_versions: Dict[str, Optional[str]] = {}
    if isinstance(version, str) and version.strip():
        _consistent, repo_versions, version_errors = check_version_consistency(repo_root, version)
    else:
        version_errors.append("metadata.version is missing; cannot compare version files")
    checker.group(
        version_errors,
        f"version {version} matches package.json, src-tauri/Cargo.toml and "
        "src-tauri/tauri.conf.json",
    )

    # ---- optional CI environment bindings (--expected-*) ------------------
    source = metadata.get("source") if isinstance(metadata.get("source"), dict) else {}
    for label, actual_value, expected_value in (
        ("commit", source.get("commit"), expected_commit),
        ("run-id", source.get("runId"), expected_run_id),
        ("run-attempt", source.get("runAttempt"), expected_run_attempt),
    ):
        if expected_value is None:
            continue
        if actual_value != expected_value:
            checker.fail(
                f"expected {label} mismatch: metadata.source has {actual_value!r}, "
                f"expected {expected_value!r}"
            )
        else:
            checker.ok(f"expected {label} {expected_value!r} matches metadata.source")

    # ---- artifact structure and mapping ---------------------------------
    artifact_errors: List[str] = []
    artifact_records: List[Dict[str, Any]] = []
    artifacts = metadata.get("artifacts")
    if not isinstance(artifacts, list):
        artifact_errors.append("artifacts: must be a list")
    else:
        if len(artifacts) != len(EXPECTED_ARTIFACTS):
            artifact_errors.append(
                f"artifacts: expected exactly {len(EXPECTED_ARTIFACTS)} entries, got {len(artifacts)}"
            )
        seen_keys: Dict[Any, int] = {}
        seen_names: Dict[str, int] = {}
        for index, entry in enumerate(artifacts):
            if not isinstance(entry, dict):
                artifact_errors.append(f"artifacts[{index}]: must be an object")
                continue
            name = entry.get("fileName")
            base_error = validate_basename(name)
            if base_error:
                artifact_errors.append(f"artifacts[{index}].fileName: {base_error}")
            else:
                if name in seen_names:
                    artifact_errors.append(
                        f"artifacts[{index}].fileName: duplicate file name {name!r} "
                        f"(also at index {seen_names[name]})"
                    )
                else:
                    seen_names[name] = index
            declared_key = (entry.get("kind"), entry.get("platform"), entry.get("arch"))
            if declared_key not in EXPECTED_ARTIFACT_KEYS:
                artifact_errors.append(
                    f"artifacts[{index}]: unexpected (kind, platform, arch)={declared_key!r}; "
                    f"expected one of {sorted(EXPECTED_ARTIFACT_KEYS)}"
                )
            else:
                if declared_key in seen_keys:
                    artifact_errors.append(
                        f"artifacts[{index}]: duplicate artifact for "
                        f"{declared_key[0]}/{declared_key[1]}/{declared_key[2]} "
                        f"(also at index {seen_keys[declared_key]})"
                    )
                else:
                    seen_keys[declared_key] = index
                if not base_error:
                    resolved_key, classify_error = classify_artifact_name(name)
                    if classify_error or resolved_key is None:
                        artifact_errors.append(
                            f"artifacts[{index}].fileName: {classify_error}"
                        )
                    elif resolved_key != declared_key:
                        artifact_errors.append(
                            f"artifacts[{index}].fileName {name!r} implies "
                            f"{resolved_key[0]}/{resolved_key[1]}/{resolved_key[2]} but metadata "
                            f"declares {declared_key[0]}/{declared_key[1]}/{declared_key[2]}"
                        )
            size_bytes = entry.get("sizeBytes")
            if type(size_bytes) is not int or size_bytes < 0:
                artifact_errors.append(
                    f"artifacts[{index}].sizeBytes: must be a non-negative integer, got {size_bytes!r}"
                )
            digest = entry.get("sha256")
            if not isinstance(digest, str) or not SHA256_RE.match(digest):
                artifact_errors.append(
                    f"artifacts[{index}].sha256: must be 64 lowercase hex characters, got {digest!r}"
                )
            size_gate = entry.get("sizeGate")
            if size_gate not in ("pass", "fail"):
                artifact_errors.append(
                    f"artifacts[{index}].sizeGate: must be 'pass' or 'fail', got {size_gate!r}"
                )
            elif size_gate != "pass":
                artifact_errors.append(
                    f"artifacts[{index}].sizeGate: is {size_gate!r}; every artifact must pass the size gate"
                )
            sig_status = entry.get("signatureStatus")
            if sig_status not in SIGNATURE_STATUSES:
                artifact_errors.append(
                    f"artifacts[{index}].signatureStatus: must be one of "
                    f"{list(SIGNATURE_STATUSES)}, got {sig_status!r}"
                )
            artifact_records.append(entry)
        for expected_key in EXPECTED_ARTIFACTS:
            if expected_key not in seen_keys:
                artifact_errors.append(
                    f"artifacts: missing expected artifact "
                    f"{expected_key[0]}/{expected_key[1]}/{expected_key[2]}"
                )
    checker.group(
        artifact_errors,
        "artifacts: exactly 5 expected artifacts with valid mapping "
        "(2 distinct DMG arches + MSI + DEB + RPM) and valid metadata fields",
    )

    # ---- per-artifact delivered file checks ------------------------------
    signature = metadata.get("signature") if isinstance(metadata.get("signature"), dict) else {}
    signature_status = signature.get("status") if isinstance(signature.get("status"), str) else None
    size_limit = metadata.get("sizeLimit") if isinstance(metadata.get("sizeLimit"), dict) else {}
    raw_limit_bytes = size_limit.get("limitBytes")
    limit_b = raw_limit_bytes if type(raw_limit_bytes) is int and raw_limit_bytes > 0 else HARD_LIMIT_BYTES
    effective_limit = min(limit_b, HARD_LIMIT_BYTES)

    artifact_file_names = set()
    for entry in artifact_records:
        name = entry.get("fileName")
        if not isinstance(name, str) or validate_basename(name) is not None:
            continue
        artifact_file_names.add(name)
        errors: List[str] = []
        path = os.path.join(release_dir, name)
        actual_size: Optional[int] = None
        actual_hash: Optional[str] = None
        if os.path.islink(path):
            errors.append("is a symlink; symlinks are not allowed in the release directory")
        elif not os.path.isfile(path):
            errors.append("file is missing from the release directory")
        else:
            try:
                actual_size = os.path.getsize(path)
                actual_hash = sha256_file(path)
            except OSError as exc:
                errors.append(f"cannot be read: {exc}")
            else:
                declared_size = entry.get("sizeBytes")
                if type(declared_size) is int and actual_size != declared_size:
                    errors.append(
                        f"size mismatch: metadata says {declared_size:,} bytes, "
                        f"actual file is {actual_size:,} bytes"
                    )
                declared_hash = entry.get("sha256")
                if isinstance(declared_hash, str) and actual_hash != declared_hash:
                    errors.append(
                        f"sha256 mismatch: metadata says {declared_hash}, actual file is {actual_hash}"
                    )
                if actual_size > effective_limit:
                    errors.append(
                        f"exceeds size gate: actual {actual_size:,} bytes > allowed {effective_limit:,} bytes"
                    )
        if signature_status is not None and entry.get("signatureStatus") != signature_status:
            errors.append(
                f"signatureStatus {entry.get('signatureStatus')!r} does not match "
                f"signature.status {signature_status!r}"
            )
        label = (
            f"artifact {entry.get('kind')}/{entry.get('platform')}/{entry.get('arch')} "
            f"'{name}'"
        )
        if errors:
            for error in errors:
                checker.fail(f"{label}: {error}")
        else:
            checker.ok(
                f"{label}: {actual_size:,} bytes, sha256={actual_hash}, "
                f"sizeGate=pass, signature={signature_status}"
            )

    # ---- supporting file structure --------------------------------------
    supporting_errors: List[str] = []
    supporting_records: List[Dict[str, Any]] = []
    supporting = metadata.get("supportingFiles")
    if not isinstance(supporting, list):
        supporting_errors.append("supportingFiles: must be a list")
    else:
        seen_roles: Dict[str, int] = {}
        seen_names: Dict[str, int] = {}
        for index, entry in enumerate(supporting):
            if not isinstance(entry, dict):
                supporting_errors.append(f"supportingFiles[{index}]: must be an object")
                continue
            role = entry.get("role")
            if not isinstance(role, str) or role not in SUPPORTING_ROLES:
                supporting_errors.append(
                    f"supportingFiles[{index}].role: unexpected role {role!r} "
                    f"(allowed: {list(SUPPORTING_ROLES)})"
                )
            elif role in seen_roles:
                supporting_errors.append(
                    f"supportingFiles[{index}].role: duplicate role {role!r} "
                    f"(also at index {seen_roles[role]})"
                )
            else:
                seen_roles[role] = index
            name = entry.get("fileName")
            base_error = validate_basename(name)
            if base_error:
                supporting_errors.append(f"supportingFiles[{index}].fileName: {base_error}")
            elif name in seen_names:
                supporting_errors.append(
                    f"supportingFiles[{index}].fileName: duplicate file name {name!r}"
                )
            elif name in artifact_file_names:
                supporting_errors.append(
                    f"supportingFiles[{index}].fileName: collides with an artifact file name {name!r}"
                )
            else:
                seen_names[name] = index
            size_bytes = entry.get("sizeBytes")
            if type(size_bytes) is not int or size_bytes < 0:
                supporting_errors.append(
                    f"supportingFiles[{index}].sizeBytes: must be a non-negative integer, "
                    f"got {size_bytes!r}"
                )
            digest = entry.get("sha256")
            if not isinstance(digest, str) or not SHA256_RE.match(digest):
                supporting_errors.append(
                    f"supportingFiles[{index}].sha256: must be 64 lowercase hex characters, "
                    f"got {digest!r}"
                )
            supporting_records.append(entry)
        for role in SUPPORTING_ROLES:
            if role not in seen_roles:
                supporting_errors.append(
                    f"supportingFiles: missing required supporting file role {role!r}"
                )
    checker.group(
        supporting_errors,
        "supportingFiles: all 5 required roles present exactly once with valid names and metadata",
    )

    # ---- supporting file content + hashes --------------------------------
    expected_version = version if isinstance(version, str) and version.strip() else None
    source_commit_raw = source.get("commit")
    expected_commit_value = (
        source_commit_raw
        if isinstance(source_commit_raw, str) and source_commit_raw.strip()
        else None
    )
    supporting_file_names = set()
    for entry in supporting_records:
        role = entry.get("role")
        name = entry.get("fileName")
        if not isinstance(role, str) or role not in SUPPORTING_ROLES:
            continue
        if not isinstance(name, str) or validate_basename(name) is not None:
            continue
        supporting_file_names.add(name)
        errors = []
        path = os.path.join(release_dir, name)
        data: Optional[bytes] = None
        if os.path.islink(path):
            errors.append("is a symlink; symlinks are not allowed in the release directory")
        elif not os.path.isfile(path):
            errors.append("file is missing from the release directory")
        else:
            try:
                with open(path, "rb") as handle:
                    data = handle.read()
            except OSError as exc:
                errors.append(f"cannot be read: {exc}")
        actual_size: Optional[int] = None
        actual_hash: Optional[str] = None
        if data is not None:
            actual_size = len(data)
            actual_hash = sha256_bytes(data)
            declared_size = entry.get("sizeBytes")
            if type(declared_size) is int and actual_size != declared_size:
                errors.append(
                    f"size mismatch: metadata says {declared_size:,} bytes, "
                    f"actual file is {actual_size:,} bytes"
                )
            declared_hash = entry.get("sha256")
            if isinstance(declared_hash, str) and actual_hash != declared_hash:
                errors.append(
                    f"sha256 mismatch: metadata says {declared_hash}, actual file is {actual_hash}"
                )
            for content_error in validate_supporting_bytes(
                role,
                data,
                expected_version=expected_version,
                expected_commit=expected_commit_value,
            ):
                errors.append(f"content check failed: {content_error}")
        label = f"supporting file '{name}' (role={role})"
        if errors:
            for error in errors:
                checker.fail(f"{label}: {error}")
        else:
            checker.ok(f"{label}: {actual_size:,} bytes, sha256={actual_hash}")

    # ---- directory listing: exact file set, no extras --------------------
    expected_files = set()
    for name in artifact_file_names | supporting_file_names:
        expected_files.add(name)
    directory_errors: List[str] = []
    actual_files: Dict[str, str] = {}
    try:
        directory_entries = sorted(os.scandir(release_dir), key=lambda item: item.name)
    except OSError as exc:
        directory_entries = []
        directory_errors.append(f"cannot list release directory: {exc}")
    for item in directory_entries:
        full = item.path
        if item.is_symlink():
            directory_errors.append(
                f"unexpected symlink in release directory: {item.name!r}"
            )
            continue
        if item.is_dir(follow_symlinks=False):
            directory_errors.append(
                f"unexpected subdirectory in release directory: {item.name!r}"
            )
            continue
        if not item.is_file(follow_symlinks=False):
            directory_errors.append(
                f"unexpected non-regular entry in release directory: {item.name!r}"
            )
            continue
        if item.name in RESERVED_FILE_NAMES:
            continue
        actual_files[item.name] = full
    for name in sorted(expected_files - set(actual_files)):
        directory_errors.append(f"expected file missing from release directory: {name!r}")
    for name in sorted(set(actual_files) - expected_files):
        directory_errors.append(f"unexpected extra file in release directory: {name!r}")
    checker.group(
        directory_errors,
        f"release directory: exactly {len(expected_files)} expected files present "
        "(no extras, subdirectories, or symlinks)",
    )

    # ---- SHA256SUMS ------------------------------------------------------
    sums_errors: List[str] = []
    sums_path = os.path.join(release_dir, CHECKSUMS_FILE_NAME)
    listed_count = 0
    if os.path.islink(sums_path) or not os.path.isfile(sums_path):
        sums_errors.append(f"{CHECKSUMS_FILE_NAME} not found in release directory")
    else:
        sums_text: Optional[str] = None
        try:
            with open(sums_path, "rb") as handle:
                sums_text = handle.read().decode("utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            sums_errors.append(f"{CHECKSUMS_FILE_NAME} cannot be read as UTF-8: {exc}")
        if sums_text is not None:
            parsed_entries, parse_errors = parse_sha256sums(sums_text)
            listed_count = len(parsed_entries)
            sums_errors.extend(f"{CHECKSUMS_FILE_NAME}: {error}" for error in parse_errors)
            listed = {name: digest for name, digest in parsed_entries}
            actual_set = set(actual_files)
            expected_set = set(expected_files)
            for name in sorted(actual_set - set(listed)):
                sums_errors.append(f"{CHECKSUMS_FILE_NAME}: missing entry for file {name!r}")
            for name in sorted(set(listed) - actual_set):
                sums_errors.append(
                    f"{CHECKSUMS_FILE_NAME}: lists file not present in release directory: {name!r}"
                )
            for name in sorted(expected_set - set(listed)):
                if name not in actual_files:
                    sums_errors.append(
                        f"{CHECKSUMS_FILE_NAME}: missing entry for metadata file {name!r} "
                        "(file is also absent)"
                    )
            for name in sorted(set(listed) - expected_set):
                if name in actual_files:
                    sums_errors.append(
                        f"{CHECKSUMS_FILE_NAME}: entry {name!r} is not declared in "
                        "release-metadata.json"
                    )
            for name in sorted(set(listed) & actual_set):
                try:
                    actual_hash = sha256_file(actual_files[name])
                except OSError as exc:
                    sums_errors.append(
                        f"{CHECKSUMS_FILE_NAME}: cannot hash {name!r}: {exc}"
                    )
                    continue
                if actual_hash != listed[name]:
                    sums_errors.append(
                        f"{CHECKSUMS_FILE_NAME}: hash mismatch for {name!r} "
                        f"(listed {listed[name]}, actual {actual_hash})"
                    )
    # De-duplicate while preserving order.
    sums_errors = list(dict.fromkeys(sums_errors))
    checker.group(
        sums_errors,
        f"{CHECKSUMS_FILE_NAME}: {listed_count} entries, format valid, covers exactly "
        "all non-metadata files with matching hashes",
    )

    # ---- signature / approval / blockers policy --------------------------
    policy_errors = validate_signature_policy(metadata, allow_unsigned)
    if policy_errors:
        for error in policy_errors:
            checker.fail(f"signature/approval: {error}")
    else:
        approval = metadata.get("approval") if isinstance(metadata.get("approval"), dict) else {}
        checker.ok(
            f"signature: status={signature_status}, "
            f"publishReady={str(metadata.get('publishReady')).lower()}, "
            f"approval={approval.get('status')}, "
            f"releaseBlockers={metadata.get('releaseBlockers')} [{mode_label}]"
        )

    return checker.finish(mode_label)


def main(argv: Optional[List[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    release_dir = os.path.abspath(args.release_dir)
    repo_root = (
        os.path.realpath(args.repo_root) if args.repo_root else default_repo_root(__file__)
    )
    return verify_release(
        release_dir,
        repo_root,
        args.allow_unsigned,
        expected_commit=args.expected_commit,
        expected_run_id=args.expected_run_id,
        expected_run_attempt=args.expected_run_attempt,
    )


if __name__ == "__main__":
    raise SystemExit(main())
