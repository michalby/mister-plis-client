#!/usr/bin/env bash
# Put Python into the app before building it: python-build-standalone (relocatable), checked against its SHA-256,
# unpacked into src-tauri/resources/python/<arch>/python/. The app copies it to the computer on first start.
#   ./scripts/fetch-python.sh mac       both Mac kinds (Apple Silicon and Intel: one universal app)
#   ./scripts/fetch-python.sh windows   Windows x64 (or run scripts/fetch-python.ps1 on Windows)
#   ./scripts/fetch-python.sh linux     for trying the app on Linux while developing
# To update Python: pick a release at https://github.com/astral-sh/python-build-standalone/releases, take the three
# lines from its SHA256SUMS, and change PY_VERSION, PY_RELEASE and the checksums below (and in fetch-python.ps1).
set -euo pipefail
cd "$(dirname "$0")/.."

PY_VERSION=3.12.13
PY_RELEASE=20260623
PY_MINOR="${PY_VERSION%.*}" # 3.12: the interpreter's and the standard library's names
# a function, not an associative array: macOS's own bash is 3.2, which has none
expected_sha() {
  case "$1" in
    aarch64-apple-darwin) echo 41df7d3ae4757e84b97874f76d634268456aaa271740d33f968d826374998fb7 ;;
    x86_64-apple-darwin) echo a6bbea996c5f14eb55ab275889d2df45408deec504b4a7219d7b59c045b2555e ;;
    x86_64-pc-windows-msvc) echo de3e362376859b060fa8b856c434efa81fcf6d4ede3d6e177c7e2169670cac50 ;;
    x86_64-unknown-linux-gnu) echo 10a452caac7041357805f0c19a60576df53f1ab06d1abfc9200f1f0157cb3bd1 ;;
  esac
}

case "${1:-}" in
  mac) TARGETS=(aarch64-apple-darwin x86_64-apple-darwin) ;;
  windows) TARGETS=(x86_64-pc-windows-msvc) ;;
  linux) TARGETS=(x86_64-unknown-linux-gnu) ;;
  *) echo "Usage: $0 mac|windows|linux"; exit 1 ;;
esac

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# Leave out what MISTER PLIS never uses, so the app stays small. The app's bundler turns each link into a full copy,
# so bin/ keeps only the interpreter itself (python3.12: PY_MINOR); the app makes bin/python3 again when it copies
# Python to the computer (runtime.rs). On a Mac the interpreter is built with Python inside it: libpython (for programs
# that embed Python) is unused. No Tk/IDLE windows, no 2to3, no pip of its own (venv brings pip from ensurepip).
trim() {
  local py="$1" target="$2"
  case "$target" in *windows*) trim_windows "$py"; return ;; esac
  ( cd "$py/bin" && find . -mindepth 1 -maxdepth 1 ! -name "python$PY_MINOR" -exec rm -rf {} + )
  rm -rf "$py"/lib/tcl9* "$py"/lib/tk9* "$py"/lib/libtcl* "$py"/lib/itcl* "$py"/lib/thread*
  case "$target" in *apple-darwin) rm -f "$py/lib/libpython$PY_MINOR.dylib" ;; esac
  local std="$py/lib/python$PY_MINOR"
  rm -rf "$std"/idlelib "$std"/tkinter "$std"/turtledemo "$std"/lib2to3 "$std"/turtle.py "$std"/lib-dynload/_tkinter.* \
         "$std"/site-packages/pip "$std"/site-packages/pip-*.dist-info
}

# The same on Windows (and in fetch-python.ps1): no links to undo there, but no Tk/IDLE, 2to3 or pip of its own either.
trim_windows() {
  local py="$1"
  rm -rf "$py"/tcl "$py"/DLLs/_tkinter.pyd "$py"/DLLs/tcl86t.dll "$py"/DLLs/tk86t.dll
  rm -rf "$py"/Lib/idlelib "$py"/Lib/tkinter "$py"/Lib/turtledemo "$py"/Lib/lib2to3 "$py"/Lib/turtle.py \
         "$py"/Lib/site-packages/pip "$py"/Lib/site-packages/pip-*.dist-info
}

CACHE=build/python
mkdir -p "$CACHE"
rm -rf src-tauri/resources/python/aarch64 src-tauri/resources/python/x86_64
for t in "${TARGETS[@]}"; do
  file="cpython-${PY_VERSION}+${PY_RELEASE}-${t}-install_only_stripped.tar.gz"
  url="https://github.com/astral-sh/python-build-standalone/releases/download/${PY_RELEASE}/${file/+/%2B}"
  if [ ! -f "$CACHE/$file" ]; then
    echo "Downloading Python ${PY_VERSION} for ${t}…"
    curl -fL --progress-bar -o "$CACHE/$file.part" "$url"
    mv "$CACHE/$file.part" "$CACHE/$file"
  fi
  if [ "$(sha256 "$CACHE/$file")" != "$(expected_sha "$t")" ]; then
    rm -f "$CACHE/$file"
    echo "The download for ${t} doesn't match its checksum — deleted it; run this again."; exit 1
  fi
  arch="${t%%-*}"
  mkdir -p "src-tauri/resources/python/$arch"
  tar -xzf "$CACHE/$file" -C "src-tauri/resources/python/$arch"
  trim "src-tauri/resources/python/$arch/python" "$t"
  echo "Python for ${t} → src-tauri/resources/python/$arch/python"
done
