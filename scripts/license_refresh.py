#!/usr/bin/env python3
"""Cache refresh for the stage 10 release-license scripts (network, opt-in).

Only ``python3 scripts/generate_sbom.py --refresh`` calls into this module.
Offline generation, ``--check`` drift detection and CI use ``license_common``
instead and never import PyYAML or open a network connection.

Refresh behaviour (see /tmp/stage10-contract.md §2.1 and docs/LICENSE_AUDIT.md):
  - Cargo: read ~/.cargo/registry/src/*/<name>-<version>/Cargo.toml and license
    files for locally available crates; for missing crates query
    https://crates.io/api/v1/crates/<name>/<version> with an explicit
    User-Agent and download https://static.crates.io/crates/<name>/<name>-<version>.crate
    to extract LICENSE/COPYING/NOTICE files.
  - npm: read node_modules/.pnpm packages (metadata + license files) where
    installed; for missing packages query
    https://registry.npmjs.org/<name>/<version> and download the tarball to
    extract LICENSE/COPYING/NOTICE files (only registry.npmjs.org tarballs are
    accepted).
  - Failures are retried twice with >=1s spacing (honouring Retry-After).
    Metadata failures abort the refresh (previous caches are left untouched);
    license-text download failures and packages whose tarball ships no license
    file are recorded as honest gaps (never fabricated).
"""

from __future__ import annotations

import io
import json
import os
import re
import tarfile
import time
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import license_common as common

USER_AGENT = "auronex-remote-access-studio/0.1.0 (release audit)"
CRATES_API_URL = "https://crates.io/api/v1/crates/{name}/{version}"
CRATE_DOWNLOAD_URL = "https://static.crates.io/crates/{name}/{name}-{version}.crate"
NPM_METADATA_URL = "https://registry.npmjs.org/{name}/{version}"
NPM_TARBALL_PREFIX = "https://registry.npmjs.org/"

RETRIES = 2
RETRYABLE_STATUS = {429, 500, 502, 503, 504}

GAP_NO_FILE = "no-upstream-license-file"
GAP_DOWNLOAD = "download-failed"

LICENSE_FILE_RE = re.compile(r"^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT)", re.I)
IGNORED_TEXT_DIRS = {
    "tests",
    "test",
    "__tests__",
    "examples",
    "benches",
    "src",
    "target",
    ".git",
    "node_modules",
    "testdata",
}


class RefreshError(RuntimeError):
    """Raised when a refresh cannot be completed safely."""


class NetworkError(RuntimeError):
    """Raised when a single HTTP request fails."""


class HttpStatusError(NetworkError):
    def __init__(self, url: str, status: int, retry_after: float | None = None) -> None:
        super().__init__(f"HTTP {status} for {url}")
        self.url = url
        self.status = status
        self.retry_after = retry_after


# ---------------------------------------------------------------------------
# HTTP (single attempt; retries are applied by _with_retries)
# ---------------------------------------------------------------------------


def http_get_bytes(url: str, *, headers: dict | None = None, timeout: int = 40) -> bytes:
    request_headers = {
        "User-Agent": USER_AGENT,
        "Accept": "*/*",
    }
    if headers:
        request_headers.update(headers)
    request = urllib.request.Request(url, headers=request_headers, method="GET")
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            status = getattr(response, "status", 200)
            if status != 200:
                raise HttpStatusError(url, status)
            return response.read()
    except urllib.error.HTTPError as exc:
        retry_after = None
        try:
            header_value = exc.headers.get("Retry-After") if exc.headers else None
            if header_value:
                retry_after = float(header_value)
        except (TypeError, ValueError):
            retry_after = None
        raise HttpStatusError(url, exc.code, retry_after) from exc
    except (urllib.error.URLError, TimeoutError, OSError) as exc:
        raise NetworkError(f"GET {url} failed: {type(exc).__name__}") from exc


def default_fetch_bytes(url: str) -> bytes:
    return http_get_bytes(url)


def default_fetch_json(url: str):
    raw = http_get_bytes(url, headers={"Accept": "application/json"})
    return json.loads(raw.decode("utf-8"))


def _with_retries(func, what: str, *, retries: int = RETRIES, backoff: float = 1.0, sleep=time.sleep):
    """Run ``func`` retrying up to ``retries`` times, spacing attempts >=1s."""
    last_error: Exception | None = None
    for attempt in range(retries + 1):
        try:
            return func()
        except HttpStatusError as exc:
            last_error = exc
            if exc.status not in RETRYABLE_STATUS or attempt == retries:
                break
            delay = backoff + 0.5 * attempt
            if exc.retry_after is not None:
                delay = max(delay, exc.retry_after)
            sleep(max(delay, 0.0))
        except RefreshError:
            raise
        except Exception as exc:  # NetworkError, JSON errors, tar errors, ...
            last_error = exc
            if attempt == retries:
                break
            sleep(max(backoff + 0.5 * attempt, 0.0))
    raise RefreshError(f"{what} failed after {retries} retries: {last_error}")


# ---------------------------------------------------------------------------
# License / notice text extraction
# ---------------------------------------------------------------------------


def normalize_text(data: bytes) -> str:
    """Decode and lightly normalize upstream license text without altering it.

    Only line endings, trailing spaces, BOM and leading/trailing blank lines
    are normalized; copyright lines and wording stay exactly as shipped.
    """
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        text = data.decode("latin-1")
    if text.startswith("\ufeff"):
        text = text[1:]
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    lines = [line.rstrip() for line in text.split("\n")]
    while lines and not lines[0].strip():
        lines.pop(0)
    while lines and not lines[-1].strip():
        lines.pop()
    if not lines:
        return ""
    return "\n".join(lines) + "\n"


def _is_ignored_path(parts: list[str]) -> bool:
    return any(part in IGNORED_TEXT_DIRS or part.startswith(".") for part in parts)


def extract_texts_from_directory(root: Path, *, allow_nested: bool = True) -> list[tuple[str, str]]:
    """Return ``[(sourceFile, normalizedText), ...]`` for a package directory."""
    root = Path(root)
    items: list[tuple[str, str]] = []
    try:
        names = sorted(os.listdir(root))
    except OSError:
        return items
    for name in names:
        path = root / name
        if path.is_file() and LICENSE_FILE_RE.match(name):
            try:
                text = normalize_text(path.read_bytes())
            except OSError:
                continue
            if text:
                items.append((name, text))
    if not allow_nested:
        return items
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames.sort()
        if Path(dirpath) == root:
            dirnames[:] = [
                d for d in dirnames if d not in IGNORED_TEXT_DIRS and not d.startswith(".")
            ]
            continue
        rel_dir = Path(dirpath).relative_to(root)
        for name in sorted(filenames):
            if not LICENSE_FILE_RE.match(name):
                continue
            rel_parts = list(rel_dir.parts) + [name]
            if _is_ignored_path(rel_parts[:-1]) or len(rel_parts) > 4:
                continue
            try:
                text = normalize_text((Path(dirpath) / name).read_bytes())
            except OSError:
                continue
            if text:
                items.append(("/".join(rel_parts), text))
    return items


def extract_texts_from_tar(data: bytes, *, allow_nested: bool = True) -> list[tuple[str, str]]:
    """Return ``[(sourceFile, normalizedText), ...]`` from a .crate/.tgz archive.

    The archive's top-level directory (``<name>-<version>/`` or ``package/``)
    is stripped; package-root license/notice files are always collected, and
    non-ignored nested files are collected when ``allow_nested`` is true.
    """
    items: list[tuple[str, str]] = []
    try:
        archive = tarfile.open(fileobj=io.BytesIO(data), mode="r:*")
    except (tarfile.TarError, EOFError) as exc:
        raise NetworkError(f"invalid tar archive: {exc}") from exc
    with archive:
        members = sorted(archive.getmembers(), key=lambda member: member.name)
        for member in members:
            if not member.isfile():
                continue
            parts = [part for part in member.name.split("/") if part not in ("", ".")]
            if len(parts) < 2:
                continue
            rel_parts = parts[1:]  # strip top-level crate-version/ or package/
            base = rel_parts[-1]
            if not LICENSE_FILE_RE.match(base):
                continue
            if len(rel_parts) > 1:
                if not allow_nested:
                    continue
                if _is_ignored_path(rel_parts[:-1]) or len(rel_parts) > 4:
                    continue
            try:
                handle = archive.extractfile(member)
            except (tarfile.TarError, KeyError):
                continue
            if handle is None:
                continue
            raw = handle.read()
            text = normalize_text(raw)
            if text:
                items.append(("/".join(rel_parts), text))
    return items


class TextCollector:
    """Deduplicate license/notice texts by SHA-256 of the normalized text."""

    def __init__(self) -> None:
        self.texts: dict[str, dict] = {}

    def add(self, source_file: str, text: str) -> str | None:
        if not text:
            return None
        digest = common.sha256_bytes(text.encode("utf-8"))
        if digest not in self.texts:
            kind = "notice" if Path(source_file).name.upper().startswith("NOTICE") else "license"
            self.texts[digest] = {"kind": kind, "sourceFile": source_file, "text": text}
        return digest


# ---------------------------------------------------------------------------
# Local package discovery
# ---------------------------------------------------------------------------


def local_cargo_registry_index() -> dict[str, Path]:
    """Map ``<name>-<version>`` to extracted crate dirs under CARGO_HOME."""
    cargo_home = Path(os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")))
    src_root = cargo_home / "registry" / "src"
    index: dict[str, Path] = {}
    if not src_root.is_dir():
        return index
    try:
        registry_dirs = sorted(src_root.iterdir())
    except OSError:
        return index
    for registry_dir in registry_dirs:
        if not registry_dir.is_dir():
            continue
        try:
            entries = sorted(registry_dir.iterdir())
        except OSError:
            continue
        for entry in entries:
            if entry.is_dir() and entry.name not in index:
                index[entry.name] = entry
    return index


def _iter_pnpm_package_dirs(node_modules: Path):
    for child in sorted(node_modules.iterdir()):
        if child.name.startswith(".") or not child.is_dir():
            continue
        if child.name.startswith("@"):
            for sub in sorted(child.iterdir()):
                if sub.is_dir():
                    yield f"{child.name}/{sub.name}", sub
        else:
            yield child.name, child


def local_npm_packages(repo_root: Path) -> dict[str, Path]:
    """Map ``name@version`` to installed pnpm package dirs (real dirs only)."""
    base = Path(repo_root) / "node_modules" / ".pnpm"
    result: dict[str, Path] = {}
    if not base.is_dir():
        return result
    try:
        entries = sorted(base.iterdir())
    except OSError:
        return result
    for entry in entries:
        if entry.name.startswith(".") or not entry.is_dir():
            continue
        node_modules = entry / "node_modules"
        if not node_modules.is_dir():
            continue
        try:
            candidates = list(_iter_pnpm_package_dirs(node_modules))
        except OSError:
            continue
        for _dir_name, path in candidates:
            if path.is_symlink():
                continue  # dependency symlinks; the real dir is visited separately
            manifest = path / "package.json"
            if not manifest.is_file():
                continue
            try:
                meta = json.loads(manifest.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                continue
            name = meta.get("name")
            version = meta.get("version")
            if isinstance(name, str) and isinstance(version, str):
                result.setdefault(f"{name}@{version}", path)
    return result


def _read_local_cargo_manifest(package_dir: Path) -> tuple[str | None, str | None, str | None]:
    manifest = Path(package_dir) / "Cargo.toml"
    try:
        text = manifest.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None, None, None

    def field(name: str) -> str | None:
        match = re.search(r'^%s[ \t]*=[ \t]*"((?:[^"\\]|\\.)*)"' % re.escape(name), text, re.M)
        if not match:
            return None
        return match.group(1).replace('\\"', '"').replace("\\\\", "\\")

    return (
        common.normalize_license_value(field("license")),
        common.normalize_repository(field("repository")),
        common.normalize_homepage(field("homepage")),
    )


def _read_local_npm_manifest(package_dir: Path) -> dict:
    manifest = Path(package_dir) / "package.json"
    try:
        meta = json.loads(manifest.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(meta, dict):
        return {}
    return {
        "license": common.normalize_license_value(meta.get("license")),
        "repository": common.normalize_repository(meta.get("repository")),
    }


# ---------------------------------------------------------------------------
# npm scope computation from the parsed pnpm-lock.yaml
# ---------------------------------------------------------------------------


def split_npm_key(key: str) -> tuple[str, str]:
    index = key.rfind("@")
    if index <= 0 or index == len(key) - 1:
        raise RefreshError(f"无法解析 npm 包键: {key!r}")
    return key[:index], key[index + 1 :]


def _snapshot_base(snapshot_key: str) -> str:
    index = snapshot_key.find("(")
    return snapshot_key[:index] if index != -1 else snapshot_key


def compute_npm_scopes(pnpm_lock: dict) -> tuple[dict[str, str], list[str], list[str]]:
    """Classify every lock package as runtime (reachable from importer deps) or build.

    Returns ``(scopes, unreachable_keys, runtime_keys)``.  Packages reachable
    from ``importers['.'].dependencies`` are runtime; everything else is build,
    including devDependencies and optional platform binaries.  Keys not
    reachable from either importer section are still classified as build and
    reported in ``unreachable_keys``.
    """
    packages = pnpm_lock.get("packages") or {}
    snapshots = pnpm_lock.get("snapshots") or {}
    importers = pnpm_lock.get("importers") or {}
    importer = importers.get(".") or {}
    if not isinstance(packages, dict) or not packages:
        raise RefreshError("pnpm-lock.yaml 缺少 packages 条目")
    if not isinstance(snapshots, dict):
        snapshots = {}

    def direct_keys(section: str) -> list[str]:
        result = []
        entries = importer.get(section) or {}
        if not isinstance(entries, dict):
            return result
        for name, info in entries.items():
            version = info.get("version") if isinstance(info, dict) else None
            if isinstance(version, str) and version:
                result.append(f"{name}@{version}")
        return result

    def children(snapshot_key: str) -> list[str]:
        snapshot = snapshots.get(snapshot_key) or {}
        result: list[str] = []
        for section in ("dependencies", "optionalDependencies"):
            entries = snapshot.get(section) or {}
            if not isinstance(entries, dict):
                continue
            for dep_name, dep_version in entries.items():
                if isinstance(dep_version, str):
                    result.append(f"{dep_name}@{dep_version}")
        return result

    def reachable(starts: list[str]) -> set[str]:
        seen: set[str] = set()
        stack = list(starts)
        while stack:
            key = stack.pop()
            if key in seen or key not in snapshots:
                continue
            seen.add(key)
            stack.extend(children(key))
        return seen

    runtime_snapshot_keys = reachable(direct_keys("dependencies") + direct_keys("optionalDependencies"))
    dev_snapshot_keys = reachable(direct_keys("devDependencies"))
    runtime_base = {_snapshot_base(key) for key in runtime_snapshot_keys}
    dev_base = {_snapshot_base(key) for key in dev_snapshot_keys}

    scopes: dict[str, str] = {}
    unreachable: list[str] = []
    for key in sorted(packages):
        if key in runtime_base:
            scopes[key] = "runtime"
        else:
            scopes[key] = "build"
            if key not in dev_base:
                unreachable.append(key)
    return scopes, unreachable, sorted(runtime_base)


def canonical_npm_tarball_url(name: str, version: str) -> str:
    base = name.split("/")[-1]
    return f"{NPM_TARBALL_PREFIX}{name}/-/{base}-{version}.tgz"


def safe_npm_tarball_url(name: str, version: str, dist: dict | None) -> str:
    tarball = dist.get("tarball") if isinstance(dist, dict) else None
    if isinstance(tarball, str) and tarball.startswith(NPM_TARBALL_PREFIX):
        return tarball
    return canonical_npm_tarball_url(name, version)


def cargo_tarball_url(name: str, version: str) -> str:
    safe_name = urllib.parse.quote(name, safe="")
    safe_version = urllib.parse.quote(version, safe="")
    return CRATE_DOWNLOAD_URL.format(name=safe_name, version=safe_version)


# ---------------------------------------------------------------------------
# Refresh orchestration
# ---------------------------------------------------------------------------


def _load_previous_texts(data_dir: Path) -> dict:
    path = Path(data_dir) / "license-texts.json"
    if not path.is_file():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(data, dict) or data.get("schemaVersion") != 1:
        return {}
    return data


def _reuse_component_texts(ckey: str, previous: dict, collector: TextCollector) -> list[str] | None:
    components = previous.get("components")
    texts = previous.get("texts")
    if not isinstance(components, dict) or not isinstance(texts, dict):
        return None
    component = components.get(ckey)
    if not isinstance(component, dict):
        return None
    ids = component.get("texts")
    if not isinstance(ids, list) or not ids:
        return None
    resolved: list[str] = []
    for tid in ids:
        meta = texts.get(tid)
        if not isinstance(meta, dict) or not isinstance(meta.get("text"), str):
            return None
        text = meta["text"]
        source_file = meta.get("sourceFile") if isinstance(meta.get("sourceFile"), str) else "LICENSE"
        if not text:
            return None
        existing = collector.texts.get(tid)
        if existing is None:
            kind = meta.get("kind") if meta.get("kind") in ("license", "notice") else "license"
            collector.texts[tid] = {"kind": kind, "sourceFile": source_file, "text": text}
        elif existing["text"] != text:
            return None
        resolved.append(tid)
    return resolved


def _reuse_final_gap(ckey: str, previous: dict) -> dict | None:
    gaps = previous.get("gaps")
    if not isinstance(gaps, dict):
        return None
    gap = gaps.get(ckey)
    if isinstance(gap, dict) and gap.get("reason") == GAP_NO_FILE:
        return {
            "reason": GAP_NO_FILE,
            "detail": gap.get("detail") if isinstance(gap.get("detail"), str) else "no upstream license file",
        }
    return None


def _register_texts(
    ckey: str,
    items: list[tuple[str, str]],
    source: str,
    collector: TextCollector,
    components: dict,
    gaps: dict,
    no_file_detail: str,
) -> None:
    ids: list[str] = []
    for source_file, text in items:
        tid = collector.add(source_file, text)
        if tid:
            ids.append(tid)
    ids = list(dict.fromkeys(ids))
    if ids:
        components[ckey] = {"source": source, "texts": ids}
    else:
        components[ckey] = {"source": "none", "texts": []}
        gaps[ckey] = {"reason": GAP_NO_FILE, "detail": no_file_detail}


def refresh_from_locks(
    repo_root: Path,
    data_dir: Path,
    cargo_packages: list[dict],
    pnpm_lock: dict,
    *,
    fetch_bytes=None,
    fetch_json=None,
    log=print,
    retry_backoff: float = 1.0,
    workers: int = 6,
    pacing: float = 0.15,
    sleep=time.sleep,
    cargo_registry_index: dict[str, Path] | None = None,
    npm_local_packages: dict[str, Path] | None = None,
) -> dict:
    """Refresh all caches from parsed lock data (network unless fetchers injected)."""
    repo_root = Path(repo_root)
    data_dir = Path(data_dir)
    fetch_bytes = fetch_bytes or default_fetch_bytes
    fetch_json = fetch_json or default_fetch_json
    sleep = sleep or time.sleep

    cargo_lock_path = repo_root / common.CARGO_LOCK_REL
    pnpm_lock_path = repo_root / common.PNPM_LOCK_REL
    if not cargo_lock_path.is_file():
        raise RefreshError(f"锁文件缺失: {common.CARGO_LOCK_REL}")
    if not pnpm_lock_path.is_file():
        raise RefreshError(f"锁文件缺失: {common.PNPM_LOCK_REL}")
    cargo_sha = common.sha256_file(cargo_lock_path)
    pnpm_sha = common.sha256_file(pnpm_lock_path)

    external = sorted(
        common.external_cargo_packages(cargo_packages), key=lambda pkg: (pkg["name"], pkg["version"])
    )
    for pkg in external:
        if pkg.get("source") != common.CARGO_REGISTRY_SOURCE:
            raise RefreshError(
                f"不支持的 Cargo 依赖来源: {pkg['name']}@{pkg['version']} ({pkg.get('source')})"
            )
    if not external:
        raise RefreshError("Cargo.lock 中没有外部 crate")

    npm_packages = pnpm_lock.get("packages") or {}
    if not isinstance(npm_packages, dict) or not npm_packages:
        raise RefreshError("pnpm-lock.yaml 缺少 packages 条目")
    scopes, unreachable, runtime_keys = compute_npm_scopes(pnpm_lock)
    if unreachable:
        log(f"[warn] npm 可达性无法判定的包（按 build 归类）: {', '.join(unreachable)}")

    previous = _load_previous_texts(data_dir)
    collector = TextCollector()
    cargo_inventory: dict[str, dict] = {}
    npm_inventory: dict[str, dict] = {}
    components: dict[str, dict] = {}
    gaps: dict[str, dict] = {}

    # ------------------------------------------------------------------
    # Cargo: local registry first
    # ------------------------------------------------------------------
    local_index = cargo_registry_index if cargo_registry_index is not None else local_cargo_registry_index()
    pending_cargo_meta: list[dict] = []
    for pkg in external:
        name = pkg["name"]
        version = pkg["version"]
        key = f"{name}@{version}"
        ckey = f"cargo:{key}"
        local_dir = local_index.get(f"{name}-{version}") if local_index else None
        if local_dir is None:
            pending_cargo_meta.append(pkg)
            continue
        license_, repository, homepage = _read_local_cargo_manifest(Path(local_dir))
        cargo_inventory[key] = {
            "name": name,
            "version": version,
            "license": license_,
            "repository": repository,
            "homepage": homepage,
            "checksum": pkg["checksum"],
            "source": common.CRATES_SOURCE,
        }
        items = extract_texts_from_directory(Path(local_dir), allow_nested=True)
        _register_texts(
            ckey,
            items,
            "cargo-local-registry",
            collector,
            components,
            gaps,
            "crate package has no LICENSE/COPYING/NOTICE file (local registry contents equal the published .crate)",
        )

    # ------------------------------------------------------------------
    # Cargo: metadata for crates missing from the local registry
    # ------------------------------------------------------------------
    metadata_errors: list[str] = []
    fetched_cargo_meta: dict[str, dict] = {}
    for index, pkg in enumerate(pending_cargo_meta):
        name = pkg["name"]
        version = pkg["version"]
        key = f"{name}@{version}"
        url = CRATES_API_URL.format(
            name=urllib.parse.quote(name, safe=""), version=urllib.parse.quote(version, safe="")
        )
        if index and pacing:
            sleep(pacing)

        def fetch_meta(url=url, name=name, version=version):
            data = fetch_json(url)
            if not isinstance(data, dict) or not isinstance(data.get("version"), dict):
                raise RefreshError(f"crates.io 返回格式异常: {name}@{version}")
            return data["version"]

        try:
            version_obj = _with_retries(
                fetch_meta,
                f"crates.io metadata {name}@{version}",
                retries=RETRIES,
                backoff=retry_backoff,
                sleep=sleep,
            )
        except RefreshError as exc:
            metadata_errors.append(str(exc))
            continue
        fetched_cargo_meta[key] = {
            "name": name,
            "version": version,
            "license": common.normalize_license_value(version_obj.get("license")),
            "repository": common.normalize_repository(version_obj.get("repository")),
            "homepage": common.normalize_homepage(version_obj.get("homepage")),
            "checksum": pkg["checksum"],
            "source": common.CRATES_SOURCE,
        }
        if (index + 1) % 20 == 0:
            log(f"[cargo] 已获取 {index + 1}/{len(pending_cargo_meta)} 个缺失 crate 元数据")

    if metadata_errors:
        raise RefreshError(
            "crates.io 元数据获取失败（已重试 2 次，间隔 ≥1s，未写入缓存）: " + "; ".join(metadata_errors[:8])
            + (f" ... 共 {len(metadata_errors)} 个" if len(metadata_errors) > 8 else "")
        )

    # ------------------------------------------------------------------
    # npm: local node_modules first, metadata for missing / incomplete
    # ------------------------------------------------------------------
    local_npm = npm_local_packages if npm_local_packages is not None else local_npm_packages(repo_root)
    npm_local_meta: dict[str, dict] = {}
    pending_npm_meta: list[str] = []
    npm_lock_meta: dict[str, dict] = {}
    for key in sorted(npm_packages):
        name, version = split_npm_key(key)
        package_info = npm_packages[key] if isinstance(npm_packages[key], dict) else {}
        resolution = package_info.get("resolution") if isinstance(package_info.get("resolution"), dict) else {}
        integrity = resolution.get("integrity")
        if not isinstance(integrity, str) or not integrity:
            raise RefreshError(f"pnpm-lock.yaml 中 {key} 缺少 integrity")
        npm_lock_meta[key] = {"name": name, "version": version, "integrity": integrity, "scope": scopes[key]}
        local_dir = local_npm.get(key)
        if local_dir is not None:
            meta = _read_local_npm_manifest(Path(local_dir))
            npm_local_meta[key] = meta
            if meta.get("license") is None:
                pending_npm_meta.append(key)
        else:
            pending_npm_meta.append(key)

    npm_registry_meta: dict[str, dict] = {}
    npm_meta_errors: list[str] = []
    for index, key in enumerate(pending_npm_meta):
        name, version = split_npm_key(key)
        url = NPM_METADATA_URL.format(name=name, version=version)
        if index and pacing:
            sleep(pacing)

        def fetch_meta(url=url, name=name, version=version):
            data = fetch_json(url)
            if not isinstance(data, dict):
                raise RefreshError(f"npm registry 返回格式异常: {name}@{version}")
            return data

        try:
            data = _with_retries(
                fetch_meta,
                f"npm registry metadata {name}@{version}",
                retries=RETRIES,
                backoff=retry_backoff,
                sleep=sleep,
            )
        except RefreshError as exc:
            npm_meta_errors.append(str(exc))
            continue
        dist = data.get("dist") if isinstance(data.get("dist"), dict) else {}
        npm_registry_meta[key] = {
            "license": common.normalize_license_value(data.get("license")),
            "repository": common.normalize_repository(data.get("repository")),
            "tarball": safe_npm_tarball_url(name, version, dist),
        }
        if (index + 1) % 20 == 0:
            log(f"[npm] 已获取 {index + 1}/{len(pending_npm_meta)} 个缺失包元数据")

    if npm_meta_errors:
        raise RefreshError(
            "npm registry 元数据获取失败（已重试 2 次，间隔 ≥1s，未写入缓存）: " + "; ".join(npm_meta_errors[:8])
            + (f" ... 共 {len(npm_meta_errors)} 个" if len(npm_meta_errors) > 8 else "")
        )

    # ------------------------------------------------------------------
    # Build npm inventory + local texts
    # ------------------------------------------------------------------
    download_jobs: dict[str, dict] = {}
    local_npm_dirs = local_npm
    for key in sorted(npm_packages):
        name, version = split_npm_key(key)
        ckey = f"npm:{key}"
        lock_meta = npm_lock_meta[key]
        local_dir = local_npm_dirs.get(key)
        registry_meta = npm_registry_meta.get(key) or {}
        local_meta = npm_local_meta.get(key) or {}
        license_ = local_meta.get("license") if local_meta.get("license") is not None else registry_meta.get("license")
        repository = (
            local_meta.get("repository") if local_meta.get("repository") is not None else registry_meta.get("repository")
        )
        npm_inventory[key] = {
            "name": name,
            "version": version,
            "license": license_,
            "repository": repository,
            "integrity": lock_meta["integrity"],
            "scope": lock_meta["scope"],
        }
        if local_dir is not None:
            items = extract_texts_from_directory(Path(local_dir), allow_nested=False)
            if items:
                _register_texts(
                    ckey,
                    items,
                    "node_modules",
                    collector,
                    components,
                    gaps,
                    "npm package in node_modules has no LICENSE/COPYING/NOTICE file",
                )
                continue
            # Local package ships no license file: check the published tarball once.
            previous_gap = _reuse_final_gap(ckey, previous)
            if previous_gap is not None:
                components[ckey] = {"source": "none", "texts": []}
                gaps[ckey] = previous_gap
                continue
            reused = _reuse_component_texts(ckey, previous, collector)
            if reused is not None:
                components[ckey] = {"source": "npm-tarball", "texts": reused}
                continue
            tarball_url = canonical_npm_tarball_url(name, version)
            if registry_meta.get("tarball"):
                tarball_url = registry_meta["tarball"]
            download_jobs[ckey] = {
                "ckey": ckey,
                "ecosystem": "npm",
                "name": name,
                "version": version,
                "url": tarball_url,
                "allow_nested": False,
                "local_fallback": True,
            }
        else:
            previous_gap = _reuse_final_gap(ckey, previous)
            if previous_gap is not None:
                components[ckey] = {"source": "none", "texts": []}
                gaps[ckey] = previous_gap
                continue
            reused = _reuse_component_texts(ckey, previous, collector)
            if reused is not None:
                components[ckey] = {"source": "npm-tarball", "texts": reused}
                continue
            tarball_url = registry_meta.get("tarball") or canonical_npm_tarball_url(name, version)
            download_jobs[ckey] = {
                "ckey": ckey,
                "ecosystem": "npm",
                "name": name,
                "version": version,
                "url": tarball_url,
                "allow_nested": False,
                "local_fallback": False,
            }

    # ------------------------------------------------------------------
    # Cargo texts for crates missing from the local registry
    # ------------------------------------------------------------------
    for key in sorted(fetched_cargo_meta):
        entry = fetched_cargo_meta[key]
        cargo_inventory[key] = entry
        ckey = f"cargo:{key}"
        previous_gap = _reuse_final_gap(ckey, previous)
        if previous_gap is not None:
            components[ckey] = {"source": "none", "texts": []}
            gaps[ckey] = previous_gap
            continue
        reused = _reuse_component_texts(ckey, previous, collector)
        if reused is not None:
            components[ckey] = {"source": "crate-tarball", "texts": reused}
            continue
        download_jobs[ckey] = {
            "ckey": ckey,
            "ecosystem": "cargo",
            "name": entry["name"],
            "version": entry["version"],
            "url": cargo_tarball_url(entry["name"], entry["version"]),
            "allow_nested": True,
            "local_fallback": False,
        }

    # ------------------------------------------------------------------
    # Download tarballs in parallel; merge in sorted component order
    # ------------------------------------------------------------------
    job_keys = sorted(download_jobs)
    log(
        f"[download] 需要提取许可证文本的发布包: {len(job_keys)} 个 "
        f"(cargo={sum(1 for k in job_keys if k.startswith('cargo:'))}, "
        f"npm={sum(1 for k in job_keys if k.startswith('npm:'))})"
    )
    results: dict[str, tuple[list[tuple[str, str]] | None, str | None]] = {}

    def run_job(job: dict):
        ckey = job["ckey"]
        url = job["url"]
        allow_nested = job["allow_nested"]
        what = f"tarball {job['name']}@{job['version']}"

        def op():
            data = fetch_bytes(url)
            return extract_texts_from_tar(data, allow_nested=allow_nested)

        try:
            items = _with_retries(op, what, retries=RETRIES, backoff=retry_backoff, sleep=sleep)
            return ckey, items, None
        except RefreshError as exc:
            return ckey, None, str(exc)
        except Exception as exc:  # defensive: keep refresh alive, record an honest gap
            return ckey, None, f"{type(exc).__name__}: {exc}"

    if job_keys:
        worker_count = max(1, min(workers, len(job_keys)))
        done = 0
        with ThreadPoolExecutor(max_workers=worker_count) as executor:
            for key, items, error in executor.map(run_job, [download_jobs[k] for k in job_keys]):
                results[key] = (items, error)
                done += 1
                if done % 25 == 0 or done == len(job_keys):
                    log(f"[download] 已完成 {done}/{len(job_keys)}")

    for ckey in job_keys:
        job = download_jobs[ckey]
        items, error = results.get(ckey, (None, "no result"))
        if error is not None or items is None:
            components[ckey] = {"source": "none", "texts": []}
            gaps[ckey] = {"reason": GAP_DOWNLOAD, "detail": error or "download failed"}
            continue
        source = "crate-tarball" if job["ecosystem"] == "cargo" else "npm-tarball"
        if job["ecosystem"] == "cargo":
            detail = "crate tarball contains no LICENSE/COPYING/NOTICE file"
        else:
            detail = "npm tarball contains no LICENSE/COPYING/NOTICE file"
        _register_texts(ckey, items, source, collector, components, gaps, detail)

    # ------------------------------------------------------------------
    # Assemble and write caches
    # ------------------------------------------------------------------
    runtime_count = sum(1 for key in npm_packages if scopes.get(key) == "runtime")
    locks = {
        "schemaVersion": 1,
        "cargo": {
            "lockfile": common.CARGO_LOCK_REL,
            "lockSha256": cargo_sha,
            "packageCount": len(cargo_packages),
            "externalCount": len(external),
        },
        "npm": {
            "lockfile": common.PNPM_LOCK_REL,
            "lockSha256": pnpm_sha,
            "lockfileVersion": str(pnpm_lock.get("lockfileVersion", "")),
            "packageCount": len(npm_packages),
            "runtimeCount": runtime_count,
            "buildCount": len(npm_packages) - runtime_count,
            "runtimeKeys": runtime_keys,
            "unreachableKeys": unreachable,
        },
    }
    license_texts = {
        "schemaVersion": 1,
        "texts": dict(sorted(collector.texts.items())),
        "components": dict(sorted(components.items())),
        "gaps": dict(sorted(gaps.items())),
    }

    for key in cargo_inventory:
        ckey = f"cargo:{key}"
        if ckey not in components:
            raise RefreshError(f"内部错误: 缺少组件文本记录 {ckey}")
    for key in npm_inventory:
        ckey = f"npm:{key}"
        if ckey not in components:
            raise RefreshError(f"内部错误: 缺少组件文本记录 {ckey}")

    common.write_json(data_dir / "cargo-inventory.json", cargo_inventory, sort_keys=True)
    common.write_json(data_dir / "npm-inventory.json", npm_inventory, sort_keys=True)
    common.write_json(data_dir / "license-texts.json", license_texts, sort_keys=True)
    common.write_json(data_dir / "locks.json", locks, sort_keys=True)

    covered = sum(1 for ckey in components if components[ckey]["texts"])
    total = len(components)
    log(
        f"[refresh] 完成: cargo={len(cargo_inventory)}, npm={len(npm_inventory)}, "
        f"唯一许可证/通知文本={len(collector.texts)}, 文本覆盖={covered}/{total}, 缺口={len(gaps)}"
    )
    return {
        "cargo_inventory": cargo_inventory,
        "npm_inventory": npm_inventory,
        "license_texts": license_texts,
        "locks": locks,
        "coverage": {"covered": covered, "total": total, "gaps": len(gaps), "uniqueTexts": len(collector.texts)},
    }


def load_pnpm_lock(path: Path) -> dict:
    try:
        import yaml  # type: ignore
    except ImportError as exc:
        raise RefreshError(
            "--refresh 需要 PyYAML（仅本地刷新缓存使用；离线生成/校验/CI 不需要）。"
            "请先安装：python3 -m pip install pyyaml"
        ) from exc
    path = Path(path)
    if not path.is_file():
        raise RefreshError(f"锁文件缺失: {path.name}")
    try:
        data = yaml.safe_load(path.read_text(encoding="utf-8"))
    except Exception as exc:
        raise RefreshError(f"pnpm-lock.yaml 解析失败: {exc}") from exc
    if not isinstance(data, dict):
        raise RefreshError("pnpm-lock.yaml 格式异常（应为 mapping）")
    return data


def refresh_caches(
    repo_root: Path,
    data_dir: Path,
    *,
    fetch_bytes=None,
    fetch_json=None,
    log=print,
    retry_backoff: float = 1.0,
    workers: int = 6,
    pacing: float = 0.15,
    sleep=time.sleep,
    cargo_registry_index: dict[str, Path] | None = None,
    npm_local_packages: dict[str, Path] | None = None,
) -> dict:
    """Refresh ``scripts/data`` caches from the repository lockfiles (network)."""
    repo_root = Path(repo_root)
    cargo_packages = common.parse_cargo_lock(repo_root / common.CARGO_LOCK_REL)
    pnpm_lock = load_pnpm_lock(repo_root / common.PNPM_LOCK_REL)
    return refresh_from_locks(
        repo_root,
        data_dir,
        cargo_packages,
        pnpm_lock,
        fetch_bytes=fetch_bytes,
        fetch_json=fetch_json,
        log=log,
        retry_backoff=retry_backoff,
        workers=workers,
        pacing=pacing,
        sleep=sleep,
        cargo_registry_index=cargo_registry_index,
        npm_local_packages=npm_local_packages,
    )
