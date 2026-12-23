//! Transcodes Chromium `Local Storage/leveldb` directly into Firefox `storage/default/*/ls/data.sqlite`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rayon::prelude::*;
use rusqlite::{Connection, params};

use crate::pipeline::site_filter::matches_site;
use crate::gecko::{encode_ls_usage, encode_metadata_v2, origin_to_ff_folder};
use crate::storage::leveldb_read::read_leveldb_entries;

const FF_LS_DDL: &str = "
PRAGMA user_version = 80;
CREATE TABLE IF NOT EXISTS database(
    origin TEXT NOT NULL,
    usage INTEGER NOT NULL DEFAULT 0,
    last_vacuum_time INTEGER NOT NULL DEFAULT 0,
    last_analyze_time INTEGER NOT NULL DEFAULT 0,
    last_vacuum_size INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS data(
    key TEXT PRIMARY KEY,
    utf16_length INTEGER NOT NULL,
    conversion_type INTEGER NOT NULL,
    compression_type INTEGER NOT NULL,
    last_access_time INTEGER NOT NULL DEFAULT 0,
    value BLOB NOT NULL
);
";

#[derive(Debug, Default, Clone)]
pub struct ChromiumToGeckoLsStats {
    pub origins: u64,
    pub keys: u64,
    /// Origins that could not be written.
    pub failed: u64,
    pub bytes_out: u64,
}

fn decode_chromium_ls_str(raw: &[u8]) -> Option<String> {
    let (&enc, payload) = raw.split_first()?;
    if enc == 0x01 {
        Some(payload.iter().map(|&b| b as char).collect())
    } else if enc == 0x00 {
        let units: Vec<u16> = payload
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    } else {
        Some(String::from_utf8_lossy(raw).into_owned())
    }
}

/// Reads Chromium's `Local Storage/leveldb` and writes native Firefox `ls/data.sqlite` stores in parallel.
pub fn transcode_chromium_ls_to_firefox(
    chromium_profile_dir: &Path,
    ff_profile: &Path,
    domain_filter: Option<&HashSet<String>>,
    dry_run: bool,
) -> Result<ChromiumToGeckoLsStats> {
    let mut stats = ChromiumToGeckoLsStats::default();
    let ldb_dir = chromium_profile_dir.join("Local Storage").join("leveldb");
    if !ldb_dir.is_dir() {
        return Ok(stats);
    }

    let live = read_leveldb_entries(&ldb_dir);
    let mut by_origin: HashMap<String, Vec<(String, String)>> = HashMap::new();

    for (k, v) in live {
        // Chromium LS item key format: b'_' + origin + b'\x00' + encoded_key
        if !k.starts_with(b"_") {
            continue;
        }
        let rest = &k[1..];
        let Some(sep) = rest.iter().position(|&b| b == 0x00) else { continue };
        let origin = String::from_utf8_lossy(&rest[..sep]).into_owned();
        if !(origin.starts_with("http://") || origin.starts_with("https://")) {
            continue;
        }
        if let Some(filter) = domain_filter {
            if !matches_site(&origin, filter) {
                continue;
            }
        }
        let Some(key_str) = decode_chromium_ls_str(&rest[sep + 1..]) else { continue };
        let Some(val_str) = decode_chromium_ls_str(&v) else { continue };
        by_origin.entry(origin).or_default().push((key_str, val_str));
    }

    let now_us = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros() as i64;
    let origins_vec: Vec<(String, Vec<(String, String)>)> = by_origin.into_iter().collect();
    let default_dir = ff_profile.join("storage").join("default");

    let results: Vec<(u64, u64)> = origins_vec
        .par_iter()
        .filter_map(|(origin, items)| {
            let folder = origin_to_ff_folder(origin)?;
            let nkeys = items.len() as u64;
            if dry_run {
                let est: u64 = items.iter().map(|(k, v)| (k.len() + v.len()) as u64).sum();
                return Some((nkeys, est));
            }
            let origin_dir = default_dir.join(folder);
            let ls_dir = origin_dir.join("ls");
            fs::create_dir_all(&ls_dir).ok()?;
            let db_path = ls_dir.join("data.sqlite");
            let mut conn = Connection::open(&db_path).ok()?;
            conn.execute_batch(FF_LS_DDL).ok()?;

            let mut total_usage = 0u64;
            let tx = conn.transaction().ok()?;
            {
                let mut ins = tx
                    .prepare(
                        "INSERT OR REPLACE INTO data(key, utf16_length, conversion_type, compression_type, last_access_time, value) VALUES (?1,?2,1,?3,?4,?5)",
                    )
                    .ok()?;
                let mut encoder = snap::raw::Encoder::new();
                for (k, v) in items {
                    let u16_len = v.encode_utf16().count() as i64;
                    let key_u16 = k.encode_utf16().count() as u64;
                    total_usage += key_u16 + u16_len as u64;

                    let raw = v.as_bytes();
                    let (comp_type, blob) = if raw.len() > 64 {
                        match encoder.compress_vec(raw) {
                            Ok(c) if c.len() < raw.len() => (1i64, c),
                            _ => (0i64, raw.to_vec()),
                        }
                    } else {
                        (0i64, raw.to_vec())
                    };
                    let _ = ins.execute(params![k, u16_len, comp_type, now_us, blob]);
                }
            }
            let _ = tx.execute("DELETE FROM database", []);
            let _ = tx.execute(
                "INSERT INTO database(origin, usage, last_vacuum_time, last_analyze_time, last_vacuum_size) VALUES (?1, ?2, ?3, 0, 0)",
                params![origin, total_usage as i64, now_us],
            );
            tx.commit().ok()?;
            drop(conn);

            let _ = fs::write(ls_dir.join("usage"), encode_ls_usage(total_usage));
            if !origin_dir.join(".metadata-v2").exists() {
                let _ = fs::write(origin_dir.join(".metadata-v2"), encode_metadata_v2(origin, 0, total_usage));
            }
            let sz = fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
            Some((nkeys, sz))
        })
        .collect();

    stats.failed = (origins_vec.len() - results.len()) as u64;
    for (nkeys, sz) in results {
        stats.origins += 1;
        stats.keys += nkeys;
        stats.bytes_out += sz;
    }

    Ok(stats)
}
