//! MISTER PLIS on a Mac or Windows computer: this app holds Python, keeps MISTER PLIS's code up to date from GitHub
//! (stable or beta), runs it on this computer only and shows it in its window: connected to the lab's server
//! (`role = "client"`, in `instance/`) or on its own (`role = "standalone"`, in `instance-standalone/`). MISTER PLIS
//! itself syncs; this app only starts, stops and updates it. See README.md, and docs/CLIENT.md in mister-plis.
//!
//! Here: the window, what the setup page asks, starting and stopping MISTER PLIS. The icon's menu and the status check
//! are in tray.rs, new versions (of MISTER PLIS's code and of the app) in update.rs.

mod appupdate;
mod code;
mod paths;
mod proc;
mod runtime;
mod server;
mod state;
mod status;
mod tray;
mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde_json::json;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{AppHandle, Emitter, Manager, RunEvent, Url, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::{DialogExt, MessageDialogBuilder, MessageDialogButtons, MessageDialogKind};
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

/// Why a start ended while the app quits (never shown: the app is gone).
const QUITTING: &str = "The app is quitting.";

struct Shell {
    paths: Paths,
    resources: PathBuf,
    running: Mutex<Option<Running>>,
    /// the process id of a MISTER PLIS started but not answering yet: Quit stops it too
    starting: Mutex<Option<u32>>,
    /// installing or starting a version (one at a time): taken with `Busy`
    busy: AtomicBool,
    /// the app quits: a start that ends now (stopped by Quit) neither goes back to the version before nor starts one
    quitting: AtomicBool,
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

/// A lock that a thread which panicked while holding it doesn't make unusable: what it guards stays valid (an
/// Option set or taken whole).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Installing or starting a version, one at a time: held while it lasts, and let go when it is dropped, however that
/// ends (an error, a panic).
struct Busy(AppHandle);

impl Busy {
    fn take(app: &AppHandle) -> Option<Busy> {
        let s = shell(app);
        s.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| Busy(app.clone()))
    }

    /// The same, saying so when something else is installing or starting MISTER PLIS.
    fn take_or_say(app: &AppHandle) -> Option<Busy> {
        let busy = Busy::take(app);
        if busy.is_none() {
            dialog(app, "MISTER PLIS is being installed or started; try again in a moment.").blocking_show();
        }
        busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        shell(&self.0).busy.store(false, Ordering::SeqCst);
    }
}

fn quitting(app: &AppHandle) -> bool {
    shell(app).quitting.load(Ordering::SeqCst)
}

/// A dialog of the app's own.
fn dialog(app: &AppHandle, text: impl Into<String>) -> MessageDialogBuilder<Wry> {
    app.dialog().message(text).title("MISTER PLIS")
}

/// A commit as people see it: its first 7 characters.
fn short(commit: &str) -> &str {
    &commit[..7.min(commit.len())]
}

/// How to reach the MISTER PLIS that runs, if one does. The lock is let go at once: a request to it (a sync takes up
/// to 30 s) must never hold up Quit, a restart or the status check.
fn link(app: &AppHandle) -> Option<server::Link> {
    lock(&shell(app).running).as_ref().map(|r| r.link.clone())
}

/// A line on the setup page while MISTER PLIS is being prepared.
fn progress(app: &AppHandle, text: &str) {
    note(app, text);
    let _ = app.emit("progress", json!({ "text": text }));
}

/// Keep what the app did in logs/client-app-shell.log too: the window's lines are gone once MISTER PLIS shows.
fn note(app: &AppHandle, text: &str) {
    write_note(&shell(app).paths, text);
}

fn write_note(paths: &Paths, text: &str) {
    use std::io::Write;
    let log = paths.logs().join("client-app-shell.log");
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
    let conf = app.config().app.windows.iter().find(|w| w.label == "main").cloned().ok_or(tauri::Error::WindowNotFound)?;
    with_page_handlers(WebviewWindowBuilder::from_config(app, &conf)?, app).build()?;
    Ok(())
}

/// What every window showing MISTER PLIS does (the main one, and one opened for a PDF or a printout): open new windows,
/// send addresses elsewhere to the computer's browser, and save downloads.
fn with_page_handlers<'a>(
    builder: WebviewWindowBuilder<'a, Wry, AppHandle>,
    app: &AppHandle,
) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    let opener = app.clone();
    let browser = app.clone();
    let revealer = app.clone();
    let saving: std::sync::Arc<Mutex<Option<PathBuf>>> = Default::default();
    builder
        // MISTER PLIS's own pages (a PDF, a printout) open in a window of their own, as a new tab would in a browser;
        // an address elsewhere (GitHub, a producer's page) opens in the computer's browser
        .on_new_window(move |url, features| {
            if is_outside(&url) {
                let _ = opener.opener().open_url(url.as_str(), None::<&str>);
                NewWindowResponse::Deny
            } else {
                open_page_window(&opener, &url, features)
            }
        })
        // the same for a plain link elsewhere: it would take the window over, with no way back to MISTER PLIS
        .on_navigation(move |url| {
            if is_outside(url) {
                let _ = browser.opener().open_url(url.as_str(), None::<&str>);
                false
            } else {
                true
            }
        })
        // a file to download goes to Downloads (a number added rather than one overwritten) and is shown there
        .on_download(move |_, event| {
            match event {
                DownloadEvent::Requested { destination, .. } => {
                    *lock(&saving) = Some(destination.clone());
                }
                DownloadEvent::Finished { path, success, .. } => {
                    let path = path.or_else(|| lock(&saving).take()); // a Mac doesn't say where it went
                    if let (true, Some(p)) = (success, path) {
                        let _ = revealer.opener().reveal_item_in_dir(p);
                    }
                }
                _ => {}
            }
            true
        })
}

/// A window for a page MISTER PLIS opens as a new tab (a PDF, a printout). On a Mac it is made here, on the opener's
/// settings (its cookies, so the page is let in), rather than as the webview's own bare window: this one has a title,
/// the same handlers as the main window, and closes for good.
fn open_page_window(app: &AppHandle, url: &Url, features: tauri::webview::NewWindowFeatures) -> NewWindowResponse<Wry> {
    if cfg!(not(target_os = "macos")) {
        return NewWindowResponse::Allow; // Windows' webview opens one of its own
    }
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    let label = format!("page-{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let builder = WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::External(url.clone()));
    let built = with_page_handlers(builder, app)
        .title("MISTER PLIS")
        .inner_size(900.0, 1000.0)
        .min_inner_size(400.0, 300.0)
        .window_features(features)
        .on_document_title_changed(|w, title| {
            let _ = w.set_title(if title.trim().is_empty() { "MISTER PLIS" } else { &title });
        })
        .build();
    match built {
        Ok(window) => NewWindowResponse::Create { window },
        Err(_) => NewWindowResponse::Deny,
    }
}

/// An address that isn't MISTER PLIS on this computer (127.0.0.1), the app's own setup page (tauri://localhost, on
/// Windows http://tauri.localhost; Tauri's dev server on localhost) nor the page's own (about:blank, blob:, data:).
fn is_outside(url: &Url) -> bool {
    match url.scheme() {
        "http" | "https" => !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "tauri.localhost")),
        "tauri" | "about" | "blob" | "data" => false,
        _ => true, // mailto: and the like: the computer's own program
    }
}

/// Back to the app's own setup page while MISTER PLIS restarts (the app's own pages: tauri://localhost, on Windows
/// http://tauri.localhost; Tauri's dev server under `tauri dev`).
fn show_setup_page(app: &AppHandle) {
    show_main(app);
    if let Some(w) = app.get_webview_window("main") {
        let own = if cfg!(windows) { "http://tauri.localhost/index.html" } else { "tauri://localhost/index.html" };
        if let Some(page) = shell(app).own_page.clone().or_else(|| own.parse().ok()) {
            let _ = w.navigate(page);
        }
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
        "current": st.current, "follows_server": st.follows_server().is_some(), "busy": s.busy.load(Ordering::SeqCst),
        "app_updates": appupdate::configured(&app),
    })
}

/// Check for updates from the MISTER PLIS pages: the same as the icon's menu (its dialogs say what was found, and ask
/// before restarting): a new app first, then MISTER PLIS's code. Returns at once.
#[tauri::command]
fn check_for_updates(app: AppHandle) {
    std::thread::spawn(move || update::check_updates(&app, false));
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
    tray::refresh_menu(&app);
    boot(app);
    Ok(())
}

#[tauri::command]
fn boot(app: AppHandle) {
    std::thread::spawn(move || {
        let r = start_flow(&app);
        tray::refresh_menu(&app); // whether it follows the lab's server may have changed (a server commit not on GitHub)
        match r {
            Err(e) if e == NO_STANDALONE => {
                // too old to run on its own: the first start's choices again, rather than only "Try again"
                note(&app, &e);
                let _ = app.emit("need-channel", json!({ "text": e }));
            }
            Err(_) if quitting(&app) => {}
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
    let Some(_busy) = Busy::take(app) else { return Ok(()) };
    let s = shell(app);
    if lock(&s.running).is_some() || quitting(app) {
        return Ok(());
    }
    runtime::ensure(&s.paths, &s.resources, &|t| progress(app, t))?;
    let mut st = ShellState::load(&s.paths);
    let Some(channel) = st.channel.clone() else {
        let _ = app.emit("need-channel", json!({}));
        return Ok(());
    };
    progress(app, "Looking for the newest version…");
    let switched = match update::wanted(&mut st, &channel) {
        Ok(latest) => update::install_and_switch(app, &mut st, &latest)?,
        Err(e) if st.current.is_some() => {
            progress(app, &format!("{e} Starting the version this computer has."));
            false
        }
        Err(e) if e == NEEDS_NEWER_APP => return Err(e),
        Err(e) => return Err(format!("{e}\n\nThe first start needs the internet, to download MISTER PLIS.")),
    };
    start_current(app, &mut st, switched)
}

/// Start the current version; a version that was just installed and doesn't start gives way to the one before (and is
/// remembered, so that it isn't switched to again by itself), and so does one that doesn't support this app
/// (SHELL_API), with a word to update the app.
fn start_current(app: &AppHandle, st: &mut ShellState, just_switched: bool) -> Result<(), String> {
    let s = shell(app);
    let commit = st.current.clone().ok_or("No version of MISTER PLIS is installed yet.")?;
    if !code::is_installed(&s.paths, &commit) {
        // made with the Python the app had before (it brought a new one), when GitHub couldn't be asked for anything
        // newer: its environment is made again (an error shows when it doesn't start)
        if let Err(e) = code::install(&s.paths, &commit, &|t| progress(app, t)) {
            note(app, &e);
        }
    }
    progress(app, "Starting MISTER PLIS…");
    let e = match launch(app, &commit, if just_switched { READY_FIRST } else { READY }) {
        Ok(()) => {
            if st.failed.as_deref() == Some(commit.as_str()) {
                st.failed = None; // asked for again (Check for updates…), and it starts now
                let _ = st.save(&s.paths);
            }
            let keep: Vec<&str> = [st.current.as_deref(), st.previous.as_deref()].into_iter().flatten().collect();
            code::prune(&s.paths, &keep);
            return Ok(());
        }
        Err(Launch::NoStandalone) => return Err(NO_STANDALONE.into()), // the one before is older still
        Err(e) => e,
    };
    if quitting(app) {
        return Err(QUITTING.into()); // stopped by Quit: not the version's fault, and nothing else starts
    }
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
    if !too_new {
        st.failed = Some(commit.clone()); // not tried again at each start, nor at each daily check
    }
    std::mem::swap(&mut st.current, &mut st.previous);
    st.save(&s.paths)?;
    launch(app, &back, READY).map_err(|e2| format!("{}\n\n{}", e.text(), e2.text()))?;
    if too_new {
        if appupdate::configured(app) {
            // a newer app may be out already: offered at once (once the start is over: it needs MISTER PLIS stopped)
            let app2 = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                if !update::offer_app_update(&app2, false, true) {
                    dialog(&app2, NEEDS_NEWER_APP).kind(MessageDialogKind::Warning).show(|_| {});
                }
            });
        } else {
            dialog(app, NEEDS_NEWER_APP).kind(MessageDialogKind::Warning).show(|_| {});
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
    if lock(&s.running).is_some() {
        return Ok(()); // one MISTER PLIS per folder: never a second beside the one running
    }
    let began = std::time::Instant::now();
    let mut tries = 0;
    let (r, version) = loop {
        tries += 1;
        let mut r = server::start(&s.paths, commit).map_err(Launch::Failed)?;
        *lock(&s.starting) = Some(r.child.id());
        // Quit may have come just before its process id was known: then it is stopped here
        let ready = if quitting(app) { Err(QUITTING.to_string()) } else { server::wait_ready(&mut r, &s.paths, timeout) };
        *lock(&s.starting) = None;
        match ready {
            Ok(version) => break (r, version),
            Err(e) => {
                server::kill(&mut r);
                if tries == 1 && !quitting(app) && server::port_taken(&r, &s.paths) {
                    note(app, "Another program took MISTER PLIS's port as it started; starting it on another one");
                    continue;
                }
                return Err(Launch::Failed(e));
            }
        }
    };
    if !server::supports_this_app(&version) {
        note(app, &format!("MISTER PLIS {} doesn't support this app's SHELL_API {}", short(commit), server::SHELL_API));
        let _ = server::stop(r, true);
        return Err(Launch::NeedsNewerApp);
    }
    if s.paths.standalone() && !server::supports_standalone(&version) {
        note(app, &format!("MISTER PLIS {} can't run on its own (no \"standalone\" in its roles)", short(commit)));
        let _ = server::stop(r, true);
        return Err(Launch::NoStandalone);
    }
    note(app, &format!("MISTER PLIS {} ready after {:.1} s", short(commit), began.elapsed().as_secs_f32()));
    let url = r.window_url();
    *lock(&s.running) = Some(r);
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
    if let Some(pid) = lock(&shell(app).starting).take() {
        note(app, "Stopping the MISTER PLIS that was still starting");
        server::kill_pid(pid);
    }
}

/// Stop MISTER PLIS (asking first when a job still runs); false when the person chose to wait.
fn stop_app(app: &AppHandle, why: &str) -> bool {
    let s = shell(app);
    stop_starting(app);
    let Some(r) = lock(&s.running).take() else { return true };
    let began = std::time::Instant::now();
    match server::stop(r, false) {
        Ok(()) => {
            note(app, &format!("MISTER PLIS stopped after {:.1} s", began.elapsed().as_secs_f32()));
            true
        }
        Err((r, _)) => {
            let go = dialog(app, format!("A job is still running in MISTER PLIS. {why} anyway? The job is stopped."))
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom("Stop it".into(), "Wait".into()))
                .blocking_show();
            if go {
                let _ = server::stop(r, true);
                true
            } else {
                *lock(&s.running) = Some(r);
                false
            }
        }
    }
}

/// Quit from the icon's menu: MISTER PLIS stops first (asking when a job runs), and nothing starts any more.
fn quit(app: &AppHandle) {
    shell(app).quitting.store(true, Ordering::SeqCst);
    if stop_app(app, "Quit") {
        app.exit(0);
    } else {
        shell(app).quitting.store(false, Ordering::SeqCst); // the person chose to wait for the job
    }
}

// ---- the app -------------------------------------------------------------------------------------------------------

pub fn run() {
    let paths = Paths::new();
    if let Ok(p) = &paths {
        p.set_standalone(ShellState::load(p).standalone());
    }
    let log_paths = paths.as_ref().ok().cloned();
    let hidden = std::env::args().any(|a| a == "--hidden"); // started at login: only the icon
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        // its own script would take every click on a link with target="_blank" (every PDF button) and ask the app to
        // open it in the computer's browser, which MISTER PLIS's pages (on 127.0.0.1) aren't let ask: nothing happened.
        // Without it the window's on_new_window decides (build_main).
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![shell_info, choose_channel, boot, open_folder, updates_info, check_for_updates])
        .setup(move |app| {
            let paths = match paths {
                Ok(p) => p,
                Err(e) => {
                    // no folder for MISTER PLIS: nothing can run, but the person is told why
                    let handle = app.handle().clone();
                    app.dialog()
                        .message(format!("MISTER PLIS can't start: {e}"))
                        .title("MISTER PLIS")
                        .kind(MessageDialogKind::Error)
                        .show(move |_| handle.exit(1));
                    return Ok(());
                }
            };
            build_main(app.handle())?;
            let resources = app.path().resource_dir().unwrap_or_default();
            let own_page = app.get_webview_window("main").and_then(|w| w.url().ok());
            app.manage(Shell {
                paths,
                resources,
                running: Mutex::new(None),
                starting: Mutex::new(None),
                busy: AtomicBool::new(false),
                quitting: AtomicBool::new(false),
                offered: Mutex::new(None),
                offered_app: Mutex::new(None),
                own_page,
            });
            let handle = app.handle().clone();
            let menu = tray::build_menu(&handle)?;
            let mut icon = TrayIconBuilder::with_id("main");
            icon = match app.default_window_icon().cloned() {
                Some(i) => icon.icon(i),
                None => icon.title("MISTER PLIS"), // a build without its icon: the name in the menu bar instead
            };
            icon.tooltip("MISTER PLIS")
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
                .on_menu_event(|app, event| tray::on_menu(app, event.id.as_ref()))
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
            tray::watch_status(handle.clone());
            // a minute after the app opens (so a computer that runs it only now and then hears of new versions too),
            // then once a day: a new app first, then MISTER PLIS's code; nothing is said unless there is something new
            let h2 = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(60));
                loop {
                    update::check_updates(&h2, true);
                    std::thread::sleep(Duration::from_secs(24 * 3600));
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // closing the window keeps MISTER PLIS (and its sync) running; Quit is in the menu
            // (a window opened for a PDF or a printout just closes)
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != "main" {
                    return;
                }
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(e) => {
            // nothing to show a dialog with: said where it can be found
            let text = format!("MISTER PLIS couldn't start: {e}");
            eprintln!("{text}");
            if let Some(p) = &log_paths {
                let _ = std::fs::create_dir_all(p.logs());
                write_note(p, &text);
            }
            std::process::exit(1);
        }
    };
    app.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(app),
        // Quit from the Dock / the system (no exit code: not our own app.exit): stop MISTER PLIS first, without asking
        // (on purpose: a job that runs is stopped), and start nothing more
        RunEvent::ExitRequested { api, code: None, .. } => {
            let Some(s) = app.try_state::<Shell>() else { return };
            s.quitting.store(true, Ordering::SeqCst);
            stop_starting(app);
            let running = lock(&s.running).take();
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
