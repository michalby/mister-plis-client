//! Python, brought inside the app (python-build-standalone, fetched by scripts/fetch-python.*), copied once into the
//! client's own folder so that the virtual environments made from it keep working wherever the app itself is moved.

use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::Paths;

const MARK: &str = ".from-app";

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
    copy_dir(&src, &part).map_err(|e| format!("Couldn't copy Python: {e}"))?;
    unquarantine(&part);
    // the app brings only bin/python3.12 (scripts/fetch-python.sh); bin/python3 is the name the app and the virtual
    // environments made before use
    #[cfg(unix)]
    {
        let link = part.join("bin").join("python3");
        if !link.exists() {
            std::os::unix::fs::symlink("python3.12", &link).map_err(|e| format!("Couldn't prepare Python: {e}"))?;
        }
    }
    let old = paths.runtime().join("python.old");
    let _ = fs::remove_dir_all(&old);
    if dest.exists() {
        fs::rename(&dest, &old).map_err(|e| e.to_string())?;
    }
    fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&old);
    fs::write(paths.runtime().join(MARK), want).map_err(|e| e.to_string())?;
    Ok(())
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

pub fn copy_dir(src: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = dest.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else if kind.is_symlink() {
            #[cfg(unix)]
            {
                let target = fs::read_link(entry.path())?;
                std::os::unix::fs::symlink(target, &to)?;
            }
            #[cfg(not(unix))]
            {
                fs::copy(entry.path(), &to)?;
            }
        } else {
            fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}
