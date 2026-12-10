//! New versions: of MISTER PLIS's code (the lab's server's commit, else the newest of the channel), installed beside
//! the one running and switched to; and of the app itself (appupdate.rs), offered first.

use tauri::AppHandle;
use tauri_plugin_dialog::{MessageDialogButtons, MessageDialogKind};

use crate::state::ShellState;
use crate::tray::refresh_menu;
use crate::{appupdate, boot, code, dialog, fail, lock, note, progress, shell, short, show_setup_page, start_current, stop_app, Busy, NEEDS_NEWER_APP};

/// The version the lab's server runs, once MISTER PLIS has heard it at a sync (a client is then never older or newer
/// than its server); before that, the newest of the channel.
fn target(st: &ShellState, channel: &str) -> Result<String, String> {
    match st.follows_server() {
        Some(commit) => Ok(commit),
        None => code::latest_commit(channel),
    }
}

/// The version to run at a start: `target`, unless it was found not to support this app, or didn't start here before
/// (then the version this computer has, until another one is wanted).
pub fn wanted(st: &mut ShellState, channel: &str) -> Result<String, String> {
    let target = target(st, channel)?;
    if st.needs_newer_app(&target) {
        // found not to support this app: keep the version this computer has until the app is updated
        return st.current.clone().ok_or_else(|| NEEDS_NEWER_APP.to_string());
    }
    if st.failed_before(&target) {
        if let Some(current) = st.current.clone() {
            return Ok(current);
        }
    }
    Ok(target)
}

/// Install `target`. Ok(false): it is the lab's server's version and GitHub doesn't have it (not pushed yet), so it is
/// set aside (`unavailable`) and the channel is followed until the server changes: the caller looks again. Any other
/// failure (the network, the package index, a full disk) is an Err: the current version keeps running, and the next
/// check tries the server's version again.
fn install_or_set_aside(app: &AppHandle, st: &mut ShellState, target: &str, say: &dyn Fn(&str)) -> Result<bool, String> {
    let s = shell(app);
    match code::install(&s.paths, target, say) {
        Ok(()) => Ok(true),
        Err(e) if e.starts_with(code::NOT_ON_GITHUB) && st.follows_server().as_deref() == Some(target) => {
            st.unavailable = Some(target.to_string());
            st.save(&s.paths)?;
            let channel = st.channel.clone().unwrap_or_else(|| "stable".into());
            say(&format!("The lab's server's version couldn't be downloaded ({e}); taking the newest {channel} version."));
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Install `latest` if it isn't the current version; returns whether the current version changed.
pub fn install_and_switch(app: &AppHandle, st: &mut ShellState, latest: &str) -> Result<bool, String> {
    let s = shell(app);
    st.latest = Some(latest.to_string());
    if st.current.as_deref() == Some(latest) && code::is_installed(&s.paths, latest) {
        st.save(&s.paths)?;
        return Ok(false);
    }
    match install_or_set_aside(app, st, latest, &|t| progress(app, t)) {
        Ok(true) => {
            if st.current.as_deref() != Some(latest) {
                st.previous = st.current.take();
                st.current = Some(latest.to_string());
            }
            st.save(&s.paths)?;
            Ok(true)
        }
        Ok(false) => {
            let channel = st.channel.clone().unwrap_or_else(|| "stable".into());
            match wanted(st, &channel) {
                Ok(next) => install_and_switch(app, st, &next),
                Err(_) if st.current.is_some() => Ok(false),
                Err(e) => Err(e),
            }
        }
        Err(e) if st.current.is_some() => {
            progress(app, &format!("The new version couldn't be installed ({e}); starting the one this computer has."));
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// First a new version of the app itself (`offer_app_update`), then the version of MISTER PLIS this computer should
/// run (`target`): it is downloaded and installed beside the running one while MISTER PLIS keeps working, then the
/// person is asked to restart with it. `quiet`: started by the app itself (the daily check, or the lab's server running
/// a new version), so nothing is said unless there is something new, and each version is offered once.
pub fn check_updates(app: &AppHandle, quiet: bool) {
    if offer_app_update(app, quiet, false) {
        return; // the app is being replaced, or the person chose to wait for a job: the code can wait too
    }
    let say = |text: String| {
        if !quiet {
            dialog(app, text).blocking_show();
        }
    };
    let found = {
        let busy = if quiet { Busy::take(app) } else { Busy::take_or_say(app) };
        let Some(_busy) = busy else { return };
        prepare_update(app, quiet)
    };
    refresh_menu(app);
    let target = match found {
        Ok(Some(target)) => target,
        Ok(None) => return,
        Err(e) => return say(e),
    };
    let st = ShellState::load(&shell(app).paths);
    let mut question = if st.follows_server().as_deref() == Some(target.as_str()) {
        format!("The lab's server now runs a new version of MISTER PLIS ({}). It is ready on this computer too.", short(&target))
    } else {
        format!("A new {} version of MISTER PLIS is ready ({}).", st.channel.clone().unwrap_or_default(), short(&target))
    };
    if st.failed.as_deref() == Some(target.as_str()) {
        question.push_str(" It didn't start on this computer before: if it doesn't now either, the version this computer has starts again.");
    }
    question.push_str(" Restart MISTER PLIS with it now?");
    let ok = dialog(app, question).buttons(MessageDialogButtons::OkCancelCustom("Restart now".into(), "Later".into())).blocking_show();
    if !ok {
        return; // it is installed: the next start of the app runs it
    }
    // busy until it runs again: the setup page shown meanwhile asks to start MISTER PLIS too (boot), and must not start
    // a second one on the same folder
    let Some(busy) = Busy::take_or_say(app) else { return };
    if !stop_app(app, "Restart") {
        return;
    }
    show_setup_page(app);
    let app2 = app.clone();
    std::thread::spawn(move || {
        // the state as it is now, not as it was before the question (which can stay open for hours while the status
        // check writes the lab's server's commit)
        let mut st = ShellState::load(&shell(&app2).paths);
        let r = install_and_switch(&app2, &mut st, &target).and_then(|switched| start_current(&app2, &mut st, switched));
        drop(busy);
        if let Err(e) = r {
            fail(&app2, &e);
        }
    });
}

/// A new version of the app itself, from GitHub (appupdate.rs): downloaded and checked while MISTER PLIS keeps working,
/// then offered; on Install, MISTER PLIS stops (asking first when a job runs), the app is replaced and opens again.
/// `quiet`: each version offered once, and nothing said when there is nothing new or GitHub can't be reached.
/// `only_app`: called because MISTER PLIS needs a newer app, so "nothing new" is said by the caller. Returns true when
/// the caller should stop there: the app is being replaced, or the person chose to wait for a job to finish.
pub fn offer_app_update(app: &AppHandle, quiet: bool, only_app: bool) -> bool {
    let s = shell(app);
    let skip = if quiet { lock(&s.offered_app).clone() } else { None };
    let ready = match appupdate::find(app, skip.as_deref()) {
        Ok(Some(r)) => r,
        Ok(None) => return false,
        Err(e) => {
            note(app, &e); // the check of MISTER PLIS's code goes on, and says so when GitHub can't be reached
            return false;
        }
    };
    *lock(&s.offered_app) = Some(ready.version().to_string());
    note(app, &format!("The MISTER PLIS app {} is downloaded and checked", ready.version()));
    let mut text = format!(
        "A new version of the MISTER PLIS app is ready ({}; this computer has {}).",
        ready.version(),
        env!("CARGO_PKG_VERSION")
    );
    let notes = ready.notes();
    if !notes.is_empty() {
        text.push_str("\n\n");
        text.push_str(&notes);
    }
    text.push_str("\n\nInstall it now? MISTER PLIS stops for a moment and opens again by itself. Nothing on this computer is lost.");
    let ok = dialog(app, text)
        .buttons(MessageDialogButtons::OkCancelCustom("Install and restart".into(), "Later".into()))
        .blocking_show();
    if !ok {
        return only_app; // not now: offered again at the next start of the app
    }
    // nothing may start MISTER PLIS while the app is replaced
    let Some(busy) = Busy::take_or_say(app) else { return true };
    if !stop_app(app, "Update") {
        return true;
    }
    note(app, &format!("Installing the MISTER PLIS app {}", ready.version()));
    show_setup_page(app);
    progress(app, "Installing the new version of the app…");
    match ready.install() {
        // Windows' installer has taken over and ended this process already; a Mac's app was replaced in place
        Ok(()) => app.restart(),
        Err(e) => {
            drop(busy);
            note(app, &e);
            dialog(app, format!("{e}\n\nThis computer keeps the app it has.")).kind(MessageDialogKind::Warning).blocking_show();
            boot(app.clone());
            true
        }
    }
}

/// Find the version to run and install it in the background. Ok(None): nothing new (or offered already, when quiet).
fn prepare_update(app: &AppHandle, quiet: bool) -> Result<Option<String>, String> {
    let s = shell(app);
    let mut st = ShellState::load(&s.paths);
    let Some(channel) = st.channel.clone() else { return Ok(None) };
    loop {
        let target = target(&st, &channel)?;
        if st.needs_newer_app(&target) && st.current.as_deref() != Some(target.as_str()) {
            if !quiet {
                dialog(app, NEEDS_NEWER_APP).kind(MessageDialogKind::Warning).blocking_show();
            }
            return Ok(None);
        }
        if st.current.as_deref() == Some(target.as_str()) {
            if !quiet {
                let text = if st.follows_server().as_deref() == Some(target.as_str()) {
                    "This computer runs the same version as the lab's server.".to_string()
                } else {
                    format!("You have the newest {channel} version.")
                };
                dialog(app, text).blocking_show();
            }
            return Ok(None);
        }
        if quiet && lock(&s.offered).as_deref() == Some(target.as_str()) {
            return Ok(None);
        }
        let had_failed = st.failed.is_some();
        if st.failed_before(&target) {
            if quiet {
                return Ok(None); // it didn't start here: asked for, it is offered again (Check for updates…)
            }
        } else if had_failed {
            st.save(&s.paths)?; // another version is wanted now: the one that didn't start is forgotten
        }
        if install_or_set_aside(app, &mut st, &target, &|t| note(app, t))? {
            *lock(&s.offered) = Some(target.clone());
            return Ok(Some(target));
        }
    }
}
