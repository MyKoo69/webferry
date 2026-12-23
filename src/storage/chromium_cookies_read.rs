//! Reads Chromium `Cookies` SQLite into portable `CookieRecord`s and writes `CookieRecord`s into Chromium.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{Connection, params};

use super::cookie_crypto::CookieCipher;
use super::cookie_crypto::decrypt::DecryptOutcome;
use super::cookie_record::CookieRecord;
use super::cookies::{chromium_cookies_db_path, open_sqlite_ro};

const WEBKIT_EPOCH_OFFSET_SEC: i64 = 11_644_473_600;

const CHROMIUM_COOKIES_V24_DDL: &str = "
CREATE TABLE IF NOT EXISTS meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
CREATE TABLE IF NOT EXISTS cookies(
    creation_utc INTEGER NOT NULL,
    host_key TEXT NOT NULL,
    top_frame_site_key TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    encrypted_value BLOB NOT NULL,
    path TEXT NOT NULL,
    expires_utc INTEGER NOT NULL,
    is_secure INTEGER NOT NULL,
    is_httponly INTEGER NOT NULL,
    last_access_utc INTEGER NOT NULL,
    has_expires INTEGER NOT NULL,
    is_persistent INTEGER NOT NULL,
    priority INTEGER NOT NULL,
    samesite INTEGER NOT NULL,
    source_scheme INTEGER NOT NULL,
    source_port INTEGER NOT NULL,
    last_update_utc INTEGER NOT NULL,
    source_type INTEGER NOT NULL,
    has_cross_site_ancestor INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS cookies_unique_index ON cookies(
    host_key, top_frame_site_key, has_cross_site_ancestor, name, path, source_scheme, source_port
);
";

#[derive(Debug, Default, Clone)]
pub struct ChromiumCookieExtractStats {
    pub extracted: u64,
    pub skipped_v20: u64,
    pub skipped_expired: u64,
    pub decrypt_failed: u64,
}

/// Extracts and decrypts `v10`/`v11`/plaintext cookies from a Chromium profile (`v20` ABE skipped cleanly).
pub fn extract_chromium_cookies(
    browser_name: &str,
    user_data_dir: &Path,
    profile_dir: &Path,
    domain_filter: Option<&HashSet<String>>,
) -> Result<(Vec<CookieRecord>, ChromiumCookieExtractStats)> {
    let mut stats = ChromiumCookieExtractStats::default();
    let db_path = chromium_cookies_db_path(profile_dir);
    if !db_path.is_file() {
        return Ok((Vec::new(), stats));
    }

    let cipher = CookieCipher::for_target(browser_name, user_data_dir)?;
    let conn = open_sqlite_ro(&db_path)?;
    let db_ver: i64 = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(24);

    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
    let mut stmt = conn.prepare(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure, is_httponly, samesite, has_expires, top_frame_site_key FROM cookies",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();

    while let Some(r) = rows.next()? {
        let top_key: String = r.get(10).unwrap_or_default();
        if !top_key.is_empty() {
            continue; // skip partitioned cookies
        }
        let host: String = r.get(0).unwrap_or_default();
        if host.is_empty() {
            continue;
        }
        if let Some(filter) = domain_filter {
            let hl = host.to_lowercase();
            if !filter.iter().any(|d| hl.contains(d)) {
                continue;
            }
        }

        let has_exp: i64 = r.get(9).unwrap_or(0);
        let exp_wk_us: i64 = r.get(5).unwrap_or(0);
        let expires_sec = if has_exp != 0 && exp_wk_us > 0 {
            let unix = (exp_wk_us as f64 / 1_000_000.0) - WEBKIT_EPOCH_OFFSET_SEC as f64;
            if unix < now {
                stats.skipped_expired += 1;
                continue;
            }
            Some(unix)
        } else {
            None
        };

        let plain_col: String = r.get(2).unwrap_or_default();
        let enc_col: Vec<u8> = r.get(3).unwrap_or_default();
        let val = if !plain_col.is_empty() {
            plain_col
        } else {
            match cipher.decrypt_cookie(&host, &enc_col, db_ver) {
                DecryptOutcome::Plain(v) => v,
                DecryptOutcome::SkippedAppBound => {
                    stats.skipped_v20 += 1;
                    continue;
                }
                DecryptOutcome::Failed => {
                    stats.decrypt_failed += 1;
                    continue;
                }
            }
        };

        let secure = r.get::<_, i64>(6).unwrap_or(0) != 0;
        let path: String = r.get(4).unwrap_or_else(|_| "/".to_string());
        let host_only = !host.starts_with('.');
        out.push(CookieRecord {
            name: r.get(1).unwrap_or_default(),
            value: val,
            domain: host,
            path: if path.starts_with('/') { path } else { "/".to_string() },
            expires_sec,
            secure,
            http_only: r.get::<_, i64>(7).unwrap_or(0) != 0,
            same_site: CookieRecord::same_site_from_code(r.get::<_, i32>(8).unwrap_or(1)),
            host_only,
        });
        stats.extracted += 1;
    }

    Ok((out, stats))
}

/// Writes portable `CookieRecord`s into a Chromium profile's `Cookies` SQLite v24.
pub fn write_cookie_records_to_chromium(
    records: &[CookieRecord],
    browser_name: &str,
    user_data_dir: &Path,
    profile_dir: &Path,
    dry_run: bool,
) -> Result<u64> {
    if records.is_empty() || dry_run {
        return Ok(records.len() as u64);
    }

    let cipher = CookieCipher::for_target(browser_name, user_data_dir)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
    let now_wk_us = ((now as i64) + WEBKIT_EPOCH_OFFSET_SEC) * 1_000_000;
    let max_exp = now + 400.0 * 86_400.0;

    let cookies_db = chromium_cookies_db_path(profile_dir);
    if let Some(parent) = cookies_db.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut conn = Connection::open(&cookies_db)?;
    conn.execute_batch(CHROMIUM_COOKIES_V24_DDL)?;
    let tx = conn.transaction()?;
    tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('mmap_status', '-1')", [])?;
    tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('version', '24')", [])?;
    tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('last_compatible_version', '24')", [])?;

    let mut written = 0u64;
    {
        let mut ins = tx.prepare(
            "INSERT OR REPLACE INTO cookies(
                creation_utc, host_key, top_frame_site_key, name, value, encrypted_value,
                path, expires_utc, is_secure, is_httponly, last_access_utc,
                has_expires, is_persistent, priority, samesite, source_scheme,
                source_port, last_update_utc, source_type, has_cross_site_ancestor
            ) VALUES (?1,?2,'',?3,'',?4,?5,?6,?7,?8,?9,?10,?10,1,?11,?12,?13,?9,0,0)",
        )?;
        for (i, c) in records.iter().enumerate() {
            let host_key = if c.host_only {
                c.domain.trim_start_matches('.').to_string()
            } else if c.domain.starts_with('.') {
                c.domain.clone()
            } else {
                format!(".{}", c.domain)
            };
            let enc_val = cipher.encrypt_v24(&host_key, &c.value)?;
            let has_expires = i32::from(c.expires_sec.is_some());
            let exp_us = c
                .expires_sec
                .map(|s| ((s.min(max_exp) + WEBKIT_EPOCH_OFFSET_SEC as f64) * 1_000_000.0) as i64)
                .unwrap_or(0);
            let sec = i32::from(c.secure);
            let ho = i32::from(c.http_only);
            let ss = c.same_site_code();
            let scheme = if c.secure { 2 } else { 1 };
            let port = if c.secure { 443 } else { 80 };
            ins.execute(params![
                now_wk_us + i as i64 + 1,
                host_key,
                c.name,
                enc_val,
                c.path,
                exp_us,
                sec,
                ho,
                now_wk_us,
                has_expires,
                ss,
                scheme,
                port,
            ])?;
            written += 1;
        }
    }
    tx.commit()?;
    Ok(written)
}
