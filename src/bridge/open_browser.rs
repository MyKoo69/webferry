//! Cross-platform helper to open the Chrome Web Store / onboarding URL directly in a target browser.

use std::process::{Command, Stdio};

use anyhow::Result;

/// Starts `browser_name` normally, on the given Chromium profile folder if any (`Default`, `Profile 1`…).
/// Returns `false` when the browser cannot be located.
pub fn launch_browser(browser_name: &str, chromium_profile: Option<&str>) -> bool {
    let q = browser_name.trim().to_lowercase();
    let profile_arg = chromium_profile.map(|p| format!("--profile-directory={p}"));
    let start = |cmd: &mut Command| {
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
    };

    #[cfg(windows)]
    {
        find_windows_browser_exe(&q).is_some_and(|exe| start(Command::new(exe).args(profile_arg)))
    }
    #[cfg(target_os = "macos")]
    {
        let Some(app) = macos_app_name(&q) else { return false };
        let mut cmd = Command::new("open");
        cmd.args(["-a", app]);
        if let Some(arg) = profile_arg {
            cmd.args(["--args", &arg]);
        }
        start(&mut cmd)
    }
    #[cfg(target_os = "linux")]
    {
        linux_commands(&q).iter().any(|bin| start(Command::new(bin).args(&profile_arg)))
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (q, profile_arg, start);
        false
    }
}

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
        let mut cmd = Command::new("open");
        if let Some(a) = macos_app_name(&q) {
            cmd.args(["-a", a, url]);
        } else {
            cmd.arg(url);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        for bin in linux_commands(&q) {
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

#[cfg(target_os = "macos")]
fn macos_app_name(query: &str) -> Option<&'static str> {
    const APPS: &[(&str, &str)] = &[
        ("edge", "Microsoft Edge"),
        ("brave", "Brave Browser"),
        ("vivaldi", "Vivaldi"),
        ("opera gx", "Opera GX"),
        ("opera", "Opera"),
        ("helium", "Helium"),
        ("arc", "Arc"),
        ("zen", "Zen"),
        ("librewolf", "LibreWolf"),
        ("floorp", "Floorp"),
        ("waterfox", "Waterfox"),
        ("firefox", "Firefox"),
        ("chromium", "Chromium"),
        ("chrome", "Google Chrome"),
    ];
    APPS.iter().find(|(name, _)| query.contains(name)).map(|(_, app)| *app)
}

#[cfg(target_os = "linux")]
fn linux_commands(query: &str) -> &'static [&'static str] {
    const COMMANDS: &[(&str, &[&str])] = &[
        ("edge", &["microsoft-edge", "microsoft-edge-stable"]),
        ("brave", &["brave-browser", "brave"]),
        ("vivaldi", &["vivaldi", "vivaldi-stable"]),
        ("opera", &["opera"]),
        ("helium", &["helium", "helium-browser"]),
        ("zen", &["zen-browser", "zen"]),
        ("librewolf", &["librewolf"]),
        ("floorp", &["floorp"]),
        ("waterfox", &["waterfox"]),
        ("firefox", &["firefox"]),
        ("chromium", &["chromium", "chromium-browser"]),
        ("chrome", &["google-chrome", "google-chrome-stable", "chromium"]),
    ];
    COMMANDS.iter().find(|(name, _)| query.contains(name)).map_or(&[], |(_, bins)| *bins)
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
    } else if query.contains("opera gx") {
        &[r"Programs\Opera GX\opera.exe"]
    } else if query.contains("opera") {
        &[r"Programs\Opera\opera.exe", r"Programs\Opera GX\opera.exe"]
    } else if query.contains("zen") {
        &[r"Zen Browser\zen.exe", r"Programs\Zen Browser\zen.exe"]
    } else if query.contains("librewolf") {
        &[r"LibreWolf\librewolf.exe"]
    } else if query.contains("floorp") {
        &[r"Ablaze Floorp\floorp.exe", r"Programs\Ablaze Floorp\floorp.exe"]
    } else if query.contains("waterfox") {
        &[r"Waterfox\waterfox.exe"]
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
