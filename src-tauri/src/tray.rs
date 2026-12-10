//! The menu bar / tray icon: its menu (channels, the mode, Quit), and every 15 seconds the status line under it, the
//! computer's own notifications, and the version the lab's server runs.

use std::sync::atomic::Ordering;
use std::time::Duration;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::MessageDialogButtons;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::state::ShellState;
use crate::update::check_updates;
use crate::{boot, code, dialog, fail, link, lock, note, open_folder, quit, server, shell, show_main, show_setup_page, status, stop_app, Busy};

pub fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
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

pub fn refresh_menu(app: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), build_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

pub fn on_menu(app: &AppHandle, id: &str) {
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
            // asking MISTER PLIS may take a while (it is starting, or busy): not on the menu's (the UI's) thread
            std::thread::spawn(move || {
                let address = link(&app)
                    .and_then(|l| server::api(&l, "GET", "/api/client/status", None).ok())
                    .and_then(|v| v.get("server").and_then(|a| a.as_str()).map(String::from))
                    .filter(|a| !a.is_empty());
                match address {
                    Some(a) => {
                        let _ = app.opener().open_url(a, None::<&str>);
                    }
                    None => {
                        dialog(&app, "This computer isn't connected to a lab server yet: MISTER PLIS → Lab server.").show(|_| {});
                    }
                }
            });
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
            std::thread::spawn(move || quit(&app));
        }
        _ => {}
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
    let ok = dialog(app, question).buttons(MessageDialogButtons::OkCancelCustom("Switch".into(), "Cancel".into())).blocking_show();
    if !ok {
        return;
    }
    // the setup page shown meanwhile must not start MISTER PLIS in the mode it is leaving
    let Some(busy) = Busy::take_or_say(app) else { return };
    if !stop_app(app, "Switch") {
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
    drop(busy);
    if let Err(e) = saved {
        fail(app, &e);
        return;
    }
    boot(app.clone());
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
            && st.failed.as_deref() != Some(c.as_str()) // it didn't start here: not again by itself
            && lock(&s.offered).as_deref() != Some(c.as_str());
        if new && !s.busy.load(Ordering::SeqCst) {
            let app2 = app.clone();
            std::thread::spawn(move || check_updates(&app2, true));
        }
    }
}

/// Every 15 seconds: the status line under the icon (status.rs: what waits, away from the lab's server, changes that
/// need a look, a sync that stopped), and the computer's own notifications: what MISTER PLIS has for the person
/// (`/api/client/notifications`, as they chose on Settings → You), or, from an older MISTER PLIS without it, one when
/// jobs that ran on the lab's server have come back.
pub fn watch_status(app: AppHandle) {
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
