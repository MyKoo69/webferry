//! macOS Keychain lookup + PBKDF2-HMAC-SHA1 (1003 iterations) for Chromium `v10` cookie keys.

use std::process::Command;

use super::derive_pbkdf2_aes128_key;

const MACOS_ITERATIONS: u32 = 1003;

/// Looks up `<Browser> Safe Storage` in macOS Keychain, falling back to Chromium's `"peanuts"`.
pub fn derive_macos_cookie_key(browser: &str) -> [u8; 16] {
    let services = keychain_services_for_browser(browser);
    for service in services {
        if let Some(secret) = query_macos_keychain(service) {
            return derive_pbkdf2_aes128_key(secret.as_bytes(), MACOS_ITERATIONS);
        }
    }
    // Headless / sandbox / browsers launched with `--use-mock-keychain` use `"peanuts"`.
    derive_pbkdf2_aes128_key(b"peanuts", MACOS_ITERATIONS)
}

fn keychain_services_for_browser(browser: &str) -> &'static [&'static str] {
    let b = browser.to_lowercase();
    if b.contains("sandbox") {
        &[]
    } else if b.contains("helium") {
        &["Helium Safe Storage", "Chromium Safe Storage"]
    } else if b.contains("brave") {
        &["Brave Safe Storage"]
    } else if b.contains("edge") {
        &["Microsoft Edge Safe Storage"]
    } else if b.contains("vivaldi") {
        &["Vivaldi Safe Storage"]
    } else if b.contains("opera") {
        &["Opera Safe Storage"]
    } else if b.contains("arc") {
        &["Arc Safe Storage"]
    } else if b.contains("chromium") {
        &["Chromium Safe Storage"]
    } else {
        &["Chrome Safe Storage", "Chromium Safe Storage"]
    }
}

fn query_macos_keychain(service: &str) -> Option<String> {
    let out = Command::new("security")
        .args(["find-generic-password", "-w", "-s", service])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let secret = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!secret.is_empty()).then_some(secret)
}
