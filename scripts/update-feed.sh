#!/usr/bin/env bash
# Let installed apps update themselves to this version (docs/BUILDING.md: "A new version of the app"): sign this
# computer's build with the release key, add it to the version's GitHub release, and write the release's latest.json from every build signed so
# far. The app (appupdate.rs) reads latest.json from the newest release, checks the signature against the public key in
# tauri.conf.json, and installs. Run both on the Mac, where the key is (it never leaves it), in any order: the Windows
# installer is copied from the Windows computer to the path below (src-tauri/target/<target>/release/bundle/nsis/) first.
#
#   MISTER_PLIS_UPDATE_KEY=~/.tauri/mister-plis-client.key ./scripts/update-feed.sh mac
#   MISTER_PLIS_UPDATE_KEY=~/.tauri/mister-plis-client.key ./scripts/update-feed.sh windows
#   ... --dry-run    sign and write build/update-v<version>/latest.json here, without GitHub
#
# Needs: the release v<version> on GitHub already (with the .dmg / -setup.exe, as before), `gh` signed in, `jq`, and
# the Tauri command-line tool (npm install, or cargo-tauri). The key's password is asked for, or taken from
# TAURI_SIGNING_PRIVATE_KEY_PASSWORD.
set -euo pipefail
cd "$(dirname "$0")/.."

REPO=michalby/mister-plis-client
VERSION=$(jq -r .version src-tauri/tauri.conf.json)
TAG="v$VERSION"
OUT="build/update-$TAG"
MAC_FILE="MISTER-PLIS_${VERSION}_universal.app.tar.gz"
WIN_FILE="MISTER-PLIS_${VERSION}_x64-setup.exe"

system="${1:-}"
dry=false
[ "${2:-}" = "--dry-run" ] && dry=true
case "$system" in mac | windows) ;; *) echo "Usage: $0 mac|windows [--dry-run]"; exit 1 ;; esac
key="${MISTER_PLIS_UPDATE_KEY:-}"
[ -f "$key" ] || { echo "Set MISTER_PLIS_UPDATE_KEY to the release key's file (docs/BUILDING.md: The release key)."; exit 1; }
if [ -x node_modules/.bin/tauri ] && command -v node >/dev/null; then tauri=(node_modules/.bin/tauri);
elif cargo tauri --version >/dev/null 2>&1; then tauri=(cargo tauri);
else echo "No Tauri command-line tool: npm install (or cargo install tauri-cli)."; exit 1; fi

if ! $dry; then
  gh release view "$TAG" -R "$REPO" >/dev/null || { echo "Make the release $TAG on GitHub first."; exit 1; }
fi
mkdir -p "$OUT"

# 1. this system's build, as the updater takes it: the Mac's app packed (.app.tar.gz), Windows' installer as it is
if [ "$system" = mac ]; then
  app="src-tauri/target/universal-apple-darwin/release/bundle/macos/MISTER PLIS.app"
  [ -d "$app" ] || { echo "No $app: npm run build:mac first."; exit 1; }
  shown=$(/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$app/Contents/Info.plist")
  [ "$shown" = "$VERSION" ] || { echo "The built app is $shown, tauri.conf.json says $VERSION: build again."; exit 1; }
  file="$MAC_FILE"
  COPYFILE_DISABLE=1 tar -czf "$OUT/$file" -C "$(dirname "$app")" "MISTER PLIS.app"
else
  exe=""
  for t in x86_64-pc-windows-msvc x86_64-pc-windows-gnu; do
    f="src-tauri/target/$t/release/bundle/nsis/MISTER PLIS_${VERSION}_x64-setup.exe"
    [ -f "$f" ] && exe="$f" && break
  done
  [ -n "$exe" ] || { echo "No MISTER PLIS_${VERSION}_x64-setup.exe: npm run build:windows first."; exit 1; }
  file="$WIN_FILE"
  cp "$exe" "$OUT/$file"
fi

# 2. signed, with its version in the signature (the app requires it: requireSignedVersion)
"${tauri[@]}" signer sign -f "$key" --app-version "$VERSION" "$OUT/$file"
[ -s "$OUT/$file.sig" ] || { echo "Signing failed."; exit 1; }
if ! $dry; then
  gh release upload "$TAG" -R "$REPO" --clobber "$OUT/$file" "$OUT/$file.sig"
fi

# 3. latest.json, from every signature the release has (or, with --dry-run, that is here)
sig_of() {
  if $dry; then
    [ -f "$OUT/$1.sig" ] && cat "$OUT/$1.sig" || true
  else
    gh release download "$TAG" -R "$REPO" -p "$1.sig" -O - 2>/dev/null || true
  fi
}
mac_sig=$(sig_of "$MAC_FILE")
win_sig=$(sig_of "$WIN_FILE")
notes=$(awk -v v="$VERSION" '$0 ~ "^## "v" " {on=1; next} on && /^## / {exit} on' CHANGELOG.md)
base="https://github.com/$REPO/releases/download/$TAG"
jq -n --arg version "$VERSION" --arg notes "$notes" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --arg mac_sig "$mac_sig" --arg mac_url "$base/$MAC_FILE" --arg win_sig "$win_sig" --arg win_url "$base/$WIN_FILE" '
  {version: $version, notes: $notes, pub_date: $date, platforms: (
    (if $mac_sig != "" then {"darwin-aarch64": {signature: $mac_sig, url: $mac_url},
                             "darwin-x86_64": {signature: $mac_sig, url: $mac_url}} else {} end)
    + (if $win_sig != "" then {"windows-x86_64": {signature: $win_sig, url: $win_url}} else {} end))}' \
  >"$OUT/latest.json"
if ! $dry; then
  gh release upload "$TAG" -R "$REPO" --clobber "$OUT/latest.json"
fi
echo
echo "latest.json for $TAG: $(jq -r '.platforms | keys | join(", ")' "$OUT/latest.json")"
$dry && echo "(--dry-run: nothing sent; $OUT)"
[ -n "$mac_sig" ] && [ -n "$win_sig" ] || echo "Run it on the other system too, so its apps update as well."
exit 0
