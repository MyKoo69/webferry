//! Cross-platform Firefox `cookies.sqlite` -> Chromium `Cookies` v24 transcoder.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{Connection, OpenFlags, params};

use super::cookie_crypto::CookieCipher;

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
pub struct CookiesStats {
    pub extracted: u64,
    pub written: u64,
    pub skipped_expired: u64,
}

struct PreparedCookie {
    creation_us: i64,
    host: String,
    name: String,
    enc_val: Vec<u8>,
    path: String,
    expires_us: i64,
    is_secure: i32,
    is_httponly: i32,
    has_expires: i32,
    samesite: i32,
    source_scheme: i32,
    source_port: i32,
}

/// Escapes special URI characters so SQLite `file:` URIs work with spaces (e.g. macOS `Application Support`).
pub fn to_sqlite_immutable_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut escaped = String::with_capacity(raw.len() + 24);
    escaped.push_str("file:");
    for ch in raw.chars() {
        match ch {
            '%' => escaped.push_str("%25"),
            ' ' => escaped.push_str("%20"),
            '#' => escaped.push_str("%23"),
            '?' => escaped.push_str("%3F"),
            _ => escaped.push(ch),
        }
    }
    escaped.push_str("?immutable=1");
    escaped
}

/// Opens a SQLite DB read-only with `immutable=1` URI fallback for WAL-mode files.
pub fn open_sqlite_ro(path: &Path) -> Result<Connection> {
    let uri = to_sqlite_immutable_uri(path);
    Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .or_else(|_| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY))
    .map_err(Into::into)
}

/// Resolves the OS-specific Chromium Cookies SQLite path (`Network/Cookies` on Windows, `Cookies` on macOS/Linux).
pub fn chromium_cookies_db_path(profile_dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        profile_dir.join("Network").join("Cookies")
    }
    #[cfg(not(windows))]
    {
        if profile_dir.join("Network").join("Cookies").is_file() {
            profile_dir.join("Network").join("Cookies")
        } else {
            profile_dir.join("Cookies")
        }
    }
}

/// Transcodes Firefox `cookies.sqlite` directly into Chromium's `Cookies` SQLite v24.
pub fn transcode_cookies<F>(
    ff_profile: &Path,
    browser_name: &str,
    chromium_user_data: &Path,
    chromium_profile_dir: &Path,
    domain_filter: Option<&HashSet<String>>,
    dry_run: bool,
    mut on_progress: F,
) -> Result<CookiesStats>
where
    F: FnMut(u64, &str),
{
    let mut stats = CookiesStats::default();
    let ff_db = ff_profile.join("cookies.sqlite");
    if !ff_db.is_file() {
        return Ok(stats);
    }

    let ff_conn = open_sqlite_ro(&ff_db)?;
    let schema_ver: i64 = ff_conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let exp_div = if schema_ver >= 16 { 1000.0 } else { 1.0 };

    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
    let now_wk_us = ((now as i64) + WEBKIT_EPOCH_OFFSET_SEC) * 1_000_000;
    let max_exp = now + 400.0 * 86_400.0;

    let cipher = if dry_run {
        None
    } else {
        Some(CookieCipher::for_target(browser_name, chromium_user_data)?)
    };

    let mut stmt = ff_conn.prepare(
        "SELECT name, value, host, path, expiry, isSecure, isHttpOnly, sameSite, originAttributes FROM moz_cookies",
    )?;
    let mut rows = stmt.query([])?;
    let mut prepared = Vec::new();
    let mut idx = 0i64;

    while let Some(r) = rows.next()? {
        let origin_attr: String = r.get(8).unwrap_or_default();
        let host: String = r.get(2).unwrap_or_default();
        if !origin_attr.is_empty() || host.is_empty() {
            continue;
        }
        if let Some(filter) = domain_filter {
            let hl = host.to_lowercase();
            if !filter.iter().any(|d| hl.contains(d)) {
                continue;
            }
        }

        let expiry_raw: i64 = r.get(4).unwrap_or(0);
        let exp_sec = if expiry_raw > 0 { expiry_raw as f64 / exp_div } else { 0.0 };
        if exp_sec > 0.0 && exp_sec < now {
            stats.skipped_expired += 1;
            continue;
        }

        let name: String = r.get(0).unwrap_or_default();
        let value: String = r.get(1).unwrap_or_default();
        let path: String = r.get(3).unwrap_or_else(|_| "/".to_string());
        let is_secure: i32 = i32::from(r.get::<_, i64>(5).unwrap_or(0) != 0);
        let is_httponly: i32 = i32::from(r.get::<_, i64>(6).unwrap_or(0) != 0);
        let raw_ss: i32 = r.get::<_, i32>(7).unwrap_or(1);
        let mut samesite = if (0..=2).contains(&raw_ss) { raw_ss } else { 1 };
        if samesite == 0 && is_secure == 0 {
            samesite = 1;
        }

        let clean_path = if path.starts_with('/') { path } else { "/".to_string() };
        let has_expires = i32::from(exp_sec > 0.0);
        let expires_us = if has_expires == 1 {
            let clamped = exp_sec.min(max_exp);
            ((clamped + WEBKIT_EPOCH_OFFSET_SEC as f64) * 1_000_000.0) as i64
        } else {
            0
        };

        let enc_val = match &cipher {
            Some(c) => c.encrypt_v24(&host, &value)?,
            None => Vec::new(),
        };

        stats.extracted += 1;
        idx += 1;
        if stats.extracted % 150 == 0 {
            on_progress(stats.extracted, &host);
        }

        prepared.push(PreparedCookie {
            creation_us: now_wk_us + idx,
            host,
            name,
            enc_val,
            path: clean_path,
            expires_us,
            is_secure,
            is_httponly,
            has_expires,
            samesite,
            source_scheme: if is_secure == 1 { 2 } else { 1 },
            source_port: if is_secure == 1 { 443 } else { 80 },
        });
    }

    if !dry_run {
        let cookies_db = chromium_cookies_db_path(chromium_profile_dir);
        if let Some(parent) = cookies_db.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut cr_conn = Connection::open(&cookies_db)?;
        cr_conn.execute_batch(CHROMIUM_COOKIES_V24_DDL)?;
        let tx = cr_conn.transaction()?;
        tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('mmap_status', '-1')", [])?;
        tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('version', '24')", [])?;
        tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('last_compatible_version', '24')", [])?;
        {
            let mut ins = tx.prepare(
                "INSERT OR REPLACE INTO cookies(
                    creation_utc, host_key, top_frame_site_key, name, value, encrypted_value,
                    path, expires_utc, is_secure, is_httponly, last_access_utc,
                    has_expires, is_persistent, priority, samesite, source_scheme,
                    source_port, last_update_utc, source_type, has_cross_site_ancestor
                ) VALUES (?1,?2,'',?3,'',?4,?5,?6,?7,?8,?9,?10,?10,1,?11,?12,?13,?9,0,0)",
            )?;
            for c in &prepared {
                ins.execute(params![
                    c.creation_us,
                    c.host,
                    c.name,
                    c.enc_val,
                    c.path,
                    c.expires_us,
                    c.is_secure,
                    c.is_httponly,
                    now_wk_us,
                    c.has_expires,
                    c.samesite,
                    c.source_scheme,
                    c.source_port,
                ])?;
            }
        }
        tx.commit()?;
    }

    stats.written = prepared.len() as u64;
    Ok(stats)
}
