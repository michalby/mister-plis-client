//! The app updating itself (from 0.8.0): Tauri's updater reads `latest.json` from the newest release on GitHub
//! (tauri.conf.json → plugins.updater), downloads the new app for this computer — the Mac's `.app.tar.gz`, Windows'
//! installer — and checks its signature against the public key in tauri.conf.json before anything is installed. Each
//! signature also names its version (`requireSignedVersion`), so an older release can't be passed off as a newer one.
//! Releases are made with scripts/update-feed.sh (docs/BUILDING.md: "A new version of the app"). Until the key is there
//! (`pubkey` empty), the app never looks for itself: only for MISTER PLIS's code, as before.
//!
//! Only the app is replaced: Python is copied out of it into the client's own folder (runtime.rs) and everything the
//! person made is in `instance/`, which an update never touches.

use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};

/// Whether this copy of the app was built with the key releases are signed with.
pub fn configured(app: &AppHandle) -> bool {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .is_some_and(|k| !k.trim().is_empty())
}

/// A newer app, downloaded and checked: ready to install.
pub struct Ready {
    pub update: Update,
    pub bytes: Vec<u8>,
}

impl Ready {
    pub fn version(&self) -> &str {
        &self.update.version
    }

    /// The release's notes, cut short for a dialog.
    pub fn notes(&self) -> String {
        let body = self.update.body.clone().unwrap_or_default();
        let lines: Vec<&str> = body.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).take(8).collect();
        lines.join("\n")
    }

    /// Install it. On Windows the installer takes over and this process ends here (the installer starts the app again
    /// when it is done); on a Mac the app is replaced in place and the caller restarts it.
    pub fn install(&self) -> Result<(), String> {
        self.update.install(&self.bytes).map_err(|e| format!("The new app couldn't be installed: {e}"))
    }
}

/// Look for a newer app; `skip`: a version already offered (and put off) since the app started. Ok(None): nothing new.
pub fn find(app: &AppHandle, skip: Option<&str>) -> Result<Option<Ready>, String> {
    if !configured(app) {
        return Ok(None);
    }
    let updater = app.updater().map_err(|e| format!("The app's updater isn't set up: {e}"))?;
    let found = tauri::async_runtime::block_on(updater.check())
        .map_err(|e| format!("Couldn't look for a new version of the app: {e}"))?;
    let Some(update) = found else { return Ok(None) };
    if skip == Some(update.version.as_str()) {
        return Ok(None);
    }
    let bytes = tauri::async_runtime::block_on(update.download(|_, _| {}, || {}))
        .map_err(|e| format!("The new app ({}) couldn't be downloaded: {e}", update.version))?;
    Ok(Some(Ready { update, bytes }))
}
