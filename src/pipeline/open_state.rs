//! Tells whether a browser is running, from the lock file it holds in its own folder.

use std::path::Path;

/// `user_data_dir` is the folder shared by every profile of a Chromium browser.
pub fn chromium_is_open(user_data_dir: &Path) -> bool {
    #[cfg(windows)]
    {
        is_held(&user_data_dir.join("lockfile"), true)
    }
    #[cfg(unix)]
    {
        symlink_lock_alive(&user_data_dir.join("SingletonLock"), "-")
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = user_data_dir;
        false
    }
}

pub fn gecko_is_open(profile_dir: &Path) -> bool {
    #[cfg(windows)]
    {
        is_held(&profile_dir.join("parent.lock"), false)
    }
    #[cfg(unix)]
    {
        symlink_lock_alive(&profile_dir.join("lock"), ":+")
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = profile_dir;
        false
    }
}

#[cfg(windows)]
fn is_held(lock_file: &Path, write: bool) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    std::fs::OpenOptions::new()
        .read(!write)
        .write(write)
        .open(lock_file)
        .is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION))
}

#[cfg(unix)]
fn symlink_lock_alive(link: &Path, sep: &str) -> bool {
    let Ok(target) = std::fs::read_link(link) else {
        return false;
    };
    let s = target.to_string_lossy();
    s.rsplit_once(sep)
        .and_then(|(_, pid_str)| pid_str.parse::<u32>().ok())
        .is_some_and(pid_alive)
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    if Path::new(&format!("/proc/{pid}")).exists() {
        return true;
    }
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
