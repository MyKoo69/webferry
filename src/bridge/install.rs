//! Cross-platform installer/uninstaller for WebFerry Native Messaging hosts & Store External Extensions.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{Value, json};

pub const NATIVE_HOST_NAME: &str = "com.webferry.host";
pub const FIREFOX_EXTENSION_ID: &str = "companion@webferry.app";
const CHROME_STORE_UPDATE_URL: &str = "https://clients2.google.com/service/update2/crx";

/// Detects whether Chrome, Edge, Brave, or Firefox launched this binary as a Native Messaging host.
pub fn is_native_host_invocation(raw_args: &[String]) -> bool {
    raw_args.iter().skip(1).any(|a| {
        a == "--native-host"
            || a.starts_with("chrome-extension://")
            || a == FIREFOX_EXTENSION_ID
            || a.ends_with("com.webferry.host.json")
            || a.ends_with("com.webferry.host.firefox.json")
            || a.ends_with("com.webferry.host.chromium.json")
    })
}

/// Builds the Chromium Native Messaging manifest (`allowed_origins`).
pub fn build_chromium_manifest(exe_path: &Path, extension_ids: &[String]) -> Value {
    let origins: Vec<String> = extension_ids
        .iter()
        .map(|raw| normalize_chromium_origin(raw))
        .filter(|s| !s.is_empty())
        .collect();
    json!({
        "name": NATIVE_HOST_NAME,
        "description": "WebFerry local binary browser session transcoder",
        "path": exe_path.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": origins
    })
}

/// Builds the Mozilla Firefox Native Messaging manifest (`allowed_extensions`).
pub fn build_firefox_manifest(exe_path: &Path) -> Value {
    json!({
        "name": NATIVE_HOST_NAME,
        "description": "WebFerry local binary browser session transcoder",
        "path": exe_path.to_string_lossy(),
        "type": "stdio",
        "allowed_extensions": [FIREFOX_EXTENSION_ID]
    })
}

fn normalize_chromium_origin(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(id) = trimmed.strip_prefix("chrome-extension://") {
        format!("chrome-extension://{id}/")
    } else {
        format!("chrome-extension://{trimmed}/")
    }
}

/// Registers the Native Messaging host for all major Chromium browsers + Firefox (current user, no admin).
pub fn install_native_host(extension_ids: &[String]) -> Result<Vec<String>> {
    let exe = lasting_exe(std::env::current_exe()?);
    let exe = exe.canonicalize().unwrap_or(exe);
    let exe_clean = strip_verbatim_prefix(&exe);

    let cr_ids: Vec<String> = extension_ids
        .iter()
        .flat_map(|s| s.split([',', ';']))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let cr_manifest = build_chromium_manifest(&exe_clean, &cr_ids);
    let ff_manifest = build_firefox_manifest(&exe_clean);
    let mut installed = Vec::new();

    #[cfg(windows)]
    {
        install_windows(&cr_manifest, &ff_manifest, !cr_ids.is_empty(), &mut installed)?;
    }
    #[cfg(target_os = "macos")]
    {
        install_unix_dirs(
            macos_chromium_dirs(),
            macos_firefox_dirs(),
            &cr_manifest,
            &ff_manifest,
            !cr_ids.is_empty(),
            &mut installed,
        )?;
    }
    #[cfg(target_os = "linux")]
    {
        install_unix_dirs(
            linux_chromium_dirs(),
            linux_firefox_dirs(),
            &cr_manifest,
            &ff_manifest,
            !cr_ids.is_empty(),
            &mut installed,
        )?;
    }

    Ok(installed)
}

/// Registers a published Chrome Web Store ID as an official External Extension (IDM-style HKCU / JSON prompt).
pub fn register_external_extension(store_id: &str) -> Result<Vec<String>> {
    let clean_id = store_id
        .trim()
        .trim_start_matches("chrome-extension://")
        .trim_end_matches('/');
    if clean_id.len() != 32 || !clean_id.bytes().all(|b| b.is_ascii_lowercase()) {
        anyhow::bail!("ID Chrome Web Store invalide (32 lettres minuscules attendues) : {clean_id}");
    }
    let mut registered = Vec::new();

    #[cfg(windows)]
    {
        for base in WINDOWS_EXT_BASES {
            let key = format!(r"{base}\{clean_id}");
            set_hkcu_value(&key, "update_url", CHROME_STORE_UPDATE_URL)?;
            registered.push(key);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let payload = serde_json::to_vec_pretty(&json!({ "external_update_url": CHROME_STORE_UPDATE_URL }))?;
        for dir in macos_external_ext_dirs() {
            fs::create_dir_all(&dir)?;
            let p = dir.join(format!("{clean_id}.json"));
            fs::write(&p, &payload)?;
            registered.push(p.display().to_string());
        }
    }
    #[cfg(target_os = "linux")]
    {
        let payload = serde_json::to_vec_pretty(&json!({ "external_update_url": CHROME_STORE_UPDATE_URL }))?;
        for dir in linux_external_ext_dirs() {
            fs::create_dir_all(&dir)?;
            let p = dir.join(format!("{clean_id}.json"));
            fs::write(&p, &payload)?;
            registered.push(p.display().to_string());
        }
    }

    Ok(registered)
}

/// Removes all Native Messaging host registrations created for the current user.
pub fn uninstall_native_host() -> Result<usize> {
    let mut removed = 0usize;

    #[cfg(windows)]
    {
        for key in WINDOWS_CHROMIUM_KEYS.iter().chain(std::iter::once(&WINDOWS_FIREFOX_KEY)) {
            let status = reg_command()
                .args(["delete", key, "/f"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            if status.is_ok_and(|s| s.success()) {
                removed += 1;
            }
        }
        if let Some(dir) = windows_manifest_dir() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[cfg(target_os = "macos")]
    {
        for d in macos_chromium_dirs().into_iter().chain(macos_firefox_dirs()) {
            let p = d.join(format!("{NATIVE_HOST_NAME}.json"));
            if fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for d in linux_chromium_dirs().into_iter().chain(linux_firefox_dirs()) {
            let p = d.join(format!("{NATIVE_HOST_NAME}.json"));
            if fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }

    Ok(removed)
}

/// Manifests currently registered for this user, Chromium first.
pub fn installed_manifests() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    if let Some(dir) = windows_manifest_dir() {
        candidates.push(dir.join(format!("{NATIVE_HOST_NAME}.chromium.json")));
        candidates.push(dir.join(format!("{NATIVE_HOST_NAME}.firefox.json")));
    }
    #[cfg(target_os = "macos")]
    let dirs = macos_chromium_dirs().into_iter().chain(macos_firefox_dirs());
    #[cfg(target_os = "linux")]
    let dirs = linux_chromium_dirs().into_iter().chain(linux_firefox_dirs());
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    candidates.extend(dirs.map(|d| d.join(format!("{NATIVE_HOST_NAME}.json"))));
    candidates.retain(|p| p.is_file());
    candidates
}

/// `reg.exe` without the console window that would flash when the desktop app runs it.
#[cfg(windows)]
fn reg_command() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new("reg");
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// An AppImage runs from a folder that disappears when it closes: browsers must start the image itself.
fn lasting_exe(running: PathBuf) -> PathBuf {
    match (std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")) {
        (Some(mounted), Some(image)) if running.starts_with(&mounted) => PathBuf::from(image),
        _ => running,
    }
}

fn strip_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        p.to_path_buf()
    }
}

#[cfg(windows)]
const WINDOWS_CHROMIUM_KEYS: &[&str] = &[
    r"HKCU\Software\Google\Chrome\NativeMessagingHosts\com.webferry.host",
    r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\com.webferry.host",
    r"HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\com.webferry.host",
    r"HKCU\Software\Chromium\NativeMessagingHosts\com.webferry.host",
    r"HKCU\Software\Vivaldi\NativeMessagingHosts\com.webferry.host",
    r"HKCU\Software\Opera Software\Opera Stable\NativeMessagingHosts\com.webferry.host",
];

#[cfg(windows)]
const WINDOWS_EXT_BASES: &[&str] = &[
    r"HKCU\Software\Google\Chrome\Extensions",
    r"HKCU\Software\Microsoft\Edge\Extensions",
    r"HKCU\Software\BraveSoftware\Brave-Browser\Extensions",
    r"HKCU\Software\Vivaldi\Extensions",
];

#[cfg(windows)]
const WINDOWS_FIREFOX_KEY: &str = r"HKCU\Software\Mozilla\NativeMessagingHosts\com.webferry.host";

#[cfg(windows)]
fn windows_manifest_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("WebFerry").join("native-messaging"))
}

#[cfg(windows)]
fn install_windows(
    cr_manifest: &Value,
    ff_manifest: &Value,
    has_cr_ids: bool,
    installed: &mut Vec<String>,
) -> Result<()> {
    let Some(dir) = windows_manifest_dir() else {
        anyhow::bail!("LOCALAPPDATA introuvable");
    };
    fs::create_dir_all(&dir)?;

    let ff_path = dir.join(format!("{NATIVE_HOST_NAME}.firefox.json"));
    fs::write(&ff_path, serde_json::to_vec_pretty(ff_manifest)?)?;
    set_hkcu_default(WINDOWS_FIREFOX_KEY, &ff_path)?;
    installed.push(format!("Firefox -> {}", ff_path.display()));

    if has_cr_ids {
        let cr_path = dir.join(format!("{NATIVE_HOST_NAME}.chromium.json"));
        fs::write(&cr_path, serde_json::to_vec_pretty(cr_manifest)?)?;
        for key in WINDOWS_CHROMIUM_KEYS {
            set_hkcu_default(key, &cr_path)?;
            installed.push(format!("{key} -> {}", cr_path.display()));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn set_hkcu_default(key: &str, manifest_path: &Path) -> Result<()> {
    let status = reg_command()
        .args(["add", key, "/ve", "/t", "REG_SZ", "/d", &manifest_path.to_string_lossy(), "/f"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if !status.success() {
        anyhow::bail!("échec écriture registre HKCU : {key}");
    }
    Ok(())
}

#[cfg(windows)]
fn set_hkcu_value(key: &str, name: &str, val: &str) -> Result<()> {
    let status = reg_command()
        .args(["add", key, "/v", name, "/t", "REG_SZ", "/d", val, "/f"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if !status.success() {
        anyhow::bail!("échec écriture registre HKCU : {key}\\{name}");
    }
    Ok(())
}

#[cfg(unix)]
fn install_unix_dirs(
    cr_dirs: Vec<PathBuf>,
    ff_dirs: Vec<PathBuf>,
    cr_manifest: &Value,
    ff_manifest: &Value,
    has_cr_ids: bool,
    installed: &mut Vec<String>,
) -> Result<()> {
    let ff_bytes = serde_json::to_vec_pretty(ff_manifest)?;
    for dir in ff_dirs {
        fs::create_dir_all(&dir)?;
        let p = dir.join(format!("{NATIVE_HOST_NAME}.json"));
        fs::write(&p, &ff_bytes)?;
        installed.push(p.display().to_string());
    }
    if has_cr_ids {
        let cr_bytes = serde_json::to_vec_pretty(cr_manifest)?;
        for dir in cr_dirs {
            fs::create_dir_all(&dir)?;
            let p = dir.join(format!("{NATIVE_HOST_NAME}.json"));
            fs::write(&p, &cr_bytes)?;
            installed.push(p.display().to_string());
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn macos_chromium_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let app = home.join("Library").join("Application Support");
    ["Google/Chrome", "Microsoft Edge", "BraveSoftware/Brave-Browser", "Chromium", "Vivaldi", "Arc/User Data", "net.imput.helium"]
        .iter()
        .map(|b| app.join(b).join("NativeMessagingHosts"))
        .collect()
}

#[cfg(target_os = "macos")]
fn macos_external_ext_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let app = home.join("Library").join("Application Support");
    ["Google/Chrome", "Microsoft Edge", "BraveSoftware/Brave-Browser"]
        .iter()
        .map(|b| app.join(b).join("External Extensions"))
        .collect()
}

#[cfg(target_os = "macos")]
fn macos_firefox_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    vec![home.join("Library/Application Support/Mozilla/NativeMessagingHosts")]
}

#[cfg(target_os = "linux")]
fn linux_chromium_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let cfg = home.join(".config");
    ["google-chrome", "microsoft-edge", "BraveSoftware/Brave-Browser", "chromium", "vivaldi", "net.imput.helium"]
        .iter()
        .map(|b| cfg.join(b).join("NativeMessagingHosts"))
        .collect()
}

#[cfg(target_os = "linux")]
fn linux_external_ext_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let cfg = home.join(".config");
    ["google-chrome", "microsoft-edge", "BraveSoftware/Brave-Browser"]
        .iter()
        .map(|b| cfg.join(b).join("External Extensions"))
        .collect()
}

#[cfg(target_os = "linux")]
fn linux_firefox_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    vec![home.join(".mozilla/native-messaging-hosts")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_host_invocation_detects_chrome_and_firefox_launches() {
        assert!(is_native_host_invocation(&[
            "webferry.exe".into(),
            "chrome-extension://abcdefghijklmnopabcdefghijklmnop/".into(),
            "--parent-window=12345".into(),
        ]));
        assert!(is_native_host_invocation(&[
            "webferry".into(),
            "/home/u/.mozilla/native-messaging-hosts/com.webferry.host.json".into(),
            "companion@webferry.app".into(),
        ]));
        assert!(!is_native_host_invocation(&["webferry".into(), "--list".into()]));
    }

    #[test]
    fn manifests_format_origins_and_extensions_correctly() {
        let exe = Path::new("/usr/local/bin/webferry");
        let cr = build_chromium_manifest(exe, &["abcdefghijklmnopabcdefghijklmnop".into()]);
        assert_eq!(cr["name"], NATIVE_HOST_NAME);
        assert_eq!(cr["allowed_origins"][0], "chrome-extension://abcdefghijklmnopabcdefghijklmnop/");

        let ff = build_firefox_manifest(exe);
        assert_eq!(ff["allowed_extensions"][0], FIREFOX_EXTENSION_ID);
    }
}
