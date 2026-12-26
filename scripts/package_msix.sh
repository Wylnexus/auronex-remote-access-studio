#!/usr/bin/env bash
# Windows MSIX packaging helper (zero-cost Microsoft Store route).
# Must run on Windows with Windows SDK (makeappx.exe) available, or with
# makeappx on PATH (e.g. wine/CI Windows runner). Produces an UNSIGNED MSIX
# to be submitted to Microsoft Store for Store signing; no paid certificate.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
STAGE="${1:-$ROOT/build-artifacts/msix-stage}"
OUT="${2:-$ROOT/build-artifacts/AuronexRemoteAccessStudio_0.1.0_x64.msix}"
MANIFEST="$ROOT/scripts/data/AppxManifest.xml"
if [ ! -f "$MANIFEST" ]; then echo "missing $MANIFEST" >&2; exit 1; fi
if ! command -v makeappx >/dev/null 2>&1; then
  echo "makeappx not found: run on Windows with Windows SDK installed (zero-cost Store route)." >&2
  exit 1
fi
mkdir -p "$STAGE/Assets" "$(dirname "$OUT")"
cp "$MANIFEST" "$STAGE/AppxManifest.xml"
echo "Place the built Windows app payload (Auronex Remote Access Studio.exe + DLLs) and StoreLogo/Square150x150Logo/Square44x44Logo PNGs under $STAGE before running makeappx."
makeappx pack /d "$STAGE" /p "$OUT" /o
makeappx validate /p "$OUT"
shasum -a 256 "$OUT" | tee "$OUT.sha256"
