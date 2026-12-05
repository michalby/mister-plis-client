# Building the installers

The installers are built **on the system they are for**: the Mac app on a Mac, the Windows installer on Windows (no CI:
built by hand, as MISTER PLIS's releases are).

## What you need

| | Mac | Windows |
|---|---|---|
| Rust | `curl https://sh.rustup.rs -sSf \| sh`, then `rustup target add aarch64-apple-darwin x86_64-apple-darwin` | [rustup-init.exe](https://rustup.rs) (with the "Desktop development with C++" tools it offers) |
| Node.js | 20 or newer (`brew install node`) | 20 or newer ([nodejs.org](https://nodejs.org)) |
| Other | Xcode's Command Line Tools (`xcode-select --install`) | WebView2 (part of Windows 10/11) |

Then, once, in this folder: `npm install` (Tauri's command-line tool, pinned in `package.json`).

## Mac: one app for Apple Silicon and Intel

```bash
./scripts/fetch-python.sh mac
```

```bash
npm run build:mac
```

`fetch-python.sh` leaves out the parts of Python MISTER PLIS never uses (the app stays about 70 MB). After running it
again, delete `src-tauri/target/*/python` (or touch `src-tauri/build.rs`): Tauri copies the resources into `target/`
on a build but doesn't remove files that are gone, and a cached build doesn't copy them at all.

The installer is `src-tauri/target/universal-apple-darwin/release/bundle/dmg/MISTER PLIS_<version>_universal.dmg`. It
is signed only "ad hoc" (`"signingIdentity": "-"` in `src-tauri/tauri.conf.json`), not with an Apple Developer ID: people
open it once as docs/INSTALLING.md says. Without that ad-hoc signature, the app's signature wouldn't cover its files and
macOS would call a downloaded copy *damaged* (`codesign -v --deep` on the built app checks it). To sign later: an Apple
Developer ID in place of `-`, and notarisation — nothing else changes.

## Windows x64

```powershell
powershell -ExecutionPolicy Bypass -File scripts\fetch-python.ps1
```

```powershell
npm run build:windows
```

`fetch-python.ps1` leaves out the same parts of Python as on a Mac (and the same note about `src-tauri\target\*\python`
applies).

The installer is `src-tauri\target\x86_64-pc-windows-msvc\release\bundle\nsis\MISTER PLIS_<version>_x64-setup.exe`
(an install for the current user, no administrator needed). Unsigned: SmartScreen's *More info → Run anyway*.

### The Windows installer built on Linux

Without a Windows computer, the installer can be built on Linux (Ubuntu / Debian; Tauri calls this experimental). It
uses the MinGW toolchain instead of Microsoft's, so nothing is downloaded from Microsoft. Once:

```bash
sudo apt-get install -y nsis gcc-mingw-w64-x86-64 libayatana-appindicator3-dev pkg-config
```

```bash
rustup target add x86_64-pc-windows-gnu
```

(`libayatana-appindicator3-dev` is for the Linux side of Tauri's command-line tool, which looks for it because of the
tray icon.) Then, in this folder, after `npm install`:

```bash
./scripts/fetch-python.sh windows
```

MinGW's linker can't make the `cdylib` that `src-tauri/Cargo.toml` asks for (*export ordinal too large*); only the
`rlib` is needed for the desktop app, so build with that and put the file back afterwards:

```bash
sed -i 's/crate-type = \[.*\]/crate-type = ["rlib"]/' src-tauri/Cargo.toml
```

```bash
npx tauri build --target x86_64-pc-windows-gnu --bundles nsis --config '{"bundle":{"windows":{"webviewInstallMode":{"type":"downloadBootstrapper","silent":true}}}}'
```

```bash
git checkout src-tauri/Cargo.toml
```

The installer is `src-tauri/target/x86_64-pc-windows-gnu/release/bundle/nsis/MISTER PLIS_<version>_x64-setup.exe`.
It differs from the one built on Windows in two ways: `WebView2Loader.dll` sits next to the app instead of inside it
(the installer puts it there), and WebView2 is downloaded during the install only if it is missing, instead of
travelling inside the installer (`--config` above: embedding it needs a download from Microsoft while building).
WebView2 is part of Windows 10 and 11, so this matters only on a computer without it and without a network.

## Trying it while developing

```bash
./scripts/fetch-python.sh mac
```

```bash
MISTER_PLIS_BRANCH=my-branch npm run dev
```

`MISTER_PLIS_BRANCH` makes the app follow a branch of your own instead of stable / beta, and `MISTER_PLIS_REPO=owner/name`
a fork. On Linux (`./scripts/fetch-python.sh linux`, with Tauri's Linux packages: webkit2gtk-4.1, gtk3,
libayatana-appindicator) the app runs too, for trying it; Linux isn't one of its systems.

## A new version of the app

Raise `version` in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json` together, add a line to
`CHANGELOG.md`, build both installers and put them on a new release on GitHub: **Releases → Draft a new release**, a
new tag `v<version>` on `stable` (once `stable` has the version), the version's CHANGELOG lines as its notes, and both
installers attached (GitHub turns the spaces in their names into dots). docs/INSTALLING.md sends people there. The app itself doesn't update the shell (MISTER PLIS's code
updates by itself); a new shell is needed only for a change here, or a newer Python (`scripts/fetch-python.*`).
