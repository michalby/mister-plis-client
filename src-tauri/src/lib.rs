//! MISTER PLIS on a Mac or Windows computer: this app holds Python, keeps MISTER PLIS's code up to date from GitHub
//! (stable or beta), runs it on this computer only and shows it in its window: connected to the lab's server
//! (`role = "client"`, in `instance/`) or on its own (`role = "standalone"`, in `instance-standalone/`). MISTER PLIS
//! itself syncs; this app only starts, stops and updates it. See README.md, and docs/CLIENT.md in mister-plis.

mod appupdate;
mod code;
mod paths;
mod proc;
mod runtime;
mod server;
mod state;
mod status;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{AppHandle, Emitter, Manager, RunEvent, Url, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use paths::Paths;
use server::Running;
use state::{ShellState, CHANNELS, MODES};

const READY_FIRST: Duration = Duration::from_secs(180); // the first start of a version compiles its Python files
const READY: Duration = Duration::from_secs(90);

/// Said when a version of MISTER PLIS doesn't support this app's SHELL_API (docs/CLIENT.md in mister-plis).
const NEEDS_NEWER_APP: &str = "This version of MISTER PLIS needs a newer MISTER PLIS app. Check for updates… in the \
menu of the MISTER PLIS icon installs the newest app when there is one; or ask whoever runs the lab's server for the \
newest installer and install it over this one. Nothing on this computer is lost. Until then this computer keeps the \
version it had.";

/// Said when the mode is standalone and the version's /api/version has no "standalone" among its `roles`.
const NO_STANDALONE: &str = "This version of MISTER PLIS can't run on its own yet. Choose Beta, or wait for the next \
Stable version, or use it connected to a lab's server: both are in the menu of the MISTER PLIS icon.";

struct Shell {
    paths: Paths,
    resources: PathBuf,
    running: Mutex<Option<Running>>,
    /// the process id of a MISTER PLIS started but not answering yet: Quit stops it too
    starting: Mutex<Option<u32>>,
    /// installing or starting a version (one at a time)
    busy: Mutex<bool>,
    /// the version already offered without being asked (once each, not at every status check)
    offered: Mutex<Option<String>>,
    /// the same for a new version of the app itself (appupdate.rs)
    offered_app: Mutex<Option<String>>,
    /// The window's own setup page, as it opened: tauri://localhost on a built Mac app, Tauri's dev server under
    /// `tauri dev` (where tauri://localhost holds no pages)
    own_page: Option<tauri::Url>,
}

fn shell(app: &AppHandle) -> tauri::State<'_, Shell> {
    app.state::<Shell>()
}

/// How to reach the MISTER PLIS that runs, if one does. The lock is let go at once: a request to it (a sync takes up
/// to 30 s) must never hold up Quit, a restart or the status check.
fn link(app: &AppHandle) -> Option<server::Link> {
    shell(app).running.lock().unwrap().as_ref().map(|r| r.link.clone())
}

/// A line on the setup page while MISTER PLIS is being prepared.
fn progress(app: &AppHandle, text: &str) {
    note(app, text);
    let _ = app.emit("progress", json!({ "text": text }));
}

/// Keep what the app did in logs/client-app-shell.log too: the window's lines are gone once MISTER PLIS shows.
fn note(app: &AppHandle, text: &str) {
    use std::io::Write;
    let log = shell(app).paths.logs().join("client-app-shell.log");
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(f, "{when} {}", text.replace('\n', " "));
    }
}

fn fail(app: &AppHandle, text: &str) {
    note(app, text);
    let _ = app.emit("failed", json!({ "text": text }));
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

// ---- the window -----------------------------------------------------------------------------------------------------

/// The main window, built here rather than from tauri.conf.json ("create": false) so it can open new windows and save
/// files: a webview with no handler for them drops both, so a PDF (opened in a new tab, target="_blank") and an Excel
/// or CSV file (a download) never appeared.
fn build_main(app: &AppHandle) -> tauri::Result<()> {
    let conf = app.config().app.windows.iter().find(|w| w.label == "main").cloned().expect("the main window's setup");
    let opener = app.clone();
    let revealer = app.clone();
    let saving: std::sync::Arc<Mutex<Option<PathBuf>>> = Default::default();
    WebviewWindowBuilder::from_config(app, &conf)?
        // MISTER PLIS's own pages (a PDF, a printout) open in a window of their own, as a new tab would in a browser;
        // an address elsewhere (GitHub, a producer's page) opens in the computer's browser
        .on_new_window(move |url, _| {
            if is_outside(&url) {
                let _ = opener.opener().open_url(url.as_str(), None::<&str>);
                NewWindowResponse::Deny
            } else {
                NewWindowResponse::Allow
            }
        })
        // a file to download goes to Downloads (a number added rather than one overwritten) and is shown there
        .on_download(move |_, event| {
            match event {
                DownloadEvent::Requested { destination, .. } => {
                    *saving.lock().unwrap() = Some(destination.clone());
                }
                DownloadEvent::Finished { path, success, .. } => {
                    let path = path.or_else(|| saving.lock().unwrap().take()); // a Mac doesn't say where it went
                    if let (true, Some(p)) = (success, path) {
                        let _ = revealer.opener().reveal_item_in_dir(p);
                    }
                }
                _ => {}
            }
            true
        })
        .build()?;
    Ok(())
}

/// An address that isn't MISTER PLIS on this computer (127.0.0.1) nor the page's own (about:blank, blob:, data:).
fn is_outside(url: &Url) -> bool {
    match url.scheme() {
        "http" | "https" => !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")),
        "about" | "blob" | "data" => false,
        _ => true, // mailto: and the like: the computer's own program
    }
}

// ---- what the setup page asks -------------------------------------------------------------------------------------

#[tauri::command]
fn shell_info(app: AppHandle) -> serde_json::Value {
    let s = shell(&app);
    let st = ShellState::load(&s.paths);
    json!({
        "channel": st.channel, "mode": st.mode, "current": st.current, "version": env!("CARGO_PKG_VERSION"),
        "repo": code::repo(), "folder": s.paths.root.display().to_string(),
    })
}

/// For Settings → You → Updates in the MISTER PLIS pages: the app's version, the channel, the commit running, and
/// whether the version follows the lab's server (then there is nothing to choose: it comes by itself).
#[tauri::command]
fn updates_info(app: AppHandle) -> serde_json::Value {
    let s = shell(&app);
    let st = ShellState::load(&s.paths);
    json!({
        "app_version": env!("CARGO_PKG_VERSION"), "channel": st.channel, "mode": st.mode.clone().unwrap_or_else(|| "connected".into()),
        "current": st.current, "follows_server": st.follows_server().is_some(), "busy": *s.busy.lock().unwrap(),
        "app_updates": appupdate::configured(&app),
    })
}

/// Check for updates from the MISTER PLIS pages: the same as the icon's menu (its dialogs say what was found, and ask
/// before restarting): a new app first, then MISTER PLIS's code. Returns at once.
#[tauri::command]
fn check_for_updates(app: AppHandle) {
    std::thread::spawn(move || check_updates(&app, false));
}

/// The first start's choices: the channel, and the mode (connected to a lab's server, or on its own).
#[tauri::command]
fn choose_channel(app: AppHandle, channel: String, mode: Option<String>) -> Result<(), String> {
    if !CHANNELS.contains(&channel.as_str()) {
        return Err("Choose stable or beta.".into());
    }
    let mode = mode.unwrap_or_else(|| "connected".into());
    if !MODES.contains(&mode.as_str()) {
        return Err("Choose with a lab's server or on its own.".into());
    }
    let s = shell(&app);
    let mut st = ShellState::load(&s.paths);
    st.channel = Some(channel);
    st.mode = Some(mode);
    st.save(&s.paths)?;
    s.paths.set_standalone(st.standalone());
    refresh_menu(&app);
    boot(app);
    Ok(())
}

#[tauri::command]
fn boot(app: AppHandle) {
    std::thread::spawn(move || {
        let r = start_flow(&app);
        refresh_menu(&app); // whether it follows the lab's server may have changed (a server commit not on GitHub)
        match r {
            Err(e) if e == NO_STANDALONE => {
                // too old to run on its own: the first start's choices again, rather than only "Try again"
                note(&app, &e);
                let _ = app.emit("need-channel", json!({ "text": e }));
            }
            Err(e) => fail(&app, &e),
            Ok(()) => {}
        }
    });
}

#[tauri::command]
fn open_folder(app: AppHandle) {
    let folder = shell(&app).paths.logs();
    let _ = app.opener().open_path(folder.display().to_string(), None::<&str>);
}

// ---- starting ------------------------------------------------------------------------------------------------------

/// Python ready, the newest code of the channel installed (when GitHub can be reached), MISTER PLIS started and shown.
fn start_flow(app: &AppHandle) -> Result<(), String> {
    let s = shell(app);
    {
        let mut busy = s.busy.lock().unwrap();
        if *busy {
            return Ok(());
        }
        *busy = true;
    }
    let result = (|| {
        if s.running.lock().unwrap().is_some() {
            return Ok(());
        }
        runtime::ensure(&s.paths, &s.resources, &|t| progress(app, t))?;
        let mut st = ShellState::load(&s.paths);
        let Some(channel) = st.channel.clone() else {
            let _ = app.emit("need-channel", json!({}));
            return Ok(());
        };
        progress(app, "Looking for the newest version…");
        let switched = match wanted(&st, &channel) {
            Ok(latest) => install_and_switch(app, &mut st, &latest)?,
            Err(e) if st.current.is_some() => {
                progress(app, &format!("{e} Starting the version this computer has."));
                false
            }
            Err(e) if e == NEEDS_NEWER_APP => return Err(e),
            Err(e) => return Err(format!("{e}\n\nThe first start needs the internet, to download MISTER PLIS.")),
        };
        start_current(app, &mut st, switched)
    })();
    *s.busy.lock().unwrap() = false;
    result
}

/// The version to run: the one the lab's server runs, once MISTER PLIS has heard it at a sync (a client is then never
/// older or newer than its server); before that, the newest of the channel.
fn wanted(st: &ShellState, channel: &str) -> Result<String, String> {
    let target = match st.follows_server() {
        Some(commit) => commit,
        None => code::latest_commit(channel)?,
    };
    if st.needs_newer_app(&target) {
        // found not to support this app: keep the version this computer has until the app is updated
        return st.current.clone().ok_or_else(|| NEEDS_NEWER_APP.to_string());
    }
    Ok(target)
}

/// Install `latest` if it isn't the current version; returns whether the current version changed.
fn install_and_switch(app: &AppHandle, st: &mut ShellState, latest: &str) -> Result<bool, String> {
    let s = shell(app);
    st.latest = Some(latest.to_string());
    if st.current.as_deref() == Some(latest) && code::is_installed(&s.paths, latest) {
        st.save(&s.paths)?;
        return Ok(false);
    }
    match code::install(&s.paths, latest, &|t| progress(app, t)) {
        Ok(()) => {
            if st.current.as_deref() != Some(latest) {
                st.previous = st.current.take();
                st.current = Some(latest.to_string());
            }
            st.save(&s.paths)?;
            Ok(true)
        }
        Err(e) if st.follows_server().as_deref() == Some(latest) => {
            // the server runs code GitHub doesn't have (not pushed yet): follow the channel until the server changes
            st.unavailable = Some(latest.to_string());
            st.save(&s.paths)?;
            let channel = st.channel.clone().unwrap_or_else(|| "stable".into());
            progress(app, &format!("The lab's server's version couldn't be downloaded ({e}); taking the newest {channel} version."));
            match code::latest_commit(&channel) {
                Ok(next) => install_and_switch(app, st, &next),
                Err(_) if st.current.is_some() => Ok(false),
                Err(e2) => Err(e2),
            }
        }
        Err(e) if st.current.is_some() => {
            progress(app, &format!("The new version couldn't be installed ({e}); starting the one this computer has."));
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Start the current version; a version that was just installed and doesn't start gives way to the one before, and
/// so does one that doesn't support this app (SHELL_API), with a word to update the app.
fn start_current(app: &AppHandle, st: &mut ShellState, just_switched: bool) -> Result<(), String> {
    let s = shell(app);
    let commit = st.current.clone().ok_or("No version of MISTER PLIS is installed yet.")?;
    progress(app, "Starting MISTER PLIS…");
    let e = match launch(app, &commit, if just_switched { READY_FIRST } else { READY }) {
        Ok(()) => {
            let keep: Vec<&str> = [st.current.as_deref(), st.previous.as_deref()].into_iter().flatten().collect();
            code::prune(&s.paths, &keep);
            return Ok(());
        }
        Err(Launch::NoStandalone) => return Err(NO_STANDALONE.into()), // the one before is older still
        Err(e) => e,
    };
    let too_new = matches!(e, Launch::NeedsNewerApp);
    if too_new {
        st.too_new = Some(commit.clone());
        st.too_new_for = Some(env!("CARGO_PKG_VERSION").to_string());
        st.save(&s.paths)?;
    }
    let back = st.previous.clone().filter(|p| *p != commit && code::is_installed(&s.paths, p));
    let Some(back) = back.filter(|_| just_switched || too_new) else { return Err(e.text()) };
    progress(app, if too_new {
        "This version of MISTER PLIS needs a newer app; going back to the one before."
    } else {
        "The new version didn't start; going back to the one before."
    });
    std::mem::swap(&mut st.current, &mut st.previous);
    st.save(&s.paths)?;
    launch(app, &back, READY).map_err(|e2| format!("{}\n\n{}", e.text(), e2.text()))?;
    if too_new {
        if appupdate::configured(app) {
            // a newer app may be out already: offered at once (once the start is over: it needs MISTER PLIS stopped)
            let app2 = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                if !offer_app_update(&app2, false, true) {
                    app2.dialog().message(NEEDS_NEWER_APP).title("MISTER PLIS").kind(MessageDialogKind::Warning).show(|_| {});
                }
            });
        } else {
            app.dialog().message(NEEDS_NEWER_APP).title("MISTER PLIS").kind(MessageDialogKind::Warning).show(|_| {});
        }
    }
    Ok(())
}

/// Why a version didn't start.
enum Launch {
    Failed(String),
    /// it started, but its /api/version `shell_api` doesn't name this app's SHELL_API
    NeedsNewerApp,
    /// on its own, but its /api/version `roles` don't name "standalone" (too old: not the app's fault)
    NoStandalone,
}

impl Launch {
    fn text(&self) -> String {
        match self {
            Launch::Failed(e) => e.clone(),
            Launch::NeedsNewerApp => NEEDS_NEWER_APP.into(),
            Launch::NoStandalone => NO_STANDALONE.into(),
        }
    }
}

fn launch(app: &AppHandle, commit: &str, timeout: Duration) -> Result<(), Launch> {
    let s = shell(app);
    if s.running.lock().unwrap().is_some() {
        return Ok(()); // one MISTER PLIS per folder: never a second beside the one running
    }
    let began = std::time::Instant::now();
    let mut r = server::start(&s.paths, commit).map_err(Launch::Failed)?;
    *s.starting.lock().unwrap() = Some(r.child.id());
    let ready = server::wait_ready(&mut r, &s.paths, timeout);
    *s.starting.lock().unwrap() = None;
    match ready {
        Err(e) => {
            server::kill(&mut r);
            return Err(Launch::Failed(e));
        }
        Ok(version) if !server::supports_this_app(&version) => {
            note(app, &format!("MISTER PLIS {} doesn't support this app's SHELL_API {}", &commit[..7.min(commit.len())], server::SHELL_API));
            let _ = server::stop(r, true);
            return Err(Launch::NeedsNewerApp);
        }
        Ok(version) if s.paths.standalone() && !server::supports_standalone(&version) => {
            note(app, &format!("MISTER PLIS {} can't run on its own (no \"standalone\" in its roles)", &commit[..7.min(commit.len())]));
            let _ = server::stop(r, true);
            return Err(Launch::NoStandalone);
        }
        Ok(_) => {}
    }
    note(app, &format!("MISTER PLIS {} ready after {:.1} s", &commit[..7.min(commit.len())], began.elapsed().as_secs_f32()));
    let url = r.window_url();
    *s.running.lock().unwrap() = Some(r);
    if code::commit_date(&s.paths, commit).is_none() {
        // a version installed by an app before 0.4.0: its date, for MISTER PLIS's next start
        let (paths, c) = (s.paths.clone(), commit.to_string());
        std::thread::spawn(move || code::remember_date(&paths, &c));
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.navigate(url.parse().map_err(|e| Launch::Failed(format!("{e}")))?);
    }
    Ok(())
}

/// Stop a MISTER PLIS that was started but hasn't answered yet (the app quits meanwhile).
fn stop_starting(app: &AppHandle) {
    if let Some(pid) = shell(app).starting.lock().unwrap().take() {
        note(app, "Stopping the MISTER PLIS that was still starting");
        server::kill_pid(pid);
    }
}

/// Stop MISTER PLIS (asking first when a job still runs); false when the person chose to wait.
fn stop_app(app: &AppHandle, why: &str) -> bool {
    let s = shell(app);
    stop_starting(app);
    let Some(r) = s.running.lock().unwrap().take() else { return true };
    let began = std::time::Instant::now();
    match server::stop(r, false) {
        Ok(()) => {
            note(app, &format!("MISTER PLIS stopped after {:.1} s", began.elapsed().as_secs_f32()));
            true
        }
        Err((r, _)) => {
            let go = app
                .dialog()
                .message(format!("A job is still running in MISTER PLIS. {why} anyway? The job is stopped."))
                .title("MISTER PLIS")
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom("Stop it".into(), "Wait".into()))
                .blocking_show();
            if go {
                let _ = server::stop(r, true);
                true
            } else {
                *s.running.lock().unwrap() = Some(r);
                false
            }
        }
    }
}

// ---- updates and channels (the menu) -------------------------------------------------------------------------------

/// First a new version of the app itself (`offer_app_update`), then the version of MISTER PLIS this computer should
/// run (`wanted`): it is downloaded and installed beside the running one while MISTER PLIS keeps working, then the
/// person is asked to restart with it. `quiet`: started by the app itself (the daily check, or the lab's server running
/// a new version), so nothing is said unless there is something new, and each version is offered once.
fn check_updates(app: &AppHandle, quiet: bool) {
    if offer_app_update(app, quiet, false) {
        return; // the app is being replaced, or the person chose to wait for a job: the code can wait too
    }
    let s = shell(app);
    let say = |text: String| {
        if !quiet {
            app.dialog().message(text).title("MISTER PLIS").blocking_show();
        }
    };
    {
        let mut busy = s.busy.lock().unwrap();
        if *busy {
            drop(busy);
            say("MISTER PLIS is being installed or started; try again in a moment.".into());
            return;
        }
        *busy = true;
    }
    let found = prepare_update(app, quiet);
    *s.busy.lock().unwrap() = false;
    refresh_menu(app);
    let (mut st, target) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return,
        Err(e) => return say(e),
    };
    let from_server = st.follows_server().as_deref() == Some(target.as_str());
    let question = if from_server {
        format!("The lab's server now runs a new version of MISTER PLIS ({}). It is ready on this computer too: restart MISTER PLIS with it now?", &target[..7])
    } else {
        format!("A new {} version of MISTER PLIS is ready ({}). Restart MISTER PLIS with it now?", st.channel.clone().unwrap_or_default(), &target[..7])
    };
    let ok = app
        .dialog()
        .message(question)
        .title("MISTER PLIS")
        .buttons(MessageDialogButtons::OkCancelCustom("Restart now".into(), "Later".into()))
        .blocking_show();
    if !ok || !stop_app(app, "Restart") {
        return; // it is installed: the next start of the app runs it
    }
    // busy until it runs again: the setup page shown meanwhile asks to start MISTER PLIS too (boot), and must not start
    // a second one on the same folder
    *s.busy.lock().unwrap() = true;
    show_setup_page(app);
    let app2 = app.clone();
    std::thread::spawn(move || {
        let r = install_and_switch(&app2, &mut st, &target).and_then(|switched| start_current(&app2, &mut st, switched));
        *shell(&app2).busy.lock().unwrap() = false;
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
fn offer_app_update(app: &AppHandle, quiet: bool, only_app: bool) -> bool {
    let s = shell(app);
    let skip = if quiet { s.offered_app.lock().unwrap().clone() } else { None };
    let ready = match appupdate::find(app, skip.as_deref()) {
        Ok(Some(r)) => r,
        Ok(None) => return false,
        Err(e) => {
            note(app, &e); // the check of MISTER PLIS's code goes on, and says so when GitHub can't be reached
            return false;
        }
    };
    *s.offered_app.lock().unwrap() = Some(ready.version().to_string());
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
    let ok = app
        .dialog()
        .message(text)
        .title("MISTER PLIS")
        .buttons(MessageDialogButtons::OkCancelCustom("Install and restart".into(), "Later".into()))
        .blocking_show();
    if !ok {
        return only_app; // not now: offered again at the next start of the app
    }
    {
        let mut busy = s.busy.lock().unwrap();
        if *busy {
            drop(busy);
            app.dialog().message("MISTER PLIS is being installed or started; try again in a moment.").title("MISTER PLIS").blocking_show();
            return true;
        }
        *busy = true; // nothing may start MISTER PLIS while the app is replaced
    }
    if !stop_app(app, "Update") {
        *s.busy.lock().unwrap() = false;
        return true;
    }
    note(app, &format!("Installing the MISTER PLIS app {}", ready.version()));
    show_setup_page(app);
    progress(app, "Installing the new version of the app…");
    match ready.install() {
        // Windows' installer has taken over and ended this process already; a Mac's app was replaced in place
        Ok(()) => app.restart(),
        Err(e) => {
            *s.busy.lock().unwrap() = false;
            note(app, &e);
            app.dialog().message(format!("{e}\n\nThis computer keeps the app it has.")).title("MISTER PLIS").kind(MessageDialogKind::Warning).blocking_show();
            boot(app.clone());
            true
        }
    }
}

/// Back to the app's own setup page while MISTER PLIS restarts (the app's own pages: tauri://localhost, on Windows
/// http://tauri.localhost; Tauri's dev server under `tauri dev`).
fn show_setup_page(app: &AppHandle) {
    show_main(app);
    if let Some(w) = app.get_webview_window("main") {
        let own = if cfg!(windows) { "http://tauri.localhost/index.html" } else { "tauri://localhost/index.html" };
        let page = shell(app).own_page.clone().unwrap_or_else(|| own.parse().unwrap());
        let _ = w.navigate(page);
    }
}

/// Find the version to run and install it in the background. Ok(None): nothing new (or offered already, when quiet).
fn prepare_update(app: &AppHandle, quiet: bool) -> Result<Option<(ShellState, String)>, String> {
    let s = shell(app);
    let mut st = ShellState::load(&s.paths);
    let Some(channel) = st.channel.clone() else { return Ok(None) };
    loop {
        let raw = match st.follows_server() {
            Some(c) => c,
            None => code::latest_commit(&channel)?,
        };
        if st.needs_newer_app(&raw) && st.current.as_deref() != Some(raw.as_str()) {
            if !quiet {
                app.dialog().message(NEEDS_NEWER_APP).title("MISTER PLIS").kind(MessageDialogKind::Warning).blocking_show();
            }
            return Ok(None);
        }
        let target = raw;
        let from_server = st.follows_server().as_deref() == Some(target.as_str());
        if st.current.as_deref() == Some(target.as_str()) {
            if !quiet {
                let text = if from_server {
                    "This computer runs the same version as the lab's server.".to_string()
                } else {
                    format!("You have the newest {channel} version.")
                };
                app.dialog().message(text).title("MISTER PLIS").blocking_show();
            }
            return Ok(None);
        }
        if quiet && s.offered.lock().unwrap().as_deref() == Some(target.as_str()) {
            return Ok(None);
        }
        match code::install(&s.paths, &target, &|_| {}) {
            Ok(()) => {
                *s.offered.lock().unwrap() = Some(target.clone());
                return Ok(Some((st, target)));
            }
            Err(_) if from_server => {
                // not on GitHub (the server runs code not pushed yet): the channel, until the server changes
                st.unavailable = Some(target);
                st.save(&s.paths)?;
            }
            Err(e) => return Err(e),
        }
    }
}

fn set_channel(app: &AppHandle, channel: &str) {
    let s = shell(app);
    let mut st = ShellState::load(&s.paths);
    st.channel = Some(channel.to_string());
    let _ = st.save(&s.paths);
    refresh_menu(app);
    let app2 = app.clone();
    std::thread::spawn(move || check_updates(&app2, false));
}

/// Connected ⇄ on its own, after asking: each mode has its own instance folder, so nothing is lost and the other
/// mode's data waits as it was. MISTER PLIS stops (asking first when a job runs) and starts again in the other mode.
fn switch_mode(app: &AppHandle) {
    let s = shell(app);
    let to_standalone = !ShellState::load(&s.paths).standalone();
    let question = if to_standalone {
        "Use MISTER PLIS on its own, without a lab server?\n\nOn its own it has its own data: no jobs from the lab's \
         server, no sign-in. The reagents and consumables can sync with GitHub (MISTER PLIS → Settings).\n\nNothing \
         is lost: what is here now waits, as it is, until you use it with the lab's server again."
    } else {
        "Use MISTER PLIS with a lab's server?\n\nConnected, it has its own data, synced with the lab's server (you \
         sign in to it if you haven't yet).\n\nNothing is lost: what you made on its own waits, as it is, until you \
         use it on its own again."
    };
    let ok = app
        .dialog()
        .message(question)
        .title("MISTER PLIS")
        .buttons(MessageDialogButtons::OkCancelCustom("Switch".into(), "Cancel".into()))
        .blocking_show();
    if !ok {
        return;
    }
    {
        let mut busy = s.busy.lock().unwrap();
        if *busy {
            drop(busy);
            app.dialog().message("MISTER PLIS is being installed or started; try again in a moment.").title("MISTER PLIS").blocking_show();
            return;
        }
        *busy = true; // the setup page shown meanwhile must not start MISTER PLIS in the mode it is leaving
    }
    if !stop_app(app, "Switch") {
        *s.busy.lock().unwrap() = false;
        return;
    }
    let mut st = ShellState::load(&s.paths);
    st.mode = Some(if to_standalone { "standalone" } else { "connected" }.into());
    let saved = st.save(&s.paths);
    s.paths.set_standalone(st.standalone());
    note(app, if to_standalone { "Switched to MISTER PLIS on its own" } else { "Switched to MISTER PLIS with a lab's server" });
    refresh_menu(app);
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some("MISTER PLIS"));
    }
    show_setup_page(app);
    *s.busy.lock().unwrap() = false;
    if let Err(e) = saved {
        fail(app, &e);
        return;
    }
    boot(app.clone());
}

// ---- the menu bar / tray icon --------------------------------------------------------------------------------------

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let st = ShellState::load(&shell(app).paths);
    let standalone = st.standalone();
    // while paired, the version is the lab's server's: the channel has no effect then, so it can't be chosen
    let follows = st.follows_server().is_some();
    let channel = st.channel.unwrap_or_default();
    let login = app.autolaunch().is_enabled().unwrap_or(false);
    let open = MenuItem::with_id(app, "open", "Open MISTER PLIS", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Sync now", true, None::<&str>)?;
    let server = MenuItem::with_id(app, "server", "Open the lab's server in the browser", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let updates = MenuItem::with_id(app, "updates", "Check for updates…", true, None::<&str>)?;
    let stable = CheckMenuItem::with_id(app, "ch-stable", "Stable versions", !follows, channel == "stable", None::<&str>)?;
    let beta = CheckMenuItem::with_id(app, "ch-beta", "Beta versions (testing)", !follows, channel == "beta", None::<&str>)?;
    let follow_note = MenuItem::with_id(app, "follows", "Versions follow the lab's server", false, None::<&str>)?;
    let mode_text = if standalone { "Use with a lab's server…" } else { "Use on its own…" };
    let mode = MenuItem::with_id(app, "mode", mode_text, true, None::<&str>)?;
    let login = CheckMenuItem::with_id(app, "login", "Start at login", true, login, None::<&str>)?;
    let logs = MenuItem::with_id(app, "logs", "Show the log files", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit MISTER PLIS", true, None::<&str>)?;
    let mut items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = vec![&open, &sync];
    if !standalone {
        items.push(&server); // on its own there is no lab server to open
    }
    items.extend([&sep1 as &dyn tauri::menu::IsMenuItem<tauri::Wry>, &updates]);
    if follows {
        items.push(&follow_note);
    }
    items.extend([&stable as &dyn tauri::menu::IsMenuItem<tauri::Wry>, &beta, &mode, &login, &logs, &sep2, &quit]);
    Menu::with_items(app, &items)
}

fn refresh_menu(app: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), build_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    let app = app.clone();
    match id {
        "open" => show_main(&app),
        "sync" => {
            std::thread::spawn(move || {
                if let Some(l) = link(&app) {
                    let _ = server::api(&l, "POST", "/api/client/sync", None);
                }
            });
        }
        "server" => {
            let address = link(&app)
                .and_then(|l| server::api(&l, "GET", "/api/client/status", None).ok())
                .and_then(|v| v.get("server").and_then(|a| a.as_str()).map(String::from))
                .filter(|a| !a.is_empty());
            match address {
                Some(a) => {
                    let _ = app.opener().open_url(a, None::<&str>);
                }
                None => {
                    app.dialog().message("This computer isn't connected to a lab server yet: MISTER PLIS → Lab server.")
                        .title("MISTER PLIS").show(|_| {});
                }
            }
        }
        "updates" => {
            std::thread::spawn(move || check_updates(&app, false));
        }
        "mode" => {
            std::thread::spawn(move || switch_mode(&app));
        }
        "ch-stable" => set_channel(&app, "stable"),
        "ch-beta" => set_channel(&app, "beta"),
        "login" => {
            let al = app.autolaunch();
            let _ = if al.is_enabled().unwrap_or(false) { al.disable() } else { al.enable() };
            refresh_menu(&app);
        }
        "logs" => open_folder(app.clone()),
        "quit" => {
            std::thread::spawn(move || {
                if stop_app(&app, "Quit") {
                    app.exit(0);
                }
            });
        }
        _ => {}
    }
}

/// Remember which commit the lab's server runs (MISTER PLIS hears it at each sync), and bring it when it is new.
fn follow_server(app: &AppHandle, status: &serde_json::Value) {
    let s = shell(app);
    if s.paths.standalone() {
        return; // no lab server; its commit, remembered from before, waits for the connected mode
    }
    let paired = status.get("paired").and_then(|v| v.as_bool()).unwrap_or(false);
    let commit = status
        .get("server_commit")
        .and_then(|v| v.as_str())
        .map(|c| c.trim().to_lowercase())
        .filter(|c| paired && code::is_commit(c));
    let mut st = ShellState::load(&s.paths);
    if st.server_commit != commit {
        let was = st.follows_server().is_some();
        st.server_commit = commit;
        let _ = st.save(&s.paths);
        if st.follows_server().is_some() != was {
            refresh_menu(app); // the channel can be chosen only while the app doesn't follow the server
        }
    }
    if let Some(c) = st.follows_server() {
        let new = st.current.as_deref() != Some(c.as_str())
            && !st.needs_newer_app(&c)
            && s.offered.lock().unwrap().as_deref() != Some(c.as_str());
        if new && !*s.busy.lock().unwrap() {
            let app2 = app.clone();
            std::thread::spawn(move || check_updates(&app2, true));
        }
    }
}

/// Every 15 seconds: the status line under the icon (status.rs: what waits, away from the lab's server, changes that
/// need a look, a sync that stopped), and the computer's own notifications: what MISTER PLIS has for the person
/// (`/api/client/notifications`, as they chose on Settings → You), or, from an older MISTER PLIS without it, one when
/// jobs that ran on the lab's server have come back.
fn watch_status(app: AppHandle) {
    let mut was_waiting: Option<u64> = None;
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(15));
        let Some(l) = link(&app) else { continue };
        let Some(st) = server::api(&l, "GET", "/api/client/status", None).ok() else { continue };
        follow_server(&app, &st);
        let feed = match server::api(&l, "GET", "/api/client/notifications", None) {
            Ok(v) => {
                for (title, body) in status::notifications(&v) {
                    let _ = app.notification().builder().title(title).body(body).show();
                }
                true
            }
            Err((404, _)) => false, // a MISTER PLIS from before 0.42.0
            Err(_) => true,         // not paired yet, say: nothing to say
        };
        let waiting_now = st.get("waiting").and_then(|v| v.as_u64()).unwrap_or(0);
        if let (false, Some(before)) = (feed, was_waiting) {
            if waiting_now < before {
                let n = before - waiting_now;
                let body = if n == 1 {
                    "A job that ran on the lab's server is back: Jobs & results.".to_string()
                } else {
                    format!("{n} jobs that ran on the lab's server are back: Jobs & results.")
                };
                let _ = app.notification().builder().title("MISTER PLIS").body(body).show();
            }
        }
        was_waiting = Some(waiting_now);
        let line = status::line(&st);
        if let Some(tray) = app.tray_by_id("main") {
            let _ = tray.set_tooltip(Some(line));
        }
    });
}

// ---- the app -------------------------------------------------------------------------------------------------------

pub fn run() {
    let paths = Paths::new().expect("a folder for MISTER PLIS");
    paths.set_standalone(ShellState::load(&paths).standalone());
    let hidden = std::env::args().any(|a| a == "--hidden"); // started at login: only the icon
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![shell_info, choose_channel, boot, open_folder, updates_info, check_for_updates])
        .setup(move |app| {
            build_main(app.handle())?;
            let resources = app.path().resource_dir().unwrap_or_default();
            let own_page = app.get_webview_window("main").and_then(|w| w.url().ok());
            app.manage(Shell { paths: paths.clone(), resources, running: Mutex::new(None), starting: Mutex::new(None), busy: Mutex::new(false), offered: Mutex::new(None), offered_app: Mutex::new(None), own_page });
            let handle = app.handle().clone();
            let menu = build_menu(&handle)?;
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().expect("an icon"))
                .tooltip("MISTER PLIS")
                .menu(&menu)
                // a Mac's menu bar icon opens its menu on a click; on Windows a click on the tray icon opens the
                // window (a hidden window has no task bar button, and there is no Dock icon to click) and a right
                // click the menu, as Windows programs do
                .show_menu_on_left_click(!cfg!(windows))
                .on_tray_icon_event(|tray, event| {
                    if cfg!(windows) {
                        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                            show_main(tray.app_handle());
                        }
                    }
                })
                .on_menu_event(|app, event| on_menu(app, event.id.as_ref()))
                .build(app)?;
            if hidden {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
                boot(handle.clone()); // the page isn't open: start from here
            }
            // "Start at login" names the program by its path: written again at each start, so it follows the app when it
            // is moved or renamed (0.3.0: the program inside the app is "MISTER PLIS", no longer "mister-plis-client")
            let al = handle.autolaunch();
            if al.is_enabled().unwrap_or(false) {
                let _ = al.disable();
                let _ = al.enable();
            }
            watch_status(handle.clone());
            // a minute after the app opens (so a computer that runs it only now and then hears of new versions too),
            // then once a day: a new app first, then MISTER PLIS's code; nothing is said unless there is something new
            let h2 = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(60));
                loop {
                    check_updates(&h2, true);
                    std::thread::sleep(Duration::from_secs(24 * 3600));
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // closing the window keeps MISTER PLIS (and its sync) running; Quit is in the menu
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("MISTER PLIS couldn't start");
    app.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(app),
        // Quit from the Dock / the system (no exit code: not our own app.exit): stop MISTER PLIS first
        RunEvent::ExitRequested { api, code: None, .. } => {
            stop_starting(app);
            let s = shell(app);
            let running = s.running.lock().unwrap().take();
            if let Some(r) = running {
                api.prevent_exit();
                let app2 = app.clone();
                std::thread::spawn(move || {
                    let _ = server::stop(r, true);
                    app2.exit(0);
                });
            }
        }
        _ => {}
    });
}
