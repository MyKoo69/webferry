//! Engine-neutral cookie model shared across Gecko, Chromium, and the companion WebExtension bridge.

use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::cookies::open_sqlite_ro;

/// Portable cookie representation exchanged between storage engines and the WebExtension.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieRecord {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    /// Unix timestamp in seconds, or `None` for session cookies.
    pub expires_sec: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
    /// `"no_restriction"` (None), `"lax"`, or `"strict"`.
    pub same_site: String,
    #[serde(default)]
    pub host_only: bool,
}

impl CookieRecord {
    /// Converts `same_site` string to numeric code (`0=None, 1=Lax, 2=Strict`).
    pub fn same_site_code(&self) -> i32 {
        let code = match self.same_site.to_lowercase().as_str() {
            "none" | "no_restriction" => 0,
            "strict" => 2,
            _ => 1,
        };
        if code == 0 && !self.secure { 1 } else { code }
    }

    pub fn same_site_from_code(code: i32) -> String {
        match code {
            0 => "no_restriction".to_string(),
            2 => "strict".to_string(),
            _ => "lax".to_string(),
        }
    }
}

/// Extracts non-expired first-party cookies from a Firefox `cookies.sqlite` file.
pub fn extract_firefox_cookies(
    ff_profile: &Path,
    domain_filter: Option<&HashSet<String>>,
) -> Result<(Vec<CookieRecord>, u64)> {
    let ff_db = ff_profile.join("cookies.sqlite");
    if !ff_db.is_file() {
        return Ok((Vec::new(), 0));
    }
    let conn = open_sqlite_ro(&ff_db)?;
    let schema_ver: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let exp_div = if schema_ver >= 16 { 1000.0 } else { 1.0 };
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();

    let mut stmt = conn.prepare(
        "SELECT name, value, host, path, expiry, isSecure, isHttpOnly, sameSite, originAttributes FROM moz_cookies",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    let mut skipped_expired = 0u64;

    while let Some(r) = rows.next()? {
        let oa: String = r.get(8).unwrap_or_default();
        let host: String = r.get(2).unwrap_or_default();
        if !oa.is_empty() || host.is_empty() {
            continue;
        }
        if let Some(filter) = domain_filter {
            let hl = host.to_lowercase();
            if !filter.iter().any(|d| hl.contains(d)) {
                continue;
            }
        }
        let exp_raw: i64 = r.get(4).unwrap_or(0);
        let expires_sec = if exp_raw > 0 {
            let s = exp_raw as f64 / exp_div;
            if s < now {
                skipped_expired += 1;
                continue;
            }
            Some(s)
        } else {
            None
        };
        let secure = r.get::<_, i64>(5).unwrap_or(0) != 0;
        let path: String = r.get(3).unwrap_or_else(|_| "/".to_string());
        let host_only = !host.starts_with('.');
        out.push(CookieRecord {
            name: r.get(0).unwrap_or_default(),
            value: r.get(1).unwrap_or_default(),
            domain: host,
            path: if path.starts_with('/') { path } else { "/".to_string() },
            expires_sec,
            secure,
            http_only: r.get::<_, i64>(6).unwrap_or(0) != 0,
            same_site: CookieRecord::same_site_from_code(r.get::<_, i32>(7).unwrap_or(1)),
            host_only,
        });
    }
    Ok((out, skipped_expired))
}
