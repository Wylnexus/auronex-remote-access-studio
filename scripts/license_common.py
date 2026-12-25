#!/usr/bin/env python3
"""Shared offline helpers for the stage 10 release-license scripts.

Used by ``generate_sbom.py``, ``check_licenses.py`` and ``generate_notices.py``.
Only the Python standard library is imported here, so offline generation,
``--check`` drift detection and CI never need PyYAML or network access.

Cache layout under ``scripts/data/`` (deterministic JSON, keys sorted, no local
absolute paths):

  locks.json            lockfile SHA-256 + counts recorded at refresh time
  cargo-inventory.json  {name@version: {name, version, license, repository,
                                          homepage, checksum, source}}
  npm-inventory.json    {name@version: {name, version, license, repository,
                                          integrity, scope}}
  license-texts.json    {schemaVersion, texts, components, gaps}
"""

from __future__ import annotations

import base64
import binascii
import hashlib
import json
import os
import re
import tempfile
import urllib.parse
import uuid
from dataclasses import dataclass
from pathlib import Path

import license_policy
from license_policy import (
    POLICY_VERSION,
    evaluate_inventory,
    evaluate_license,
    normalize_license_id,
    parse_expression,
)

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent

DEFAULT_VERSION = "0.1.0"
CARGO_LOCK_REL = "src-tauri/Cargo.lock"
PNPM_LOCK_REL = "pnpm-lock.yaml"
DEFAULT_DATA_DIR_REL = "scripts/data"
DEFAULT_NOTICES_REL = "THIRD-PARTY-NOTICES.md"
DEFAULT_CARGO_LOCK_REL = CARGO_LOCK_REL
DEFAULT_PNPM_LOCK_REL = PNPM_LOCK_REL

APPLICATION_NAME = "Auronex Remote Access Studio"
APPLICATION_PURL_NAME = "auronex-remote-access-studio"
TOOL_VENDOR = "Auronex"
TOOL_NAME = "auronex-release-scripts"
TOOL_VERSION = "0.1.0"

CRATES_SOURCE = "crates.io"
CARGO_REGISTRY_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
CARGO_LOCKFILE_REL = "src-tauri/Cargo.lock"

ENTRY_FIELDS_CARGO = ("name", "version", "license", "repository", "homepage", "checksum", "source")
ENTRY_FIELDS_NPM = ("name", "version", "license", "repository", "integrity", "scope")

HASH_ALGORITHMS = {"sha512": "SHA-512", "sha384": "SHA-384", "sha256": "SHA-256", "sha1": "SHA-1"}

SCOPE_NOTE_CARGO = (
    "Cargo.lock does not distinguish dev/build scope; all Rust packages are marked "
    "runtime and the set includes build-time dependencies"
)


class CacheError(RuntimeError):
    """Raised when offline caches are missing, malformed or out of date."""


class InputError(RuntimeError):
    """Raised for invalid user input (bad arguments / unreadable files)."""


@dataclass
class CacheData:
    cargo_inventory: dict
    npm_inventory: dict
    locks: dict
    cargo_external_count: int
    cargo_external_keys: list
    cargo_package_count: int
    npm_count: int


# ---------------------------------------------------------------------------
# Low level helpers
# ---------------------------------------------------------------------------


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def canonical_json(obj) -> str:
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def json_text(obj, sort_keys: bool = False) -> str:
    return json.dumps(obj, ensure_ascii=False, sort_keys=sort_keys, indent=2) + "\n"


def atomic_write_text(path: Path, text: str) -> None:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=path.name + ".", suffix=".tmp", dir=str(path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text)
        os.chmod(tmp_name, 0o644)
        os.replace(tmp_name, path)
    except BaseException:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise


def write_json(path: Path, obj, sort_keys: bool = False) -> None:
    atomic_write_text(path, json_text(obj, sort_keys=sort_keys))


def read_json(path: Path, what: str):
    path = Path(path)
    if not path.is_file():
        raise InputError(f"{what} 不存在: {path}")
    try:
        with open(path, "r", encoding="utf-8") as handle:
            return json.load(handle)
    except (OSError, ValueError) as exc:
        raise InputError(f"{what} 无法读取或不是合法 JSON: {path}: {exc}") from exc


def relative_display(path: Path, root: Path | None = None) -> str:
    path = Path(path)
    root = Path(root) if root is not None else REPO_ROOT
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except (ValueError, OSError):
        return str(path)


def normalize_repository(value) -> str | None:
    """Normalize an upstream repository declaration to a clean https URL."""
    if isinstance(value, dict):
        value = value.get("url")
    if not isinstance(value, str):
        return None
    url = value.strip()
    if not url:
        return None
    if url.startswith("git+"):
        url = url[4:]
    if url.startswith("git://"):
        url = "https://" + url[len("git://"):]
    elif url.startswith("ssh://git@"):
        url = "https://" + url[len("ssh://git@"):]
    elif url.startswith("git@github.com:"):
        url = "https://github.com/" + url[len("git@github.com:"):]
    elif url.startswith("github:"):
        url = "https://github.com/" + url[len("github:"):]
    elif url.startswith("gitlab:"):
        url = "https://gitlab.com/" + url[len("gitlab:"):]
    elif url.startswith("bitbucket:"):
        url = "https://bitbucket.org/" + url[len("bitbucket:"):]
    if url.endswith(".git"):
        url = url[:-4]
    url = url.rstrip("/")
    if not url:
        return None
    if not (url.startswith("https://") or url.startswith("http://")):
        # Do not leak local paths or non-web schemes into generated artifacts.
        return None
    return url


def normalize_homepage(value) -> str | None:
    if not isinstance(value, str):
        return None
    url = value.strip().rstrip("/")
    if not url:
        return None
    if url.startswith("http://") or url.startswith("https://"):
        return url
    return None


def normalize_license_value(value) -> str | None:
    """Normalize npm/crates license metadata to a single expression string."""
    if value is None:
        return None
    if isinstance(value, str):
        stripped = value.strip()
        return stripped or None
    if isinstance(value, dict):
        for key in ("type", "name", "id"):
            nested = value.get(key)
            if isinstance(nested, str) and nested.strip():
                return nested.strip()
        return None
    if isinstance(value, list):
        parts = []
        for item in value:
            nested = normalize_license_value(item)
            if nested:
                parts.append(nested)
        return " OR ".join(parts) if parts else None
    return None


# ---------------------------------------------------------------------------
# Cargo.lock parsing (stdlib only)
# ---------------------------------------------------------------------------

_PACKAGE_HEADER_RE = re.compile(r"^\[\[package\]\]\s*$", re.M)


def _toml_string(block: str, field: str) -> str | None:
    match = re.search(r'^%s[ \t]*=[ \t]*"((?:[^"\\]|\\.)*)"' % re.escape(field), block, re.M)
    if not match:
        return None
    raw = match.group(1)
    try:
        return json.loads('"' + raw + '"')
    except ValueError:
        return raw


def parse_cargo_lock(path: Path) -> list[dict]:
    path = Path(path)
    if not path.is_file():
        raise CacheError(f"Cargo.lock 不存在: {path}")
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise CacheError(f"无法读取 Cargo.lock: {exc}") from exc
    blocks = _PACKAGE_HEADER_RE.split(text)[1:]
    packages: list[dict] = []
    seen: set[str] = set()
    for block in blocks:
        name = _toml_string(block, "name")
        version = _toml_string(block, "version")
        if not name or not version:
            raise CacheError("Cargo.lock 中存在缺少 name/version 的 [[package]] 条目")
        key = f"{name}@{version}"
        if key in seen:
            raise CacheError(f"Cargo.lock 中存在重复包: {key}")
        seen.add(key)
        packages.append(
            {
                "name": name,
                "version": version,
                "source": _toml_string(block, "source"),
                "checksum": _toml_string(block, "checksum"),
            }
        )
    if not packages:
        raise CacheError("Cargo.lock 中未找到任何 [[package]] 条目")
    return packages


def external_cargo_packages(packages: list[dict]) -> list[dict]:
    return [pkg for pkg in packages if pkg.get("source")]


# ---------------------------------------------------------------------------
# Cache loading and validation
# ---------------------------------------------------------------------------


def _require_dict(value, what: str) -> dict:
    if not isinstance(value, dict):
        raise CacheError(f"{what} 格式错误（应为 JSON 对象）")
    return value


def _refresh_hint() -> str:
    return "请运行 python3 scripts/generate_sbom.py --refresh 刷新缓存后重试"


def load_cache(repo_root: Path, data_dir: Path) -> CacheData:
    """Load and validate caches against the lockfiles.

    Raises CacheError with an actionable message when a cache file is missing,
    malformed, or when the lockfiles drifted from the cached SHA-256 values.
    """
    repo_root = Path(repo_root)
    data_dir = Path(data_dir)

    locks_path = data_dir / "locks.json"
    cargo_inv_path = data_dir / "cargo-inventory.json"
    npm_inv_path = data_dir / "npm-inventory.json"
    for path, label in (
        (locks_path, "locks.json"),
        (cargo_inv_path, "cargo-inventory.json"),
        (npm_inv_path, "npm-inventory.json"),
    ):
        if not path.is_file():
            raise CacheError(f"缓存缺失: {relative_display(path, repo_root)}；{_refresh_hint()}")

    try:
        locks = json.loads(locks_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise CacheError(f"locks.json 无法读取或不是合法 JSON: {exc}") from exc
    locks = _require_dict(locks, "locks.json")
    if locks.get("schemaVersion") != 1:
        raise CacheError(f"locks.json schemaVersion 不受支持: {locks.get('schemaVersion')!r}；{_refresh_hint()}")
    cargo_meta = _require_dict(locks.get("cargo"), "locks.json cargo")
    npm_meta = _require_dict(locks.get("npm"), "locks.json npm")

    cargo_lock_path = repo_root / CARGO_LOCK_REL
    pnpm_lock_path = repo_root / PNPM_LOCK_REL
    if not cargo_lock_path.is_file():
        raise CacheError(f"锁文件缺失: {CARGO_LOCK_REL}")
    if not pnpm_lock_path.is_file():
        raise CacheError(f"锁文件缺失: {PNPM_LOCK_REL}")

    cargo_sha = sha256_file(cargo_lock_path)
    pnpm_sha = sha256_file(pnpm_lock_path)
    if cargo_meta.get("lockSha256") != cargo_sha:
        raise CacheError(
            f"{CARGO_LOCK_REL} 与缓存记录的 lockSha256 不一致（锁文件已变更）；{_refresh_hint()}"
        )
    if npm_meta.get("lockSha256") != pnpm_sha:
        raise CacheError(
            f"{PNPM_LOCK_REL} 与缓存记录的 lockSha256 不一致（锁文件已变更）；{_refresh_hint()}"
        )

    packages = parse_cargo_lock(cargo_lock_path)
    external = external_cargo_packages(packages)
    external_keys = [f"{pkg['name']}@{pkg['version']}" for pkg in external]
    for pkg in external:
        if pkg["source"] != CARGO_REGISTRY_SOURCE:
            raise CacheError(
                f"不支持的 Cargo 依赖来源: {pkg['name']}@{pkg['version']} ({pkg['source']})；"
                "当前仅支持 crates.io 注册表依赖"
            )
    if cargo_meta.get("packageCount") != len(packages):
        raise CacheError(
            f"Cargo.lock 包数 ({len(packages)}) 与缓存记录 ({cargo_meta.get('packageCount')}) 不一致；{_refresh_hint()}"
        )
    if cargo_meta.get("externalCount") != len(external):
        raise CacheError(
            f"Cargo.lock 外部包数 ({len(external)}) 与缓存记录 ({cargo_meta.get('externalCount')}) 不一致；{_refresh_hint()}"
        )

    try:
        cargo_inventory = json.loads(cargo_inv_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise CacheError(f"cargo-inventory.json 无法读取或不是合法 JSON: {exc}") from exc
    cargo_inventory = _require_dict(cargo_inventory, "cargo-inventory.json")
    if set(cargo_inventory) != set(external_keys):
        missing = sorted(set(external_keys) - set(cargo_inventory))[:5]
        extra = sorted(set(cargo_inventory) - set(external_keys))[:5]
        raise CacheError(
            f"cargo-inventory.json 与 Cargo.lock 外部包集合不一致（缺失示例 {missing}，多余示例 {extra}）；{_refresh_hint()}"
        )
    external_by_key = {f"{pkg['name']}@{pkg['version']}": pkg for pkg in external}
    for key, entry in cargo_inventory.items():
        entry = _require_dict(entry, f"cargo-inventory[{key}]")
        if set(entry) != set(ENTRY_FIELDS_CARGO):
            raise CacheError(f"cargo-inventory[{key}] 字段不符合约定: {sorted(entry)}；{_refresh_hint()}")
        pkg = external_by_key[key]
        if entry["name"] != pkg["name"] or entry["version"] != pkg["version"]:
            raise CacheError(f"cargo-inventory[{key}] name/version 与 Cargo.lock 不一致；{_refresh_hint()}")
        if entry["checksum"] != pkg["checksum"]:
            raise CacheError(f"cargo-inventory[{key}] checksum 与 Cargo.lock 不一致；{_refresh_hint()}")
        if entry["source"] != CRATES_SOURCE:
            raise CacheError(f"cargo-inventory[{key}] source 应为 {CRATES_SOURCE!r}；{_refresh_hint()}")
        if entry["license"] is not None and not isinstance(entry["license"], str):
            raise CacheError(f"cargo-inventory[{key}] license 应为字符串或 null；{_refresh_hint()}")
        for field in ("repository", "homepage"):
            if entry[field] is not None and not isinstance(entry[field], str):
                raise CacheError(f"cargo-inventory[{key}] {field} 应为字符串或 null；{_refresh_hint()}")
            if isinstance(entry[field], str) and (
                entry[field].startswith("/") or entry[field].startswith("file:") or "\\" in entry[field]
            ):
                raise CacheError(f"cargo-inventory[{key}] {field} 含可疑本地路径；{_refresh_hint()}")

    try:
        npm_inventory = json.loads(npm_inv_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise CacheError(f"npm-inventory.json 无法读取或不是合法 JSON: {exc}") from exc
    npm_inventory = _require_dict(npm_inventory, "npm-inventory.json")
    npm_count = len(npm_inventory)
    if npm_meta.get("packageCount") != npm_count:
        raise CacheError(
            f"npm-inventory.json 包数 ({npm_count}) 与缓存记录 ({npm_meta.get('packageCount')}) 不一致；{_refresh_hint()}"
        )
    for key, entry in npm_inventory.items():
        entry = _require_dict(entry, f"npm-inventory[{key}]")
        if set(entry) != set(ENTRY_FIELDS_NPM):
            raise CacheError(f"npm-inventory[{key}] 字段不符合约定: {sorted(entry)}；{_refresh_hint()}")
        if f"{entry['name']}@{entry['version']}" != key:
            raise CacheError(f"npm-inventory[{key}] name/version 与键不一致；{_refresh_hint()}")
        if entry["scope"] not in ("runtime", "build"):
            raise CacheError(f"npm-inventory[{key}] scope 非法: {entry['scope']!r}；{_refresh_hint()}")
        if not isinstance(entry["integrity"], str) or not entry["integrity"]:
            raise CacheError(f"npm-inventory[{key}] integrity 缺失；{_refresh_hint()}")
        if entry["license"] is not None and not isinstance(entry["license"], str):
            raise CacheError(f"npm-inventory[{key}] license 应为字符串或 null；{_refresh_hint()}")
        if entry["repository"] is not None and not isinstance(entry["repository"], str):
            raise CacheError(f"npm-inventory[{key}] repository 应为字符串或 null；{_refresh_hint()}")

    return CacheData(
        cargo_inventory=cargo_inventory,
        npm_inventory=npm_inventory,
        locks=locks,
        cargo_external_count=len(external),
        cargo_external_keys=external_keys,
        cargo_package_count=len(packages),
        npm_count=npm_count,
    )


# ---------------------------------------------------------------------------
# CycloneDX 1.5 SBOM construction
# ---------------------------------------------------------------------------


def _known_spdx_id(raw: str) -> bool:
    """Whether a raw single-token string is a known SPDX id under our policy."""
    return raw in license_policy.ALLOWED_LICENSES or raw in license_policy.STRONG_COPYLEFT_LICENSES or raw in license_policy.WEAK_COPYLEFT_LICENSES


def cyclonedx_licenses(raw: str | None) -> list[dict]:
    """Represent a raw license string in CycloneDX 1.5 ``licenses`` form."""
    if raw is None or not isinstance(raw, str) or not raw.strip():
        return [{"license": {"name": "NOASSERTION"}}]
    raw = raw.strip()
    # Cargo's legacy '/' form is not valid SPDX: preserve the raw string as a name.
    if "/" in raw:
        return [{"license": {"name": raw}}]
    evaluation = evaluate_license(raw)
    try:
        ast = parse_expression(raw)
    except license_policy.LicenseParseError:
        return [{"license": {"name": raw}}]
    if evaluation.status == "blocked":
        return [{"license": {"name": raw}}]
    if ast[0] == "id":
        canonical = normalize_license_id(ast[1])
        if canonical == raw and _known_spdx_id(canonical):
            return [{"license": {"id": raw}}]
        return [{"license": {"name": raw}}]
    return [{"expression": raw}]


def decode_integrity(integrity: str | None) -> tuple[list[dict], str | None]:
    """Decode SRI integrity string(s) to CycloneDX hashes.

    Returns ``(hashes, note)``; ``note`` is non-null when no hash could be
    decoded (the component then omits ``hashes`` and records the note in
    properties).
    """
    if not isinstance(integrity, str) or not integrity.strip():
        return [], "missing integrity in pnpm-lock.yaml"
    hashes: list[dict] = []
    unknown: list[str] = []
    for token in integrity.split():
        match = re.match(r"^(sha512|sha384|sha256|sha1)-([A-Za-z0-9+/=_-]+)$", token)
        if not match:
            unknown.append(token)
            continue
        algorithm = HASH_ALGORITHMS[match.group(1)]
        encoded = match.group(2).replace("-", "+").replace("_", "/")
        padding = "=" * (-len(encoded) % 4)
        try:
            raw = base64.b64decode(encoded + padding, validate=True)
        except (ValueError, binascii.Error):
            unknown.append(token)
            continue
        hashes.append({"alg": algorithm, "content": raw.hex()})
    if not hashes:
        return [], "unparsed integrity: " + " ".join(unknown or [integrity])
    return hashes, None


def component_purl(ecosystem: str, name: str, version: str) -> str:
    if ecosystem == "cargo":
        return f"pkg:cargo/{urllib.parse.quote(name, safe='')}@{version}"
    return f"pkg:npm/{urllib.parse.quote(name, safe='/')}@{version}"


def _external_references(ecosystem: str, entry: dict) -> list[dict]:
    refs: list[dict] = []
    repository = entry.get("repository")
    if isinstance(repository, str) and repository.startswith(("https://", "http://")):
        refs.append({"type": "vcs", "url": repository})
    homepage = entry.get("homepage")
    if isinstance(homepage, str) and homepage.startswith(("https://", "http://")):
        if not refs or homepage != refs[0]["url"]:
            refs.append({"type": "website", "url": homepage})
    return refs


def build_component(ecosystem: str, entry: dict) -> dict:
    name = entry["name"]
    version = entry["version"]
    raw_license = entry.get("license")
    evaluation = evaluate_license(raw_license)
    purl = component_purl(ecosystem, name, version)

    hashes: list[dict] = []
    extra_props: list[dict] = []
    if ecosystem == "cargo":
        checksum = entry.get("checksum")
        if isinstance(checksum, str) and re.fullmatch(r"[0-9a-f]{64}", checksum):
            hashes.append({"alg": "SHA-256", "content": checksum})
        else:
            extra_props.append({"name": "auronex:checksumNote", "value": "Cargo.lock checksum missing or not SHA-256 hex"})
        scope = "runtime"
        properties = [
            {"name": "auronex:ecosystem", "value": "cargo"},
            {"name": "auronex:scope", "value": scope},
            {"name": "auronex:scopeNote", "value": SCOPE_NOTE_CARGO},
        ]
    else:
        decoded, note = decode_integrity(entry.get("integrity"))
        hashes.extend(decoded)
        if note:
            extra_props.append({"name": "auronex:integrityNote", "value": note})
        scope = entry.get("scope", "build")
        properties = [
            {"name": "auronex:ecosystem", "value": "npm"},
            {"name": "auronex:scope", "value": scope},
        ]
    properties.append({"name": "auronex:licenseStatus", "value": evaluation.status})
    properties.extend(extra_props)

    component = {
        "type": "library",
        "bom-ref": purl,
        "name": name,
        "version": version,
        "purl": purl,
        "licenses": cyclonedx_licenses(raw_license),
    }
    if hashes:
        component["hashes"] = hashes
    refs = _external_references(ecosystem, entry)
    if refs:
        component["externalReferences"] = refs
    component["properties"] = properties
    return component


def build_sbom(version: str, timestamp: str, cache: CacheData) -> dict:
    """Build the complete CycloneDX 1.5 SBOM document."""
    components: list[dict] = []
    for ecosystem, inventory in (("cargo", cache.cargo_inventory), ("npm", cache.npm_inventory)):
        for key in sorted(inventory):
            components.append(build_component(ecosystem, inventory[key]))

    expected_total = cache.cargo_external_count + cache.npm_count
    if len(components) != expected_total:
        raise CacheError(
            f"SBOM 组件数 ({len(components)}) 与锁文件期望 ({expected_total}) 不一致"
        )
    seen_refs: set[str] = set()
    for component in components:
        ref = component["bom-ref"]
        if ref in seen_refs:
            raise CacheError(f"SBOM 中出现重复 bom-ref: {ref}")
        seen_refs.add(ref)

    npm_runtime = sum(1 for entry in cache.npm_inventory.values() if entry["scope"] == "runtime")
    npm_build = cache.npm_count - npm_runtime
    app_purl = f"pkg:generic/{APPLICATION_PURL_NAME}@{version}"
    app_component = {
        "type": "application",
        "bom-ref": app_purl,
        "name": APPLICATION_NAME,
        "version": version,
        "purl": app_purl,
        "properties": [
            {
                "name": "auronex:applicationLicense",
                "value": "Auronex-Proprietary-1.0 (free proprietary; see LICENSE; Copyright (c) 2026 Wylnexus)",
            },
            {"name": "auronex:sbomGenerator", "value": "scripts/generate_sbom.py"},
            {
                "name": "auronex:componentCounts",
                "value": f"cargo={cache.cargo_external_count},npm={cache.npm_count},total={expected_total}",
            },
        ],
    }
    metadata = {
        "timestamp": timestamp,
        "tools": [
            {"vendor": TOOL_VENDOR, "name": TOOL_NAME, "version": TOOL_VERSION},
        ],
        "component": app_component,
        "properties": [
            {"name": "auronex:policyVersion", "value": POLICY_VERSION},
            {"name": "auronex:cargoLock", "value": CARGO_LOCK_REL},
            {"name": "auronex:cargoLockSha256", "value": cache.locks["cargo"]["lockSha256"]},
            {"name": "auronex:pnpmLock", "value": PNPM_LOCK_REL},
            {"name": "auronex:pnpmLockSha256", "value": cache.locks["npm"]["lockSha256"]},
            {"name": "auronex:scopeNote", "value": SCOPE_NOTE_CARGO + f"; npm runtime={npm_runtime}, build={npm_build}"},
            {
                "name": "auronex:dependenciesNote",
                "value": "dependency graph intentionally omitted; the component list is complete (no missing or duplicate components)",
            },
            {"name": "auronex:licenseAudit", "value": f"release/{version}/license-audit.json"},
            {"name": "auronex:thirdPartyNotices", "value": DEFAULT_NOTICES_REL},
        ],
    }
    digest_source = {"version": version, "component": app_component, "components": components}
    digest = sha256_bytes(canonical_json(digest_source).encode("utf-8"))
    serial = "urn:uuid:" + str(
        uuid.uuid5(
            uuid.NAMESPACE_URL,
            f"https://github.com/Wylnexus/auronex-remote-access-studio/sbom/{version}/{digest}",
        )
    )
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": serial,
        "version": 1,
        "metadata": metadata,
        "components": components,
    }


def build_audit(version: str, timestamp: str, cache: CacheData) -> dict:
    """Build the license-audit.json document from the cached inventories."""
    audit = evaluate_inventory(cache.cargo_inventory, cache.npm_inventory)
    audit["generatedAt"] = timestamp
    audit["version"] = version
    audit["inputs"] = {
        "cargoLock": CARGO_LOCK_REL,
        "cargoLockSha256": cache.locks["cargo"]["lockSha256"],
        "cargoPackages": cache.cargo_package_count,
        "cargoExternalPackages": cache.cargo_external_count,
        "pnpmLock": PNPM_LOCK_REL,
        "pnpmLockSha256": cache.locks["npm"]["lockSha256"],
        "npmPackages": cache.npm_count,
    }
    audit["artifacts"] = {
        "sbom": f"release/{version}/sbom.cdx.json",
        "licenseAudit": f"release/{version}/license-audit.json",
        "thirdPartyNotices": DEFAULT_NOTICES_REL,
    }
    return audit


# ---------------------------------------------------------------------------
# Semantic diff helpers for --check
# ---------------------------------------------------------------------------

_LIST_KEY_FUNCS = {
    "components": lambda item: item.get("bom-ref") if isinstance(item, dict) else None,
    "review": lambda item: (
        f"{item.get('ecosystem')}:{item.get('name')}@{item.get('version')}" if isinstance(item, dict) else None
    ),
    "blocked": lambda item: (
        f"{item.get('ecosystem')}:{item.get('name')}@{item.get('version')}" if isinstance(item, dict) else None
    ),
    "hashes": lambda item: item.get("alg") if isinstance(item, dict) else None,
    "externalReferences": lambda item: item.get("type") if isinstance(item, dict) else None,
    "properties": lambda item: item.get("name") if isinstance(item, dict) else None,
    "licenses": lambda item: (
        item.get("expression")
        or (item.get("license") or {}).get("id")
        or (item.get("license") or {}).get("name")
        if isinstance(item, dict)
        else None
    ),
    "tools": lambda item: item.get("name") if isinstance(item, dict) else None,
}


def _fmt(value) -> str:
    text = json.dumps(value, ensure_ascii=False, sort_keys=True)
    if len(text) > 120:
        text = text[:117] + "..."
    return text


def diff_documents(expected, actual, ignore_paths=(), max_diffs: int = 25) -> tuple[list[str], int]:
    """Semantically compare two JSON documents, ignoring selected paths.

    Returns ``(lines, total_differences)``; ``lines`` is capped at ``max_diffs``.
    """

    def ignored(path: tuple) -> bool:
        return any(path[: len(item)] == tuple(item) for item in ignore_paths)

    diffs: list[str] = []

    def add(path: tuple, message: str) -> None:
        if ignored(path):
            return
        diffs.append(f"{'.'.join(str(p) for p in path) or '<root>'}: {message}")

    def walk(path: tuple, exp, act) -> None:
        if ignored(path):
            return
        if type(exp) is not type(act):
            add(path, f"expected {_fmt(exp)}, actual {_fmt(act)}")
            return
        if isinstance(exp, dict):
            exp_keys = set(exp)
            act_keys = set(act)
            for key in sorted(exp_keys - act_keys):
                add(path + (key,), "missing in actual")
            for key in sorted(act_keys - exp_keys):
                add(path + (key,), f"unexpected key (value {_fmt(act[key])})")
            for key in sorted(exp_keys & act_keys):
                walk(path + (key,), exp[key], act[key])
            return
        if isinstance(exp, list):
            name = path[-1] if path else ""
            key_func = _LIST_KEY_FUNCS.get(name)
            use_keys = key_func is not None and all(
                key_func(item) is not None for item in exp + act
            ) and len({key_func(item) for item in exp + act}) == len(exp) + len(act)
            if use_keys:
                exp_map = {key_func(item): item for item in exp}
                act_map = {key_func(item): item for item in act}
                for key in sorted(set(exp_map) - set(act_map)):
                    add(path + (f"[{key}]",), "missing in actual")
                for key in sorted(set(act_map) - set(exp_map)):
                    add(path + (f"[{key}]",), "unexpected in actual")
                for key in sorted(set(exp_map) & set(act_map)):
                    walk(path + (f"[{key}]",), exp_map[key], act_map[key])
                return
            if exp != act:
                if len(exp) != len(act):
                    add(path, f"list length expected {len(exp)}, actual {len(act)}")
                limit = min(len(exp), len(act))
                for index in range(limit):
                    walk(path + (f"[{index}]",), exp[index], act[index])
            return
        if exp != act:
            add(path, f"expected {_fmt(exp)}, actual {_fmt(act)}")

    walk((), expected, actual)
    return diffs[:max_diffs], len(diffs)
