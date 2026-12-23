//! OS-specific default profile directories for Gecko and Chromium browsers (Windows, macOS, Linux).

use std::env;
use std::path::PathBuf;

pub struct GeckoRoot {
    pub browser: &'static str,
    pub path: PathBuf,
}

pub struct ChromiumRoot {
    pub browser: &'static str,
    pub user_data_dir: PathBuf,
    /// True for Opera / Opera GX where profile files live directly at root (no `Default/` subfolder).
    pub flat_profile: bool,
}

#[cfg(windows)]
pub fn gecko_profile_roots() -> Vec<GeckoRoot> {
    let appdata = PathBuf::from(env::var("APPDATA").unwrap_or_default());
    vec![
        GeckoRoot { browser: "Firefox", path: appdata.join("Mozilla").join("Firefox").join("Profiles") },
        GeckoRoot { browser: "Zen Browser", path: appdata.join("zen").join("Profiles") },
        GeckoRoot { browser: "LibreWolf", path: appdata.join("librewolf").join("Profiles") },
        GeckoRoot { browser: "Floorp", path: appdata.join("Floorp").join("Profiles") },
        GeckoRoot { browser: "Waterfox", path: appdata.join("Waterfox").join("Profiles") },
    ]
}

#[cfg(target_os = "macos")]
pub fn gecko_profile_roots() -> Vec<GeckoRoot> {
    let app_sup = home_dir().join("Library").join("Application Support");
    vec![
        GeckoRoot { browser: "Firefox", path: app_sup.join("Firefox").join("Profiles") },
        GeckoRoot { browser: "Zen Browser", path: app_sup.join("zen").join("Profiles") },
        GeckoRoot { browser: "LibreWolf", path: app_sup.join("librewolf").join("Profiles") },
        GeckoRoot { browser: "Floorp", path: app_sup.join("Floorp").join("Profiles") },
        GeckoRoot { browser: "Waterfox", path: app_sup.join("Waterfox").join("Profiles") },
    ]
}

#[cfg(target_os = "linux")]
pub fn gecko_profile_roots() -> Vec<GeckoRoot> {
    let home = home_dir();
    vec![
        GeckoRoot { browser: "Firefox", path: home.join(".mozilla").join("firefox") },
        GeckoRoot {
            browser: "Firefox (Flatpak)",
            path: home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
        },
        GeckoRoot {
            browser: "Firefox (Snap)",
            path: home.join("snap/firefox/common/.mozilla/firefox"),
        },
        GeckoRoot { browser: "Zen Browser", path: home.join(".zen") },
        GeckoRoot {
            browser: "Zen (Flatpak)",
            path: home.join(".var/app/app.zen_browser.zen/.zen"),
        },
        GeckoRoot { browser: "LibreWolf", path: home.join(".librewolf") },
        GeckoRoot { browser: "Floorp", path: home.join(".floorp") },
        GeckoRoot { browser: "Waterfox", path: home.join(".waterfox") },
    ]
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn gecko_profile_roots() -> Vec<GeckoRoot> {
    Vec::new()
}

#[cfg(windows)]
pub fn chromium_target_roots() -> Vec<ChromiumRoot> {
    let local = PathBuf::from(env::var("LOCALAPPDATA").unwrap_or_default());
    let roaming = PathBuf::from(env::var("APPDATA").unwrap_or_default());
    vec![
        ChromiumRoot { browser: "Helium", user_data_dir: local.join("imput/Helium/User Data"), flat_profile: false },
        ChromiumRoot { browser: "Brave", user_data_dir: local.join("BraveSoftware/Brave-Browser/User Data"), flat_profile: false },
        ChromiumRoot { browser: "Chrome", user_data_dir: local.join("Google/Chrome/User Data"), flat_profile: false },
        ChromiumRoot { browser: "Vivaldi", user_data_dir: local.join("Vivaldi/User Data"), flat_profile: false },
        ChromiumRoot { browser: "Edge", user_data_dir: local.join("Microsoft/Edge/User Data"), flat_profile: false },
        ChromiumRoot { browser: "Opera", user_data_dir: roaming.join("Opera Software/Opera Stable"), flat_profile: true },
        ChromiumRoot { browser: "Opera GX", user_data_dir: roaming.join("Opera Software/Opera GX Stable"), flat_profile: true },
    ]
}

#[cfg(target_os = "macos")]
pub fn chromium_target_roots() -> Vec<ChromiumRoot> {
    let app_sup = home_dir().join("Library").join("Application Support");
    vec![
        ChromiumRoot { browser: "Helium", user_data_dir: app_sup.join("net.imput.helium"), flat_profile: false },
        ChromiumRoot { browser: "Arc", user_data_dir: app_sup.join("Arc/User Data"), flat_profile: false },
        ChromiumRoot { browser: "Brave", user_data_dir: app_sup.join("BraveSoftware/Brave-Browser"), flat_profile: false },
        ChromiumRoot { browser: "Chrome", user_data_dir: app_sup.join("Google/Chrome"), flat_profile: false },
        ChromiumRoot { browser: "Chromium", user_data_dir: app_sup.join("Chromium"), flat_profile: false },
        ChromiumRoot { browser: "Vivaldi", user_data_dir: app_sup.join("Vivaldi"), flat_profile: false },
        ChromiumRoot { browser: "Edge", user_data_dir: app_sup.join("Microsoft Edge"), flat_profile: false },
        ChromiumRoot { browser: "Opera", user_data_dir: app_sup.join("com.operasoftware.Opera"), flat_profile: true },
        ChromiumRoot { browser: "Opera GX", user_data_dir: app_sup.join("com.operasoftware.OperaGX"), flat_profile: true },
    ]
}

#[cfg(target_os = "linux")]
pub fn chromium_target_roots() -> Vec<ChromiumRoot> {
    let cfg = env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_dir().join(".config"));
    vec![
        ChromiumRoot { browser: "Helium", user_data_dir: cfg.join("net.imput.helium"), flat_profile: false },
        ChromiumRoot { browser: "Chromium", user_data_dir: cfg.join("chromium"), flat_profile: false },
        ChromiumRoot { browser: "Chrome", user_data_dir: cfg.join("google-chrome"), flat_profile: false },
        ChromiumRoot { browser: "Brave", user_data_dir: cfg.join("BraveSoftware/Brave-Browser"), flat_profile: false },
        ChromiumRoot { browser: "Vivaldi", user_data_dir: cfg.join("vivaldi"), flat_profile: false },
        ChromiumRoot { browser: "Edge", user_data_dir: cfg.join("microsoft-edge"), flat_profile: false },
        ChromiumRoot { browser: "Opera", user_data_dir: cfg.join("opera"), flat_profile: true },
    ]
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn chromium_target_roots() -> Vec<ChromiumRoot> {
    Vec::new()
}

#[cfg(not(windows))]
fn home_dir() -> PathBuf {
    PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".to_string()))
}
