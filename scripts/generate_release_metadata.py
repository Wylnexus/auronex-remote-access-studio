#!/usr/bin/env python3
"""Generate the self-contained release-candidate bundle and release-metadata.json.

Usage:
    python3 scripts/generate_release_metadata.py \\
      --artifacts-dir DIR --output-dir DIR \\
      --version 0.1.0 --commit SHA --run-id 123 [--run-attempt 1] \\
      [--ref refs/heads/main] [--event push] [--built-at ISO8601] \\
      [--signature-status unsigned-candidate|signed-notarized] \\
      [--approval-status pending|approved] [--approver NAME] [--approved-at ISO8601] \\
      --test-report PATH --sbom PATH --license-audit PATH \\
      --notices PATH --release-notes PATH \\
      [--unit MB|MiB] [--limit 50] [--repo-root DIR]

What it does (contract section 3.1):
- Verifies package.json == src-tauri/Cargo.toml == src-tauri/tauri.conf.json ==
  --version (exit 1 on mismatch).
- Validates --commit as 7-40 lowercase hexadecimal characters and --run-id /
  --run-attempt as positive integers (argument errors exit 2).
- Recursively scans --artifacts-dir for the five expected release artifacts
  (macOS aarch64 DMG, macOS x86_64 DMG, Windows x86_64 MSI, Linux x86_64 DEB,
  Linux x86_64 RPM); duplicate/missing/unknown entries fail with exit 1.
- Measures actual bytes and SHA-256 of every delivered file and enforces the
  50,000,000-byte hard gate (decimal MB, Q-07 candidate). The configured limit
  may be lowered but never raised above the hard gate.
- Copies the five artifacts and the five required supporting files (SBOM,
  license audit, third-party notices, release notes, test report) into
  --output-dir (which must be absent or empty).
- Validates supporting content: CycloneDX 1.5 SBOM with components, license
  audit blocked == 0, test report allPassed == true and failed == 0, notices
  non-trivial UTF-8 text (> 1000 bytes), release notes non-empty.
- Cross-file bindings: SBOM ``metadata.component.version`` and license audit
  ``version`` (when present) must equal --version; test report ``version`` must
  equal --version and test report ``commit`` must equal --commit.
- Writes release-metadata.json (schemaVersion 1) and SHA256SUMS covering every
  file in --output-dir except release-metadata.json and SHA256SUMS itself
  (sorted by file name, ``<sha256>  <fileName>`` per line).

Exit codes: 0 success; 1 validation/IO/missing/oversize/blocked-gate failure;
2 invalid arguments. Oversize artifacts, blocked licenses and failing test
reports still produce the bundle (for diagnosis) with failing gate fields in
release-metadata.json, then exit 1.

Note: release-metadata.json is intentionally not listed in SHA256SUMS (that
would be circular); verify_release.py validates its schema and the hashes of
every file it references.

Signature / approval state machine (releaseBlockers are fixed):
- ``unsigned-candidate``: ``candidate=true``, ``publishReady=false``,
  approval must be ``pending`` (approver/approvedAt null),
  ``releaseBlockers=[signing-notarization-pending, human-approval-pending]``.
- ``signed-notarized`` + approval ``pending``: ``candidate=false``,
  ``publishReady=true``, ``releaseBlockers=[human-approval-pending]``.
- ``signed-notarized`` + approval ``approved``: ``candidate=false``,
  ``publishReady=true``, non-empty ``--approver`` and ``--approved-at``,
  ``releaseBlockers=[]``.
``--approval-status approved`` is rejected (exit 2) with unsigned-candidate.
"""

from __future__ import annotations

import argparse
import math
import os
import platform
import shutil
import stat
import sys
from typing import Any, Dict, List, Optional, Tuple

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from release_common import (  # noqa: E402
    CHECKSUMS_FILE_NAME,
    DEFAULT_LIMIT,
    DEFAULT_UNIT,
    DEFAULT_VERSION,
    EXPECTED_ARTIFACTS,
    HARD_LIMIT_BYTES,
    METADATA_FILE_NAME,
    PRODUCT,
    SCHEMA_VERSION,
    SIGNATURE_SIGNED,
    SIGNATURE_STATUSES,
    SIGNATURE_UNSIGNED,
    SUPPORTING_ROLE_FILES,
    SUPPORTING_ROLES,
    UNIT_MULTIPLIERS,
    WORKFLOW_NAME,
    build_approval,
    build_release_blockers,
    build_sha256sums,
    build_signature,
    check_version_consistency,
    classify_artifact_name,
    clean_number,
    default_repo_root,
    dump_json,
    license_audit_binding_errors,
    license_audit_gate_errors,
    limit_bytes,
    normalize_iso8601,
    now_iso,
    package_kind,
    parse_license_audit,
    parse_sbom,
    parse_test_report,
    sbom_binding_errors,
    sha256_file,
    source_date_epoch_iso,
    test_report_binding_errors,
    test_report_gate_errors,
    validate_commit_sha,
    validate_notices_bytes,
    validate_release_notes_bytes,
)

SUPPORTING_FLAGS = {
    "sbom": "--sbom",
    "license-audit": "--license-audit",
    "third-party-notices": "--notices",
    "release-notes": "--release-notes",
    "test-report": "--test-report",
}


def _positive_float(value: str) -> float:
    try:
        parsed = float(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError(f"not a number: {value!r}") from exc
    if not math.isfinite(parsed) or parsed <= 0:
        raise argparse.ArgumentTypeError("must be a positive finite number")
    return parsed


def _positive_int(value: str) -> int:
    try:
        parsed = int(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError(f"not an integer: {value!r}") from exc
    if parsed < 1:
        raise argparse.ArgumentTypeError("must be >= 1")
    return parsed


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Generate release-metadata.json + SHA256SUMS for a release candidate bundle.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--artifacts-dir", required=True, help="directory containing the 5 build artifacts (searched recursively)")
    parser.add_argument("--output-dir", required=True, help="directory to populate (must be absent or empty)")
    parser.add_argument("--version", default=DEFAULT_VERSION, help=f"release version (default: {DEFAULT_VERSION})")
    parser.add_argument(
        "--commit",
        required=True,
        help="source commit SHA the artifacts were built from (7-40 lowercase hex characters)",
    )
    parser.add_argument("--run-id", type=_positive_int, required=True, help="positive CI run id")
    parser.add_argument(
        "--run-attempt", type=_positive_int, default=1, help="positive CI run attempt (default: 1)"
    )
    parser.add_argument("--ref", default="unknown", help="source git ref (default: unknown)")
    parser.add_argument("--event", default="manual", help="triggering event (default: manual)")
    parser.add_argument("--built-at", default=None, help="artifact build timestamp (ISO-8601; default: SOURCE_DATE_EPOCH or now)")
    parser.add_argument(
        "--signature-status",
        choices=list(SIGNATURE_STATUSES),
        default="unsigned-candidate",
        help="signature state of the artifacts (default: unsigned-candidate)",
    )
    parser.add_argument(
        "--approval-status",
        choices=["pending", "approved"],
        default="pending",
        help="human approval state recorded in metadata (default: pending)",
    )
    parser.add_argument("--approver", default=None, help="approver name (required with --approval-status approved)")
    parser.add_argument("--approved-at", default=None, help="approval timestamp ISO-8601 (default: generatedAt when approved)")
    for role in SUPPORTING_ROLES:
        parser.add_argument(
            SUPPORTING_FLAGS[role],
            dest=role.replace("-", "_") + "_path",
            default=None,
            help=f"path to the {role} supporting file (required)",
        )
    parser.add_argument("--unit", choices=list(UNIT_MULTIPLIERS), default=DEFAULT_UNIT, help=f"size unit (default: {DEFAULT_UNIT})")
    parser.add_argument("--limit", type=_positive_float, default=float(DEFAULT_LIMIT), help=f"size limit in --unit (default: {DEFAULT_LIMIT})")
    parser.add_argument("--repo-root", default=None, help="repository root containing version files (default: derived from script location)")
    return parser


def scan_artifacts(artifacts_dir: str) -> Tuple[List[Dict[str, Any]], List[str]]:
    """Recursively scan artifacts_dir and map files to the 5 expected artifacts.

    Returns ``(records_sorted, errors)``. Each record has keys ``key``
    (kind, platform, arch), ``path``, ``fileName`` and ``relPath``.
    """
    errors: List[str] = []
    found: List[Dict[str, Any]] = []
    if not os.path.isdir(artifacts_dir):
        return [], [f"artifacts directory not found or not a directory: {artifacts_dir}"]

    for dirpath, dirnames, filenames in os.walk(artifacts_dir, followlinks=False):
        dirnames.sort()
        filenames.sort()
        for dirname in dirnames:
            full_dir = os.path.join(dirpath, dirname)
            if os.path.islink(full_dir):
                rel = os.path.relpath(full_dir, artifacts_dir)
                errors.append(f"symlinked directory not allowed in artifacts directory: {rel}")
        for filename in filenames:
            full = os.path.join(dirpath, filename)
            rel = os.path.relpath(full, artifacts_dir)
            if os.path.islink(full):
                errors.append(f"symlink not allowed: {rel}")
                continue
            try:
                file_stat = os.stat(full)
            except OSError as exc:
                errors.append(f"cannot stat {rel}: {exc}")
                continue
            if not stat.S_ISREG(file_stat.st_mode):
                errors.append(f"not a regular file: {rel}")
                continue
            if package_kind(filename) is None:
                errors.append(
                    f"unsupported/extra file in artifacts directory "
                    f"(expected .dmg/.msi/.deb/.rpm): {rel}"
                )
                continue
            key, classify_error = classify_artifact_name(filename)
            if classify_error or key is None:
                errors.append(f"{rel}: {classify_error}")
                continue
            found.append({"key": key, "path": full, "fileName": filename, "relPath": rel})

    by_key: Dict[Tuple[str, str, str], List[Dict[str, Any]]] = {}
    seen_basenames: Dict[str, List[str]] = {}
    for item in found:
        by_key.setdefault(item["key"], []).append(item)
        seen_basenames.setdefault(item["fileName"], []).append(item["relPath"])

    for key in sorted(by_key):
        items = by_key[key]
        if len(items) > 1:
            names = ", ".join(sorted(item["fileName"] for item in items))
            errors.append(
                f"duplicate artifact for {key[0]}/{key[1]}/{key[2]} (duplicate architecture or package): {names}"
            )
    for key in EXPECTED_ARTIFACTS:
        if key not in by_key:
            errors.append(f"missing expected artifact: {key[0]}/{key[1]}/{key[2]}")
    for name, rels in sorted(seen_basenames.items()):
        if len(rels) > 1:
            errors.append(f"duplicate artifact basename {name!r}: {', '.join(sorted(rels))}")

    if errors:
        return [], errors

    records = [by_key[key][0] for key in EXPECTED_ARTIFACTS]
    # Fixed deterministic ordering: platform, arch, kind.
    records.sort(key=lambda record: (record["key"][1], record["key"][2], record["key"][0]))
    return records, []


def _read_supporting_file(role: str, path: str) -> Tuple[Optional[bytes], Optional[str]]:
    label = f"{role} ({SUPPORTING_FLAGS[role]} {path})"
    if os.path.islink(path):
        return None, f"{label}: symlinks are not accepted as supporting files"
    if not os.path.isfile(path):
        return None, f"{label}: file not found"
    try:
        with open(path, "rb") as handle:
            return handle.read(), None
    except OSError as exc:
        return None, f"{label}: cannot read file: {exc}"


def main(argv: Optional[List[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    # ---- argument validation (exit 2) -----------------------------------
    try:
        limit_value = float(args.limit)
        limit_b = limit_bytes(limit_value, args.unit)
    except ValueError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2
    if limit_b > HARD_LIMIT_BYTES:
        print(
            f"ERROR: size limit {clean_number(limit_value)} {args.unit} = {limit_b:,} bytes "
            f"exceeds the hard 50 MB gate ({HARD_LIMIT_BYTES:,} bytes); the limit may only be lowered",
            file=sys.stderr,
        )
        return 2

    commit = (args.commit or "").strip()
    commit_error = validate_commit_sha(commit)
    if commit_error:
        print(f"ERROR: --commit {commit_error}", file=sys.stderr)
        return 2
    ref = (args.ref or "").strip()
    if not ref:
        print("ERROR: --ref must not be empty", file=sys.stderr)
        return 2
    event = (args.event or "").strip()
    if not event:
        print("ERROR: --event must not be empty", file=sys.stderr)
        return 2
    if not str(args.version).strip():
        print("ERROR: --version must not be empty", file=sys.stderr)
        return 2

    source_epoch_iso = source_date_epoch_iso()
    if args.built_at is not None:
        built_at = normalize_iso8601(args.built_at)
        if built_at is None:
            print(f"ERROR: --built-at is not a valid ISO-8601 timestamp: {args.built_at!r}", file=sys.stderr)
            return 2
    else:
        built_at = source_epoch_iso or now_iso()

    generated_at = source_epoch_iso or now_iso()

    approver: Optional[str] = None
    approved_at: Optional[str] = None
    if args.approval_status == "approved":
        if args.signature_status != SIGNATURE_SIGNED:
            print(
                "ERROR: --approval-status approved requires --signature-status signed-notarized; "
                "unsigned-candidate must remain approval pending",
                file=sys.stderr,
            )
            return 2
        approver = (args.approver or "").strip()
        if not approver:
            print("ERROR: --approval-status approved requires a non-empty --approver", file=sys.stderr)
            return 2
        if args.approved_at is not None:
            approved_at = normalize_iso8601(args.approved_at)
            if approved_at is None:
                print(
                    f"ERROR: --approved-at is not a valid ISO-8601 timestamp: {args.approved_at!r}",
                    file=sys.stderr,
                )
                return 2
        else:
            approved_at = generated_at
    else:
        if args.approver not in (None, "") or args.approved_at not in (None, ""):
            print(
                "ERROR: --approver/--approved-at require --approval-status approved",
                file=sys.stderr,
            )
            return 2

    repo_root = os.path.realpath(args.repo_root) if args.repo_root else default_repo_root(__file__)

    # ---- version consistency --------------------------------------------
    consistent, versions, version_errors = check_version_consistency(repo_root, args.version)
    if not consistent:
        print("ERROR: version consistency check failed:", file=sys.stderr)
        for error in version_errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    # ---- artifacts ------------------------------------------------------
    records, artifact_errors = scan_artifacts(args.artifacts_dir)
    if artifact_errors:
        print("ERROR: artifact scan failed:", file=sys.stderr)
        for error in artifact_errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    # ---- supporting files (structural validation first, fail fast) ------
    missing_flags = [
        SUPPORTING_FLAGS[role]
        for role in SUPPORTING_ROLES
        if not getattr(args, role.replace("-", "_") + "_path")
    ]
    if missing_flags:
        print(
            "ERROR: missing required supporting file option(s): " + ", ".join(missing_flags),
            file=sys.stderr,
        )
        return 1

    supporting_data: Dict[str, bytes] = {}
    supporting_errors: List[str] = []
    for role in SUPPORTING_ROLES:
        path = getattr(args, role.replace("-", "_") + "_path")
        data, error = _read_supporting_file(role, path)
        if error or data is None:
            supporting_errors.append(error or f"{role}: empty file")
        else:
            supporting_data[role] = data
    if supporting_errors:
        print("ERROR: supporting files missing or unreadable:", file=sys.stderr)
        for error in supporting_errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    structural_errors: List[str] = []
    gate_failures: List[Tuple[str, str]] = []  # (label, message)

    sbom_obj, sbom_errors = parse_sbom(supporting_data["sbom"])
    structural_errors.extend(f"sbom: {error}" for error in sbom_errors)
    if not sbom_errors:
        structural_errors.extend(
            f"sbom: {error}" for error in sbom_binding_errors(sbom_obj, args.version)
        )

    audit_obj, blocked, audit_errors = parse_license_audit(supporting_data["license-audit"])
    structural_errors.extend(f"license-audit: {error}" for error in audit_errors)
    if not audit_errors:
        for error in license_audit_gate_errors(audit_obj, blocked):
            gate_failures.append(("license-audit", error))
        structural_errors.extend(
            f"license-audit: {error}"
            for error in license_audit_binding_errors(audit_obj, args.version)
        )

    report_obj, all_passed, report_errors = parse_test_report(supporting_data["test-report"])
    structural_errors.extend(f"test-report: {error}" for error in report_errors)
    if not report_errors:
        structural_errors.extend(
            f"test-report: {error}"
            for error in test_report_binding_errors(report_obj, args.version, commit)
        )
        for error in test_report_gate_errors(report_obj, all_passed):
            gate_failures.append(("test-report", error))

    structural_errors.extend(
        f"third-party-notices: {error}"
        for error in validate_notices_bytes(supporting_data["third-party-notices"])
    )
    structural_errors.extend(
        f"release-notes: {error}"
        for error in validate_release_notes_bytes(supporting_data["release-notes"])
    )
    if structural_errors:
        print("ERROR: supporting file validation failed:", file=sys.stderr)
        for error in structural_errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    assert blocked is not None and all_passed is not None  # guaranteed by empty structural errors

    # ---- output directory validation ------------------------------------
    out_abs = os.path.abspath(args.output_dir)
    art_abs = os.path.abspath(args.artifacts_dir)
    out_real = os.path.realpath(out_abs)
    art_real = os.path.realpath(art_abs)
    if out_real == art_real or out_real.startswith(art_real + os.sep):
        print(
            "ERROR: --output-dir must not be the artifacts directory or inside it",
            file=sys.stderr,
        )
        return 1
    if os.path.lexists(out_abs):
        if os.path.islink(out_abs) or not os.path.isdir(out_abs):
            print("ERROR: --output-dir exists and is not a directory", file=sys.stderr)
            return 1
        existing = sorted(os.listdir(out_abs))
        if existing:
            shown = ", ".join(existing[:5]) + (" ..." if len(existing) > 5 else "")
            print(
                f"ERROR: --output-dir must be absent or empty; found {len(existing)} existing "
                f"entry/entries: {shown}",
                file=sys.stderr,
            )
            return 1

    artifact_names = [record["fileName"] for record in records]
    supporting_names = [SUPPORTING_ROLE_FILES[role] for role in SUPPORTING_ROLES]
    planned_names = artifact_names + supporting_names + [METADATA_FILE_NAME, CHECKSUMS_FILE_NAME]
    duplicates = sorted({name for name in planned_names if planned_names.count(name) > 1})
    if duplicates:
        print(
            "ERROR: output file name collision: " + ", ".join(duplicates),
            file=sys.stderr,
        )
        return 1

    # ---- copy artifacts + supporting files, measure delivered bytes -----
    try:
        os.makedirs(out_abs, exist_ok=True)
    except OSError as exc:
        print(f"ERROR: cannot create output directory {out_abs}: {exc}", file=sys.stderr)
        return 1

    artifact_records: List[Dict[str, Any]] = []
    size_gate_failures: List[str] = []
    total_artifact_bytes = 0
    for record in records:
        kind, platform_name, arch = record["key"]
        destination = os.path.join(out_abs, record["fileName"])
        try:
            shutil.copyfile(record["path"], destination)
            size_bytes = os.path.getsize(destination)
            digest = sha256_file(destination)
        except OSError as exc:
            print(
                f"ERROR: failed to copy artifact {record['relPath']} to {destination}: {exc}",
                file=sys.stderr,
            )
            return 1
        gate = "pass" if size_bytes <= limit_b and size_bytes <= HARD_LIMIT_BYTES else "fail"
        if gate == "fail":
            size_gate_failures.append(
                f"artifact {record['fileName']!r} is {size_bytes:,} bytes; "
                f"allowed limit is {limit_b:,} bytes"
            )
        artifact_records.append(
            {
                "fileName": record["fileName"],
                "kind": kind,
                "platform": platform_name,
                "arch": arch,
                "sizeBytes": size_bytes,
                "sha256": digest,
                "sizeGate": gate,
                "signatureStatus": args.signature_status,
            }
        )
        total_artifact_bytes += size_bytes

    supporting_records: List[Dict[str, Any]] = []
    for role in sorted(SUPPORTING_ROLES):
        file_name = SUPPORTING_ROLE_FILES[role]
        destination = os.path.join(out_abs, file_name)
        data = supporting_data[role]
        try:
            with open(destination, "wb") as handle:
                handle.write(data)
            size_bytes = os.path.getsize(destination)
            digest = sha256_file(destination)
        except OSError as exc:
            print(
                f"ERROR: failed to write supporting file {file_name}: {exc}",
                file=sys.stderr,
            )
            return 1
        supporting_records.append(
            {
                "fileName": file_name,
                "role": role,
                "sizeBytes": size_bytes,
                "sha256": digest,
            }
        )

    # ---- assemble metadata ----------------------------------------------
    signature = build_signature(args.signature_status)
    approval = build_approval(
        args.approval_status,
        approver=approver if args.approval_status == "approved" else None,
        approved_at=approved_at if args.approval_status == "approved" else None,
    )
    blockers = build_release_blockers(args.signature_status, args.approval_status)
    candidate = args.signature_status == SIGNATURE_UNSIGNED
    size_gate = (
        "fail"
        if size_gate_failures or any(item["sizeGate"] != "pass" for item in artifact_records)
        else "pass"
    )
    metadata: Dict[str, Any] = {
        "schemaVersion": SCHEMA_VERSION,
        "candidate": candidate,
        "product": PRODUCT,
        "version": args.version,
        "source": {
            "commit": commit,
            "ref": ref,
            "runId": args.run_id,
            "runAttempt": args.run_attempt,
            "event": event,
            "workflow": WORKFLOW_NAME,
        },
        "builtAt": built_at,
        "generatedAt": generated_at,
        "buildEnvironment": {
            "os": platform.system().lower(),
            "runner": "github-actions" if os.environ.get("GITHUB_ACTIONS") == "true" else "local",
            "unit": args.unit,
        },
        "sizeLimit": {
            "unit": args.unit,
            "limit": clean_number(limit_value),
            "limitBytes": limit_b,
        },
        "signature": signature,
        "approval": approval,
        "artifacts": artifact_records,
        "supportingFiles": supporting_records,
        "checks": {
            "artifactCount": len(artifact_records),
            "expectedArtifactCount": len(EXPECTED_ARTIFACTS),
            "sizeGate": size_gate,
            "allArtifactsPresent": True,
            "allSupportingFilesPresent": True,
            "versionConsistent": True,
            "testReportAllPassed": bool(all_passed),
            "licenseAuditBlocked": int(blocked),
        },
        "publishReady": signature["publishReady"],
        "releaseBlockers": blockers,
    }

    metadata_path = os.path.join(out_abs, METADATA_FILE_NAME)
    sums_path = os.path.join(out_abs, CHECKSUMS_FILE_NAME)
    try:
        with open(metadata_path, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(dump_json(metadata))
        sums_entries = [(item["fileName"], item["sha256"]) for item in artifact_records]
        sums_entries += [(item["fileName"], item["sha256"]) for item in supporting_records]
        with open(sums_path, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(build_sha256sums(sums_entries))
    except OSError as exc:
        print(f"ERROR: failed to write metadata/checksums: {exc}", file=sys.stderr)
        return 1

    # Final sanity: the output directory contains exactly the planned files.
    actual_names = set(os.listdir(out_abs))
    planned_set = set(planned_names)
    if actual_names != planned_set:
        missing = sorted(planned_set - actual_names)
        extra = sorted(actual_names - planned_set)
        print(
            f"ERROR: output directory contents mismatch (missing={missing}, extra={extra})",
            file=sys.stderr,
        )
        return 1

    # ---- summary ---------------------------------------------------------
    print(f"Release metadata: {metadata_path}")
    print(
        f"Version: {args.version}  commit: {commit}  run: {args.run_id}.{args.run_attempt}  "
        f"ref: {ref}  event: {event}"
    )
    print(
        f"Signature: {signature['status']} candidate={str(candidate).lower()} "
        f"(signed={str(signature['signed']).lower()}, "
        f"notarized={str(signature['notarized']).lower()}, "
        f"publishReady={str(signature['publishReady']).lower()})"
    )
    print(
        f"Approval: {approval['status']}"
        + (f" (approver={approval['approver']}, approvedAt={approval['approvedAt']})" if approval["approver"] else "")
    )
    print(
        f"Size limit: {clean_number(limit_value)} {args.unit} = {limit_b:,} bytes "
        f"(hard gate {HARD_LIMIT_BYTES:,} bytes)"
    )
    print("Artifacts:")
    for item in artifact_records:
        status = "PASS" if item["sizeGate"] == "pass" else "FAIL"
        print(
            f"  [{status}] {item['kind']:3s} {item['platform']}/{item['arch']} "
            f"{item['fileName']}: {item['sizeBytes']:,} bytes "
            f"sha256={item['sha256']} sizeGate={item['sizeGate']}"
        )
    print(f"  Total artifact bytes: {total_artifact_bytes:,}")
    print("Supporting files:")
    for item in supporting_records:
        print(
            f"  [OK] {item['role']}: {item['fileName']} "
            f"({item['sizeBytes']:,} bytes, sha256={item['sha256']})"
        )
    print(f"SHA256SUMS: {len(sums_entries)} entries -> {sums_path}")
    print(
        f"Checks: artifacts={len(artifact_records)}/{len(EXPECTED_ARTIFACTS)}, "
        f"sizeGate={size_gate}, testReportAllPassed={str(bool(all_passed)).lower()}, "
        f"licenseAuditBlocked={blocked}, versionConsistent=true"
    )

    failed = False
    for message in size_gate_failures:
        print(f"[FAIL] size gate: {message}", file=sys.stderr)
        failed = True
    for label, message in gate_failures:
        print(f"[FAIL] {label}: {message}", file=sys.stderr)
        failed = True
    if failed:
        print(
            "RESULT: FAIL — release candidate is not publishable; "
            "metadata written for diagnosis",
            file=sys.stderr,
        )
        return 1
    print("RESULT: PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
