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

Raise `version` in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json` together, add a section to
`CHANGELOG.md` (`## <version> — <date>`: its lines become the release notes the app shows), build both installers and
put them on a new release on GitHub: **Releases → Draft a new release**, a new tag `v<version>` on `stable` (once
`stable` has the version), the version's CHANGELOG lines as its notes, and both installers attached, named
`MISTER-PLIS_<version>_universal.dmg` and `MISTER-PLIS_<version>_x64-setup.exe`. Publish it as the latest release (not
a pre-release): installed apps look only at the latest one. docs/INSTALLING.md sends people there.

Then let the installed apps update themselves. **Both are signed on the Mac** (the release key never leaves it): first
copy the Windows installer from the Windows computer to the same place on the Mac,
`src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/MISTER PLIS_<version>_x64-setup.exe` (or under
`x86_64-pc-windows-gnu/` when it was built on Linux), then:

```bash
MISTER_PLIS_UPDATE_KEY=~/.tauri/mister-plis-client.key ./scripts/update-feed.sh mac
```

```bash
MISTER_PLIS_UPDATE_KEY=~/.tauri/mister-plis-client.key ./scripts/update-feed.sh windows
```

(It needs `gh` signed in and `jq`.) Each run signs one build, adds it to the
release (`MISTER-PLIS_<version>_universal.app.tar.gz` for Macs; the Windows installer itself) with its `.sig`, and
writes the release's `latest.json` from every build signed so far. `--dry-run` does it all here, in
`build/update-v<version>/`, without GitHub.

### How the app updates itself (from 0.8.0)

A minute after the app opens, then once a day (and from *Check for updates…* in the icon's menu, or Settings → You → Updates) the app reads
`releases/latest/download/latest.json` (tauri.conf.json → `plugins.updater`), downloads the new app for its system
while MISTER PLIS keeps working, and checks its signature against the public key in tauri.conf.json. Each signature
also names its version (`requireSignedVersion`), so an older release can't be passed off as a newer one. Then it
asks: on **Install and restart** MISTER PLIS stops (asking first while a job runs), the app is replaced — on a Mac in
place, on Windows by the installer, without questions (`installMode: passive`) — and opens again. Python is copied
out of the app into the client's own folder and the person's data is in `instance/`, so nothing else changes. The
app's own update comes before MISTER PLIS's code; a MISTER PLIS that needs a newer app offers it at once.

Until `pubkey` is set the app never looks for a new version of itself (only for MISTER PLIS's code, as before), so
**an app built before the key was there has to be installed by hand once**.

### The release key (once, by the owner)

```bash
cargo tauri signer generate -w ~/.tauri/mister-plis-client.key
```

(or `npx tauri signer generate …`). Give it a password. Keep the private key and its password off servers and out
of this repository (a copy in a password manager): whoever has them can make every installed app install anything.
Put the public key — the one line in `~/.tauri/mister-plis-client.key.pub` — into `src-tauri/tauri.conf.json`,
`plugins.updater.pubkey`, and release that version. **Losing the key** means a new key in the next version, and every
app installed before it updated by hand once. **If it leaks**, release at once with a new key and tell the labs.
