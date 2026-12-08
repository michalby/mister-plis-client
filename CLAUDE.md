# Notes for Claude / coding agents

## Git workflow

The same as in mister-plis. For the maintainer's own work; **everyone else** works in a fork and opens a pull request
into `beta`.

- **Work goes to `beta`.** A fresh clone starts on `stable`, so switch to `beta` first. When a change is done, run the
  checks below. Once they pass, commit and push to `beta` automatically, without being asked, unless the maintainer
  says otherwise. If the session has another branch, get the finished work into `beta`.
- **If the checks fail or can't be run, don't push:** say why.
- **`stable` moves only when the maintainer asks,** after `beta` has run without trouble for a while:
  `git push origin beta:stable` (it refuses if the two have split). Never commit to `stable` directly, never force-push
  `stable` or `beta`, and never move `stable` on your own initiative.
- These are this repository's branches. The app's Stable / Beta choice is about the branches of mister-plis, whose code
  the app downloads.

## How this repository works

- **What this is:** the desktop shell (Tauri 2, Rust) that runs MISTER PLIS on a Mac or Windows computer in its
  client role. **No MISTER PLIS logic lives here**: the sync, the pages and the tools are in
  [michalby/mister-plis](https://github.com/michalby/mister-plis) (`mister_plis/sync/`, docs/CLIENT.md). If a
  change needs MISTER PLIS to do something new, it goes there.
- **The contract with MISTER PLIS** is `SHELL_API` (`src-tauri/src/server.rs`; docs/CLIENT.md in mister-plis): the
  command line it starts (`python -m mister_plis --host 127.0.0.1 --port N`, env `MISTER_PLIS_HOME`,
  `MISTER_PLIS_ROLE=client`, `MISTER_PLIS_LAUNCH_SECRET`), `/api/version` when ready, `/api/client/status`,
  `/api/client/sync`, `/api/client/quit`, the `X-MP-Launch` header and the `?launch=` address. On its own (standalone mode)
  the same, with `MISTER_PLIS_ROLE=standalone` in `instance-standalone/`; it needs `"standalone"` in `/api/version`'s `roles`. Change both sides
  together, and raise `SHELL_API` when an older MISTER PLIS couldn't follow.
- **Fully contained, on Windows too:** no Docker, no git, no system Python. Python comes from
  `scripts/fetch-python.*` (pinned checksums); packages from MISTER PLIS's `requirements.lock` with `--require-hashes`.
- **Never lose a person's data:** everything they made is in `instance/` (MISTER PLIS's own folder); the shell only
  adds and switches `versions/`, and never deletes `instance/`.
- **Systems:** macOS (universal: Apple Silicon and Intel) and Windows x64. Linux builds only for trying it.
- **Checks before pushing:** `cd src-tauri && cargo check` and `cargo clippy`, and a real start
  (`npm run dev`) on at least one system. Versions of the app: `tauri.conf.json`, `Cargo.toml`, `package.json` and
  `CHANGELOG.md` together.
- **Every release of the app is signed for its self-update** (from 0.8.0): after building and making the GitHub
  release (`.dmg` and `-setup.exe`), run `scripts/update-feed.sh mac` and `… windows` on the Mac (docs/BUILDING.md,
  "A new version of the app"), then publish as the latest release. Without it, installed apps never hear of the new
  version. The key is the maintainer's (`~/.tauri/mister-plis-client.key` on their Mac, password in their Passwords
  app): the maintainer runs the script and types the password; never ask for it, never copy the key elsewhere, and
  never change `plugins.updater.pubkey` unless they ask (every installed app trusts only that key).
