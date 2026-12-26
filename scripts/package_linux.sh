#!/usr/bin/env bash
# Linux DEB/RPM verification + SHA256SUMS (zero-cost route; no signing).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUNDLE="${1:-$ROOT/src-tauri/target/release/bundle}"
OUT="${2:-$ROOT/build-artifacts/SHA256SUMS-linux.txt}"
shopt -s nullglob
files=("$BUNDLE"/deb/*.deb "$BUNDLE"/rpm/*.rpm)
if [ ${#files[@]} -eq 0 ]; then echo "no DEB/RPM found under $BUNDLE" >&2; exit 1; fi
mkdir -p "$(dirname "$OUT")"
shasum -a 256 "${files[@]}" | tee "$OUT"
for f in "${files[@]}"; do
  case "$f" in
    *.deb) command -v dpkg-deb >/dev/null && dpkg-deb --info "$f" | head -5 || true ;;
    *.rpm) command -v rpm >/dev/null && rpm -qip "$f" | head -5 || true ;;
  esac
done
