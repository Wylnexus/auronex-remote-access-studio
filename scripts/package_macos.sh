#!/usr/bin/env bash
# macOS ad-hoc signed, UNNOTARIZED DMG packaging (zero-cost route).
# No Apple Developer membership, no notarization. Users must right-click Open
# or allow in System Settings > Privacy & Security (see README / tap caveats).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="${1:-$ROOT/src-tauri/target/release/bundle/macos/Auronex Remote Access Studio.app}"
OUT="${2:-$ROOT/build-artifacts/Auronex Remote Access Studio_0.1.0_universal.dmg}"
if [ ! -d "$APP" ]; then echo "app not found: $APP" >&2; exit 1; fi
mkdir -p "$(dirname "$OUT")"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cp -R "$APP" "$TMP/"
codesign -s - --deep --force --options runtime "$TMP/Auronex Remote Access Studio.app"
codesign --verify --deep --strict "$TMP/Auronex Remote Access Studio.app"
ln -s /Applications "$TMP/Applications"
hdiutil create -volname "Auronex Remote Access Studio" -srcfolder "$TMP" -ov -format UDZO "$OUT"
hdiutil verify "$OUT"
shasum -a 256 "$OUT" | tee "$OUT.sha256"
