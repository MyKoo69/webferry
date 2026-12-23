//! Cross-platform helper to open the Chrome Web Store / onboarding URL directly in a target browser.

use std::process::{Command, Stdio};

use anyhow::Result;

/// Launches `browser_name` directly on `url` (falling back cleanly to the OS default browser).
pub fn open_url_in_browser(browser_name: &str, url: &str) -> Result<()> {
    let q = browser_name.trim().to_lowercase();

    #[cfg(windows)]
    {
        if let Some(exe) = find_windows_browser_exe(&q) {
            Command::new(exe)
                .arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        let app = match q.as_str() {
            s if s.contains("edge") => Some("Microsoft Edge"),
            s if s.contains("brave") => Some("Brave Browser"),
            s if s.contains("vivaldi") => Some("Vivaldi"),
            s if s.contains("opera") => Some("Opera"),
            s if s.contains("helium") => Some("Helium"),
            s if s.contains("firefox") => Some("Firefox"),
            s if s.contains("chrome") => Some("Google Chrome"),
            _ => None,
        };
        let mut cmd = Command::new("open");
        if let Some(a) = app {
            cmd.args(["-a", a, url]);
        } else {
            cmd.arg(url);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let candidates: &[&str] = match q.as_str() {
            s if s.contains("edge") => &["microsoft-edge", "microsoft-edge-stable"],
            s if s.contains("brave") => &["brave-browser", "brave"],
            s if s.contains("vivaldi") => &["vivaldi", "vivaldi-stable"],
            s if s.contains("opera") => &["opera"],
            s if s.contains("firefox") => &["firefox"],
            s if s.contains("chrome") => &["google-chrome", "google-chrome-stable", "chromium"],
            _ => &["xdg-open"],
        };
        for bin in candidates {
            if Command::new(bin)
                .arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
        Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
}

#[cfg(windows)]
fn find_windows_browser_exe(query: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let pf86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);

    let rels: &[&str] = if query.contains("edge") {
        &[r"Microsoft\Edge\Application\msedge.exe"]
    } else if query.contains("brave") {
        &[r"BraveSoftware\Brave-Browser\Application\brave.exe"]
    } else if query.contains("helium") {
        &[r"imput\Helium\Application\chrome.exe"]
    } else if query.contains("vivaldi") {
        &[r"Vivaldi\Application\vivaldi.exe"]
    } else if query.contains("opera") {
        &[r"Programs\Opera\opera.exe", r"Programs\Opera GX\opera.exe"]
    } else if query.contains("firefox") {
        &[r"Mozilla Firefox\firefox.exe"]
    } else if query.contains("chrome") {
        &[r"Google\Chrome\Application\chrome.exe"]
    } else {
        return None;
    };

    for root in [local, pf, pf86].into_iter().flatten() {
        for rel in rels {
            let p = root.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}
