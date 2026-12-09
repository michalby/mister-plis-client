//! MISTER PLIS itself, on this computer (`role = "client"`, or `"standalone"` on its own): started on 127.0.0.1 at a free port with a one-off launch
//! secret, so that only this app's window (and the app itself, by a header) can use it. The contract with MISTER PLIS
//! is SHELL_API (docs/CLIENT.md in mister-plis).

use std::fs;
use std::net::TcpListener;
use std::process::{Child, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rand::Rng;
use serde_json::Value;

use crate::paths::Paths;
use crate::proc::command;

pub const SHELL_API: u32 = 1;

pub struct Running {
    pub child: Child,
    pub link: Link,
    /// where client-app.log ended when it was started: what it wrote since
    log_from: u64,
}

/// How to reach the MISTER PLIS that runs: its port and launch secret. A copy is taken to ask it something, so that
/// the lock on the running MISTER PLIS isn't held during the request (a sync can take 30 s; Quit and the status check
/// must not wait for it).
#[derive(Clone, Debug)]
pub struct Link {
    pub port: u16,
    pub secret: String,
}

impl Link {
    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Running {
    pub fn base(&self) -> String {
        self.link.base()
    }
    /// The address the window opens: the first page, with the launch secret (the app turns it into a cookie).
    pub fn window_url(&self) -> String {
        format!("{}/?launch={}", self.base(), self.link.secret)
    }
}

/// A port free now. It is let go before MISTER PLIS takes it, so another program may take it first: then MISTER PLIS
/// stops at once (`port_taken`) and the caller starts it once more, on another port.
fn free_port() -> Result<u16, String> {
    let port = || -> std::io::Result<u16> { TcpListener::bind("127.0.0.1:0")?.local_addr().map(|a| a.port()) };
    port().or_else(|_| port()).map_err(|e| format!("No free port for MISTER PLIS: {e}"))
}

/// MISTER PLIS's config.toml in the mode's instance folder, written once: connected, the rest comes from the lab's
/// server; on its own, from MISTER PLIS's Settings.
pub fn ensure_config(paths: &Paths) -> Result<(), String> {
    let inst = paths.instance();
    fs::create_dir_all(inst.join("logs")).map_err(|e| e.to_string())?;
    let cfg = inst.join("config.toml");
    if !cfg.exists() {
        let text = if paths.standalone() {
            "# MISTER PLIS on this computer, on its own: no lab server (written by the client app)\nrole = \"standalone\"\n"
        } else {
            "# MISTER PLIS on this computer, synced with the lab's server (written by the client app)\nrole = \"client\"\n"
        };
        fs::write(&cfg, text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn start(paths: &Paths, commit: &str) -> Result<Running, String> {
    ensure_config(paths)?;
    let port = free_port()?;
    let secret: String = rand::thread_rng()
        .sample_iter(&rand::distributions::Alphanumeric)
        .take(40)
        .map(char::from)
        .collect();
    let log = paths.logs().join("client-app.log");
    let out = fs::OpenOptions::new().create(true).append(true).open(&log).map_err(|e| e.to_string())?;
    let log_from = out.metadata().map(|m| m.len()).unwrap_or(0);
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = command(&paths.venv_python(commit));
    if let Some(date) = crate::code::commit_date(paths, commit) {
        cmd.env("MISTER_PLIS_COMMIT_DATE", date); // its version footer (mister_plis/updater.head_info)
    }
    let child = cmd
        .args(["-m", "mister_plis", "--host", "127.0.0.1", "--port"])
        .arg(port.to_string())
        .current_dir(paths.version(commit).join("code"))
        .env("MISTER_PLIS_HOME", paths.instance())
        .env("MISTER_PLIS_ROLE", paths.role())
        .env("MISTER_PLIS_LAUNCH_SECRET", &secret)
        .env("MISTER_PLIS_SHELL_API", SHELL_API.to_string())
        .env("MISTER_PLIS_COMMIT", commit) // no git here: the app says which commit it runs
        .env("MISTER_PLIS_SHELL_PID", std::process::id().to_string()) // it stops if this app is gone (crashed, killed)
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONUTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .map_err(|e| format!("MISTER PLIS couldn't start: {e}"))?;
    Ok(Running { child, link: Link { port, secret }, log_from })
}

/// Stop MISTER PLIS at once, without letting it finish (kill_pid: on Windows its whole tree).
pub fn kill(r: &mut Running) {
    kill_pid(r.child.id());
    let _ = r.child.kill();
    let _ = r.child.wait();
}

/// Stop a MISTER PLIS at once, known only by its process id (also when the app quits before it answered: an older
/// MISTER PLIS doesn't always stop by itself when the app is gone, MISTER_PLIS_SHELL_PID, so it would go on unseen, on
/// the same folder, beside the next one the app starts). On Windows the venv's `python.exe` is a launcher that runs the
/// real Python as a child of its own: killing the launcher alone leaves MISTER PLIS running, so there the whole tree
/// goes (taskkill /T, part of Windows).
pub fn kill_pid(pid: u32) {
    #[cfg(windows)]
    let mut c = {
        let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
        let mut c = command(&system.join("System32").join("taskkill.exe"));
        c.args(["/T", "/F", "/PID"]);
        c
    };
    #[cfg(not(windows))]
    let mut c = {
        let mut c = command(std::path::Path::new("/bin/kill"));
        c.arg("-9");
        c
    };
    let _ = c.arg(pid.to_string()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// One HTTP client for every request to MISTER PLIS (made once: each holds its own connection pool and thread).
fn client() -> Result<&'static reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let c = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .no_proxy()
        .build()
        .map_err(|e| format!("No HTTP client: {e}"))?;
    Ok(CLIENT.get_or_init(|| c))
}

/// Whether the MISTER PLIS that answered `/api/version` can be run by this app: its `shell_api` (the shell APIs its
/// code supports) names this app's SHELL_API. A MISTER PLIS that doesn't say (older than the field) is taken to.
pub fn supports_this_app(version: &Value) -> bool {
    match version.get("shell_api").and_then(Value::as_array) {
        Some(list) => list.iter().any(|v| v.as_u64() == Some(u64::from(SHELL_API))),
        None => true,
    }
}

/// Whether the MISTER PLIS that answered `/api/version` can run on its own: its `roles` name "standalone". An older
/// one (no `roles`) can't.
pub fn supports_standalone(version: &Value) -> bool {
    version
        .get("roles")
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().any(|r| r.as_str() == Some("standalone")))
}

/// Wait until MISTER PLIS answers (or has stopped: then the end of its log says why); its `/api/version`.
pub fn wait_ready(r: &mut Running, paths: &Paths, timeout: Duration) -> Result<Value, String> {
    let start = Instant::now();
    let c = client()?;
    while start.elapsed() < timeout {
        if let Ok(Some(status)) = r.child.try_wait() {
            return Err(format!("MISTER PLIS stopped ({status}).\n\n{}", log_tail(paths, 25)));
        }
        if let Ok(resp) = c.get(format!("{}/api/version", r.base())).send() {
            if resp.status().is_success() {
                return Ok(resp.json().unwrap_or(Value::Null));
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!("MISTER PLIS didn't answer within {} s.\n\n{}", timeout.as_secs(), log_tail(paths, 25)))
}

/// Whether a MISTER PLIS that stopped at once did so because another program took its port meanwhile (free_port).
pub fn port_taken(r: &Running, paths: &Paths) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut since = String::new();
    if let Ok(mut f) = fs::File::open(paths.logs().join("client-app.log")) {
        if f.seek(SeekFrom::Start(r.log_from)).is_ok() {
            let _ = f.take(256 * 1024).read_to_string(&mut since);
        }
    }
    says_port_taken(&since)
}

/// uvicorn's words when the address is in use: errno 48 (Mac), 98 (Linux), 10048 (Windows).
fn says_port_taken(log: &str) -> bool {
    let log = log.to_lowercase();
    ["address already in use", "errno 48", "errno 98", "errno 10048", "only one usage of each socket address"]
        .iter()
        .any(|w| log.contains(w))
}

pub fn log_tail(paths: &Paths, lines: usize) -> String {
    let text = fs::read_to_string(paths.logs().join("client-app.log")).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Ask MISTER PLIS something (`/api/client/…`) as the app itself.
pub fn api(r: &Link, method: &str, path: &str, body: Option<Value>) -> Result<Value, (u16, String)> {
    let c = client().map_err(|e| (0, e))?;
    let url = format!("{}{}", r.base(), path);
    let req = match method {
        "POST" => c.post(url).json(&body.unwrap_or(Value::Object(Default::default()))),
        _ => c.get(url),
    };
    let resp = req.header("X-MP-Launch", &r.secret).send().map_err(|e| (0, e.to_string()))?;
    let code = resp.status().as_u16();
    let v: Value = resp.json().unwrap_or(Value::Null);
    if code >= 400 {
        let msg = v.get("error").and_then(Value::as_str).unwrap_or("").to_string();
        return Err((code, msg));
    }
    Ok(v)
}

/// Stop MISTER PLIS: it finishes writing first. Returns Err when a job still runs and `force` is false.
#[allow(clippy::result_large_err)] // Running is handed back to keep it; larger on Windows (its job object)
pub fn stop(mut r: Running, force: bool) -> Result<(), (Running, String)> {
    if let Err((409, msg)) = api(&r.link, "POST", "/api/client/quit", Some(serde_json::json!({ "force": force }))) {
        return Err((r, msg));
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Ok(Some(_)) = r.child.try_wait() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    kill(&mut r);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shell_api() {
        assert!(supports_this_app(&json!({"version": "0.30.0"})));
        assert!(supports_this_app(&json!({"shell_api": [1, 2]})));
        assert!(!supports_this_app(&json!({"shell_api": [2]})));
        assert!(supports_this_app(&Value::Null));
    }

    #[test]
    fn port_taken_by_another_program() {
        assert!(says_port_taken("ERROR:    [Errno 48] error while attempting to bind on address ('127.0.0.1', 5000): address already in use"));
        assert!(says_port_taken("[Errno 10048] error while attempting to bind on address"));
        assert!(!says_port_taken("ModuleNotFoundError: No module named 'fastapi'"));
    }

    #[test]
    fn standalone_role() {
        assert!(supports_standalone(&json!({"roles": ["server", "client", "standalone"]})));
        assert!(!supports_standalone(&json!({"roles": ["server", "client"]})));
        assert!(!supports_standalone(&json!({"version": "0.40.0"})));
    }
}
