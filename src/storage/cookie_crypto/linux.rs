//! Linux Secret Service (`v11`) and basic store (`v10` / `"peanuts"`) PBKDF2-HMAC-SHA1 (1 iter).

use std::process::Command;

use super::derive_pbkdf2_aes128_key;

const LINUX_ITERATIONS: u32 = 1;

/// Queries `secret-tool` for the browser's Secret Service password (`v11`), or falls back to `v10` `"peanuts"`.
pub fn derive_linux_cookie_key(browser: &str) -> (&'static [u8; 3], [u8; 16]) {
    for app in secret_service_apps(browser) {
        if let Some(secret) = query_secret_tool(app) {
            return (b"v11", derive_pbkdf2_aes128_key(secret.as_bytes(), LINUX_ITERATIONS));
        }
    }
    (b"v10", derive_pbkdf2_aes128_key(b"peanuts", LINUX_ITERATIONS))
}

fn secret_service_apps(browser: &str) -> &'static [&'static str] {
    let b = browser.to_lowercase();
    if b.contains("sandbox") {
        &[]
    } else if b.contains("helium") {
        &["helium", "chromium"]
    } else if b.contains("brave") {
        &["brave"]
    } else if b.contains("edge") {
        &["microsoft-edge"]
    } else if b.contains("vivaldi") {
        &["vivaldi"]
    } else if b.contains("opera") {
        &["opera"]
    } else if b.contains("chromium") {
        &["chromium"]
    } else {
        &["chrome", "chromium"]
    }
}

fn query_secret_tool(application: &str) -> Option<String> {
    let out = Command::new("secret-tool")
        .args(["lookup", "application", application])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let secret = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!secret.is_empty()).then_some(secret)
}
