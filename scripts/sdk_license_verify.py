#!/usr/bin/env python3
"""Offline Ed25519 license verification skeleton (stage 4, no network).

This module implements the *verification* side only: canonical JSON payload,
Ed25519 signature check (via `cryptography` if installed, otherwise a pure
stdlib fallback that reports unavailable), feature-bit parsing and 30-day
grace period. It never contains, generates or stores a private key.

Usage (offline):
    python3 scripts/sdk_license_verify.py --license license.json --public-key-hex <hex> [--now ISO8601]

Exit codes: 0 valid/grace, 1 invalid/expired/unavailable verifier, 2 args.
"""

from __future__ import annotations

import argparse
import base64
import json
import sys
from datetime import datetime, timedelta, timezone

DEFAULT_GRACE_DAYS = 30
MAX_PAYLOAD_BYTES = 16 * 1024
REQUIRED_FIELDS = ("version", "licensee", "product", "tier", "features", "issued_at", "expires_at")


def canonical_json(payload: dict) -> bytes:
    return json.dumps(payload, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8")


def parse_datetime(value: str) -> datetime:
    if not isinstance(value, str) or not value.endswith("Z"):
        raise ValueError("timestamp must be UTC ISO-8601 ending in Z")
    return datetime.fromisoformat(value[:-1] + "+00:00")


def _verify_ed25519(public_key_hex: str, message: bytes, signature: bytes) -> bool:
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        from cryptography.exceptions import InvalidSignature
    except ImportError:
        raise RuntimeError("cryptography not installed; offline verifier unavailable")
    try:
        key = Ed25519PublicKey.from_public_bytes(bytes.fromhex(public_key_hex))
    except (ValueError, TypeError) as exc:
        raise ValueError("invalid Ed25519 public key") from exc
    try:
        key.verify(signature, message)
    except InvalidSignature:
        return False
    return True


def verify_license(
    document: dict,
    public_key_hex: str,
    now: datetime | None = None,
    expected_product: str = "auronex-sdk",
) -> dict:
    """Return {status, features, reason, grace_days_left}.

    status: "valid" | "grace" | "invalid" | "expired"; never raises on bad input.
    """
    now = now or datetime.now(timezone.utc)
    result = {"status": "invalid", "features": {}, "reason": "", "grace_days_left": 0}
    if not isinstance(document, dict):
        result["reason"] = "license document must be an object"
        return result
    payload = document.get("payload")
    signature_b64 = document.get("signature")
    if not isinstance(payload, dict) or not isinstance(signature_b64, str):
        result["reason"] = "missing payload or signature"
        return result
    if any(field not in payload for field in REQUIRED_FIELDS):
        result["reason"] = "missing required payload fields"
        return result
    if payload.get("product") != expected_product:
        result["reason"] = "product mismatch"
        return result
    features = payload.get("features")
    if not isinstance(features, dict):
        result["reason"] = "features must be an object"
        return result
    raw = canonical_json(payload)
    if len(raw) > MAX_PAYLOAD_BYTES:
        result["reason"] = "payload too large"
        return result
    try:
        signature = base64.b64decode(signature_b64, validate=True)
        ok = _verify_ed25519(public_key_hex, raw, signature)
    except (ValueError, RuntimeError) as exc:
        result["reason"] = str(exc)
        return result
    if not ok:
        result["reason"] = "signature mismatch"
        return result
    try:
        issued = parse_datetime(payload["issued_at"])
        expires = parse_datetime(payload["expires_at"])
    except ValueError as exc:
        result["reason"] = str(exc)
        return result
    if now < issued:
        result["reason"] = "license not yet valid"
        return result
    result["features"] = dict(features)
    if now <= expires:
        result["status"] = "valid"
        return result
    grace_days = int(payload.get("grace_days", DEFAULT_GRACE_DAYS))
    grace_end = expires + timedelta(days=max(0, grace_days))
    if now <= grace_end:
        result["status"] = "grace"
        result["grace_days_left"] = (grace_end - now).days
        return result
    result["status"] = "expired"
    result["features"] = {}
    result["reason"] = "grace period elapsed"
    return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Offline Ed25519 license verification skeleton")
    parser.add_argument("--license", required=True, help="license JSON file")
    parser.add_argument("--public-key-hex", required=True, help="Ed25519 public key (64 hex chars)")
    parser.add_argument("--now", default=None, help="UTC ISO-8601 timestamp for testing")
    parser.add_argument("--product", default="auronex-sdk", help="expected product id")
    args = parser.parse_args(argv)
    try:
        with open(args.license, "r", encoding="utf-8") as handle:
            document = json.load(handle)
        now = parse_datetime(args.now) if args.now else None
    except (OSError, ValueError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2
    verdict = verify_license(document, args.public_key_hex, now, args.product)
    print(json.dumps(verdict, ensure_ascii=False, sort_keys=True))
    return 0 if verdict["status"] in ("valid", "grace") else 1


if __name__ == "__main__":
    raise SystemExit(main())
