//! Writes portable `CookieRecord`s directly into Firefox `cookies.sqlite` (schema v17).

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{Connection, params};

use crate::storage::cookie_record::CookieRecord;

const FF_COOKIES_V17_DDL: &str = "
CREATE TABLE IF NOT EXISTS moz_cookies (
    id INTEGER PRIMARY KEY,
    originAttributes TEXT NOT NULL DEFAULT '',
    name TEXT,
    value TEXT,
    host TEXT,
    path TEXT,
    expiry INTEGER,
    lastAccessed INTEGER,
    creationTime INTEGER,
    isSecure INTEGER,
    isHttpOnly INTEGER,
    inBrowserElement INTEGER DEFAULT 0,
    sameSite INTEGER DEFAULT 0,
    schemeMap INTEGER DEFAULT 0,
    isPartitionedAttributeSet INTEGER DEFAULT 0,
    updateTime INTEGER,
    CONSTRAINT moz_uniqueid UNIQUE (name, host, path, originAttributes)
);
";

/// Inserts or replaces cookies in Firefox's `cookies.sqlite` (respecting ms vs sec expiry).
pub fn write_cookies_to_firefox(
    records: &[CookieRecord],
    ff_profile: &Path,
    dry_run: bool,
) -> Result<u64> {
    if records.is_empty() || dry_run {
        return Ok(records.len() as u64);
    }

    fs::create_dir_all(ff_profile)?;
    let db_path = ff_profile.join("cookies.sqlite");
    let mut conn = Connection::open(&db_path)?;

    let existing_ver: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if existing_ver == 0 {
        conn.execute_batch(FF_COOKIES_V17_DDL)?;
        conn.execute_batch("PRAGMA user_version = 17;")?;
    }
    let user_ver: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let exp_mult = if user_ver >= 16 { 1000.0 } else { 1.0 };

    let now_us = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros() as i64;
    let fallback_exp_sec = (now_us as f64 / 1_000_000.0) + 30.0 * 86_400.0;

    let tx = conn.transaction()?;
    let mut written = 0u64;
    {
        let mut ins = tx.prepare(
            "INSERT OR REPLACE INTO moz_cookies (
                originAttributes, name, value, host, path, expiry,
                lastAccessed, creationTime, isSecure, isHttpOnly,
                inBrowserElement, sameSite, schemeMap, isPartitionedAttributeSet, updateTime
            ) VALUES ('', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11, 0, ?6)",
        )?;
        for (i, c) in records.iter().enumerate() {
            let host = if c.host_only {
                c.domain.trim_start_matches('.').to_string()
            } else if c.domain.starts_with('.') {
                c.domain.clone()
            } else {
                format!(".{}", c.domain)
            };
            let exp_sec = c.expires_sec.unwrap_or(fallback_exp_sec);
            let expiry = (exp_sec * exp_mult) as i64;
            let scheme_map = if c.secure { 2 } else { 1 };
            ins.execute(params![
                c.name,
                c.value,
                host,
                c.path,
                expiry,
                now_us,
                now_us + i as i64,
                i32::from(c.secure),
                i32::from(c.http_only),
                c.same_site_code(),
                scheme_map,
            ])?;
            written += 1;
        }
    }
    tx.commit()?;
    Ok(written)
}
