//! MISTER PLIS's code: the newest commit of the chosen branch (stable or beta) on GitHub, downloaded as an archive and
//! installed beside the versions already here (`versions/<commit>/`: `code/` and a virtual environment with the
//! packages of its `requirements.lock`, checked against their SHA-256). No git on this computer.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;

use crate::paths::Paths;
use crate::proc::command;

/// The repository the code comes from; a fork can be named with MISTER_PLIS_REPO=owner/name.
pub fn repo() -> String {
    std::env::var("MISTER_PLIS_REPO").ok().filter(|r| r.contains('/')).unwrap_or_else(|| "michalby/mister-plis".into())
}

const INSTALLED: &str = ".installed";
/// The commit's date (ISO 8601, from GitHub), for MISTER PLIS's version footer (MISTER_PLIS_COMMIT_DATE)
const COMMIT_DATE: &str = ".commit-date";

fn http() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("MISTER-PLIS-client/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(900))
        .build()
        .map_err(|e| e.to_string())
}

pub fn is_commit(s: &str) -> bool {
    s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// The branch a channel follows: its own name (stable, beta); a developer trying a branch of their own sets
/// MISTER_PLIS_BRANCH.
pub fn branch(channel: &str) -> String {
    std::env::var("MISTER_PLIS_BRANCH").ok().filter(|b| !b.trim().is_empty()).unwrap_or_else(|| channel.to_string())
}

/// Whether a developer chose the branch (MISTER_PLIS_BRANCH): then the app follows it, not the lab's server.
pub fn branch_chosen() -> bool {
    std::env::var("MISTER_PLIS_BRANCH").ok().is_some_and(|b| !b.trim().is_empty())
}

/// The commit the channel's branch is at now.
pub fn latest_commit(channel: &str) -> Result<String, String> {
    let url = format!("https://api.github.com/repos/{}/commits/{}", repo(), branch(channel));
    let r = http()?
        .get(url)
        .header("Accept", "application/vnd.github.sha")
        .send()
        .map_err(|e| format!("GitHub can't be reached: {e}"))?;
    if !r.status().is_success() {
        return Err(format!("GitHub answered {} for the {channel} channel.", r.status()));
    }
    let sha = r.text().map_err(|e| e.to_string())?.trim().to_lowercase();
    if is_commit(&sha) {
        Ok(sha)
    } else {
        Err("GitHub's answer wasn't a commit.".into())
    }
}

/// When the commit was made (its committer date, ISO 8601: 2026-12-01T10:00:00Z), as GitHub says.
fn fetch_commit_date(commit: &str) -> Result<String, String> {
    let url = format!("https://api.github.com/repos/{}/commits/{commit}", repo());
    let r = http()?
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("GitHub answered {}", r.status()));
    }
    let v: serde_json::Value = r.json().map_err(|e| e.to_string())?;
    let date = v.pointer("/commit/committer/date").and_then(|d| d.as_str()).unwrap_or("").trim().to_string();
    let plausible = date.len() >= 10 && date.len() <= 40 && date.chars().all(|c| c.is_ascii_alphanumeric() || "-:+.".contains(c));
    if plausible {
        Ok(date)
    } else {
        Err("GitHub's answer had no date.".into())
    }
}

/// Remember an installed version's commit date beside it (once; nothing happens when GitHub can't be reached).
pub fn remember_date(paths: &Paths, commit: &str) {
    let file = paths.version(commit).join(COMMIT_DATE);
    if is_commit(commit) && !file.is_file() {
        if let Ok(date) = fetch_commit_date(commit) {
            let _ = fs::write(file, date);
        }
    }
}

/// The commit date remembered for a version, if any.
pub fn commit_date(paths: &Paths, commit: &str) -> Option<String> {
    fs::read_to_string(paths.version(commit).join(COMMIT_DATE)).ok().map(|d| d.trim().to_string()).filter(|d| !d.is_empty())
}

pub fn is_installed(paths: &Paths, commit: &str) -> bool {
    paths.version(commit).join(INSTALLED).is_file() && paths.venv_python(commit).is_file()
}

/// Download and install one commit; does nothing when it is installed already. A folder left half-made by an
/// interrupted install is made again.
pub fn install(paths: &Paths, commit: &str, progress: &dyn Fn(&str)) -> Result<(), String> {
    if !is_commit(commit) {
        return Err("Not a commit.".into());
    }
    if is_installed(paths, commit) {
        return Ok(());
    }
    let dir = paths.version(commit);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(paths.downloads()).map_err(|e| e.to_string())?;

    progress("Downloading MISTER PLIS…");
    let zip_path = paths.downloads().join(format!("{commit}.zip"));
    download(&format!("https://codeload.github.com/{}/zip/{commit}", repo()), &zip_path)?;
    progress("Unpacking…");
    unzip_top(&zip_path, &dir.join("code"))?;
    let _ = fs::remove_file(&zip_path);
    if !dir.join("code").join("mister_plis").join("__init__.py").is_file() {
        return Err("The download isn't MISTER PLIS's code.".into());
    }
    remember_date(paths, commit); // GitHub was just reached: its date for MISTER PLIS's version footer

    progress("Preparing its Python environment…");
    let log = paths.logs().join("client-install.log");
    let lock = dir.join("code").join("requirements.lock");
    if let Some(from) = same_packages(paths, commit, &lock) {
        progress("Its packages are the same as before: taking them over…");
        if share_venv(&from, &dir.join("venv")).is_ok() && venv_works(&paths.venv_python(commit)) {
            fs::write(dir.join(INSTALLED), commit).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let _ = fs::remove_dir_all(dir.join("venv")); // didn't work: install them as usual
    }
    run_logged(command(&paths.runtime_python()).args(["-m", "venv"]).arg(dir.join("venv")), &log)?;
    progress("Installing its packages (a few minutes the first time)…");
    run_logged(
        command(&paths.venv_python(commit))
            .args(["-m", "pip", "install", "--disable-pip-version-check", "--no-warn-script-location", "--require-hashes", "-r"])
            .arg(&lock),
        &log,
    )?;
    fs::write(dir.join(INSTALLED), commit).map_err(|e| e.to_string())?;
    Ok(())
}

/// An installed version whose packages are exactly the new one's: the same requirements.lock, in an environment made
/// from the Python this app now has. Its environment can be taken over instead of installed again.
fn same_packages(paths: &Paths, commit: &str, lock: &Path) -> Option<std::path::PathBuf> {
    let want = fs::read(lock).ok()?;
    let python = runtime_version(paths)?;
    for e in fs::read_dir(paths.versions()).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name == commit || !is_commit(&name) || !is_installed(paths, &name) {
            continue;
        }
        let v = paths.version(&name);
        let same_lock = fs::read(v.join("code").join("requirements.lock")).ok().as_deref() == Some(&want[..]);
        let cfg = fs::read_to_string(v.join("venv").join("pyvenv.cfg")).unwrap_or_default();
        let same_python = cfg.lines().any(|l| l.split_once('=').is_some_and(|(k, val)| k.trim() == "version" && val.trim() == python));
        if same_lock && same_python {
            return Some(v.join("venv"));
        }
    }
    None
}

/// The version of the app's Python (as a virtual environment records it: 3.12.13).
fn runtime_version(paths: &Paths) -> Option<String> {
    let out = command(&paths.runtime_python())
        .args(["-c", "import platform; print(platform.python_version())"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

/// Copy an environment without taking the room twice: on a Mac each file is a clone (APFS copy-on-write, which
/// std::fs::copy makes there); elsewhere a hard link, or a copy where links can't be made. Links (bin/python → the
/// app's Python) stay links. Nothing writes into a package's files once installed, so sharing them is safe.
fn share_venv(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let (src, dest) = (entry.path(), to.join(entry.file_name()));
        if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&src)?, &dest)?;
            #[cfg(not(unix))]
            fs::copy(&src, &dest).map(|_| ())?;
        } else if kind.is_dir() {
            share_venv(&src, &dest)?;
        } else if cfg!(target_os = "macos") || fs::hard_link(&src, &dest).is_err() {
            fs::copy(&src, &dest)?;
        }
    }
    Ok(())
}

/// Whether an environment starts and has MISTER PLIS's main packages.
fn venv_works(python: &Path) -> bool {
    command(python)
        .args(["-c", "import fastapi, uvicorn, numpy"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Keep only the versions in `keep` (the current one and the one before).
pub fn prune(paths: &Paths, keep: &[&str]) {
    if let Ok(entries) = fs::read_dir(paths.versions()) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !keep.contains(&name.as_str()) {
                // the mark first: on Windows a package file the running version shares (a hard link, share_venv) can't
                // be deleted while it is loaded, and a folder left half-deleted must not count as installed
                let _ = fs::remove_file(e.path().join(INSTALLED));
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
}

fn download(url: &str, dest: &Path) -> Result<(), String> {
    let mut r = http()?.get(url).send().map_err(|e| format!("The download failed: {e}"))?;
    if !r.status().is_success() {
        return Err(format!("The download failed ({}).", r.status()));
    }
    let part = dest.with_extension("partial");
    let mut f = fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf).map_err(|e| format!("The download broke off: {e}"))?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    f.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&part, dest).map_err(|e| e.to_string())
}

/// Unpack GitHub's archive (everything in one top folder, `<repo>-<commit>/`) into `dest`.
fn unzip_top(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("The download is damaged: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(path) = entry.enclosed_name() else { continue };
        let mut parts = path.components();
        parts.next(); // the top folder
        let rel = parts.as_path();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = out.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut f = fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn run_logged(cmd: &mut std::process::Command, log: &Path) -> Result<(), String> {
    if let Some(p) = log.parent() {
        let _ = fs::create_dir_all(p);
    }
    let f = fs::OpenOptions::new().create(true).append(true).open(log).map_err(|e| e.to_string())?;
    let f2 = f.try_clone().map_err(|e| e.to_string())?;
    let status = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::from(f))
        .stderr(Stdio::from(f2))
        .status()
        .map_err(|e| format!("Couldn't start {:?}: {e}", cmd.get_program()))?;
    if status.success() {
        return Ok(());
    }
    // a step killed by the system (a signal) writes nothing itself: say so in the log, so it isn't left empty
    let why = exit_reason(&status);
    if let Ok(mut f) = fs::OpenOptions::new().append(true).open(log) {
        let _ = writeln!(f, "[MISTER PLIS app] {:?} {:?} {why}", cmd.get_program(), cmd.get_args().collect::<Vec<_>>());
    }
    Err(format!("A step of the install failed ({why}); see {}", log.display()))
}

fn exit_reason(status: &std::process::ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return if sig == 9 {
                "killed by the system, signal 9".into()
            } else {
                format!("stopped by signal {sig}")
            };
        }
    }
    match status.code() {
        Some(c) => format!("exit code {c}"),
        None => "no exit code".into(),
    }
}
