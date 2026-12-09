//! Python, brought inside the app (python-build-standalone, fetched by scripts/fetch-python.*), copied once into the
//! client's own folder so that the virtual environments made from it keep working wherever the app itself is moved.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::paths::Paths;
use crate::proc::command;

const MARK: &str = ".from-app";
/// The runtime's Python version (3.12.13), found once after each copy: a version installed with another minor version
/// (3.12 → 3.13) has to make its environment again (code::is_installed).
const VERSION: &str = ".python-version";

/// The bundled Python for this computer: `python/<arch>/` among the app's resources.
fn bundled(resources: &Path) -> Result<PathBuf, String> {
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let dir = resources.join("python").join(arch).join("python");
    if dir.is_dir() {
        Ok(dir)
    } else {
        Err(format!(
            "This copy of the app has no Python for this computer ({arch}): it was built without it (scripts/fetch-python)."
        ))
    }
}

/// What identifies a bundled Python: the PYTHON.json python-build-standalone puts beside it, else its folder's size.
fn fingerprint(dir: &Path) -> String {
    fs::read_to_string(dir.join("PYTHON.json"))
        .ok()
        .map(|s| s.chars().filter(|c| !c.is_whitespace()).take(400).collect())
        .unwrap_or_else(|| format!("{}", dir.display()))
}

/// Make sure `runtime/python` is the app's Python; copied (to a new folder, then switched) when it isn't.
pub fn ensure(paths: &Paths, resources: &Path, progress: &dyn Fn(&str)) -> Result<(), String> {
    let src = bundled(resources)?;
    let want = fingerprint(&src);
    let dest = paths.runtime().join("python");
    if fs::read_to_string(paths.runtime().join(MARK)).ok().as_deref() == Some(want.as_str()) && dest.is_dir() {
        unquarantine(&dest); // a copy made by 0.8.0 or older may still carry the mark
        return Ok(());
    }
    progress("Preparing Python…");
    let part = paths.runtime().join("python.partial");
    let _ = fs::remove_dir_all(&part);
    copy_tree(&src, &part, false, &|_| true).map_err(|e| format!("Couldn't copy Python: {e}"))?;
    unquarantine(&part);
    // the app brings only bin/python3.<minor> (scripts/fetch-python.sh); bin/python3 is the name the app and the
    // virtual environments made before use
    #[cfg(unix)]
    {
        let link = part.join("bin").join("python3");
        if !link.exists() {
            let name = interpreter(&part.join("bin")).ok_or("Couldn't prepare Python: the app's Python has no bin/python3.*")?;
            std::os::unix::fs::symlink(name, &link).map_err(|e| format!("Couldn't prepare Python: {e}"))?;
        }
    }
    let old = paths.runtime().join("python.old");
    let _ = fs::remove_dir_all(&old);
    if dest.exists() {
        fs::rename(&dest, &old).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_file(paths.runtime().join(VERSION)); // found again from the new Python
    fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&old);
    fs::write(paths.runtime().join(MARK), want).map_err(|e| e.to_string())?;
    let _ = python_version(paths);
    Ok(())
}

/// The interpreter's own name in a Python's bin/: python3.12, python3.13, …
#[cfg(unix)]
fn interpreter(bin: &Path) -> Option<String> {
    let mut names: Vec<String> = fs::read_dir(bin)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.strip_prefix("python3.").is_some_and(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_digit())))
        .collect();
    names.sort();
    names.pop()
}

/// The version of the app's Python (as a virtual environment records it: 3.12.13), remembered beside it.
pub fn python_version(paths: &Paths) -> Option<String> {
    let file = paths.runtime().join(VERSION);
    if let Some(v) = fs::read_to_string(&file).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
        return Some(v);
    }
    let out = command(&paths.runtime_python())
        .args(["-c", "import platform; print(platform.python_version())"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || v.is_empty() {
        return None;
    }
    let _ = fs::write(file, &v);
    Some(v)
}

/// On a Mac, take away the "downloaded from the internet" mark (com.apple.quarantine) that an app downloaded with a
/// browser passes on to the files copied out of it. *Open Anyway* approves only the app itself: macOS kills a marked
/// copy of Python the moment it runs (SIGKILL, nothing written), so no version of MISTER PLIS could be installed.
fn unquarantine(dir: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = dir;
}

/// Copy a folder; links stay links. `share`: without taking the room twice: on a Mac each file is a clone (APFS
/// copy-on-write, which std::fs::copy makes there); elsewhere a hard link, or a copy where links can't be made.
/// `keep` is asked about each entry, by its path relative to `src`.
pub fn copy_tree(src: &Path, dest: &Path, share: bool, keep: &dyn Fn(&Path) -> bool) -> std::io::Result<()> {
    fn walk(root: &Path, src: &Path, dest: &Path, share: bool, keep: &dyn Fn(&Path) -> bool) -> std::io::Result<()> {
        fs::create_dir_all(dest)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let from = entry.path();
            if !keep(from.strip_prefix(root).unwrap_or(&from)) {
                continue;
            }
            let kind = entry.file_type()?;
            let to = dest.join(entry.file_name());
            if kind.is_symlink() {
                #[cfg(unix)]
                std::os::unix::fs::symlink(fs::read_link(&from)?, &to)?;
                #[cfg(not(unix))]
                fs::copy(&from, &to).map(|_| ())?;
            } else if kind.is_dir() {
                walk(root, &from, &to, share, keep)?;
            } else if !share || cfg!(target_os = "macos") || fs::hard_link(&from, &to).is_err() {
                fs::copy(&from, &to)?;
            }
        }
        Ok(())
    }
    walk(src, src, dest, share, keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn interpreter_name_is_found() {
        let dir = std::env::temp_dir().join(format!("mp-runtime-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for n in ["python3.13", "python3.13-config", "pip3"] {
            fs::write(dir.join(n), "").unwrap();
        }
        assert_eq!(interpreter(&dir).as_deref(), Some("python3.13"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
