//! Pure-Rust Firefox `ls/data.sqlite` (Snappy) -> Chromium `Local Storage/leveldb` transcoder.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rayon::prelude::*;
use rusqlite::types::ValueRef;

use crate::gecko::folder_to_origin;

use super::cookies::open_sqlite_ro;
use super::leveldb_write::merge_into_leveldb;
use super::varint::push_varint;

const WEBKIT_EPOCH_OFFSET_SEC: u64 = 11_644_473_600;

#[derive(Debug, Default, Clone)]
pub struct LocalStorageStats {
    pub origins: u64,
    pub keys: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub errors: u64,
}

fn decode_ff_ls_value(raw: &[u8], conversion_type: i64, compression_type: i64) -> Result<String> {
    let owned;
    let bytes: &[u8] = if compression_type == 1 {
        owned = snap::raw::Decoder::new().decompress_vec(raw)?;
        &owned
    } else {
        raw
    };

    if conversion_type == 1 {
        Ok(String::from_utf8_lossy(bytes).into_owned())
    } else {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }
}

fn encode_chromium_ls_str(s: &str) -> Vec<u8> {
    if s.chars().all(|c| (c as u32) <= 0xFF) {
        let mut out = Vec::with_capacity(1 + s.len());
        out.push(0x01);
        out.extend(s.chars().map(|c| c as u8));
        out
    } else {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut out = Vec::with_capacity(1 + units.len() * 2);
        out.push(0x00);
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    }
}

fn encode_meta_proto(last_mod_wk_us: u64, size_bytes: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(20);
    out.push(0x08);
    push_varint(&mut out, last_mod_wk_us);
    out.push(0x10);
    push_varint(&mut out, size_bytes);
    out
}

/// Transcodes all Firefox `storage/default/*/ls/data.sqlite` stores into Chromium's LevelDB.
pub fn transcode_localstorage<F>(
    ff_profile: &Path,
    chromium_profile_dir: &Path,
    domain_filter: Option<&HashSet<String>>,
    dry_run: bool,
    mut on_origin: F,
) -> Result<LocalStorageStats>
where
    F: FnMut(&str, u64),
{
    let mut stats = LocalStorageStats::default();
    let default_dir = ff_profile.join("storage").join("default");
    if !default_dir.is_dir() {
        return Ok(stats);
    }

    let now_wk_us = (SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + WEBKIT_EPOCH_OFFSET_SEC)
        * 1_000_000;

    let mut targets: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry in fs::read_dir(&default_dir)?.flatten() {
        let folder = entry.path();
        let ls_db = folder.join("ls").join("data.sqlite");
        if !ls_db.is_file() {
            continue;
        }
        let Some(fname) = folder.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(origin) = folder_to_origin(fname) else { continue };
        if let Some(filter) = domain_filter {
            let ol = origin.to_lowercase();
            if !filter.iter().any(|d| ol.contains(d)) {
                continue;
            }
        }
        targets.push((origin, ls_db));
    }
    targets.sort_by(|a, b| a.0.cmp(&b.0));

    // Read & decompress all Firefox localStorage SQLite databases in parallel across CPU cores.
    let per_origin: Vec<_> = targets
        .par_iter()
        .map(|(origin, ls_db)| read_single_ls_origin(origin, ls_db, now_wk_us))
        .collect();

    let mut entries: Vec<(Vec<u8>, Vec<u8>)> = vec![(b"VERSION".to_vec(), b"1".to_vec())];
    for res in per_origin {
        stats.bytes_in += res.bytes_in;
        stats.errors += res.errors;
        if res.keys > 0 {
            stats.origins += 1;
            stats.keys += res.keys;
            entries.extend(res.entries);
            on_origin(&res.origin, res.keys);
        }
    }

    if stats.keys > 0 && !dry_run {
        let ldb_dir = chromium_profile_dir.join("Local Storage").join("leveldb");
        stats.bytes_out = merge_into_leveldb(&ldb_dir, entries, b"leveldb.BytewiseComparator")?;
    } else {
        stats.bytes_out = entries.iter().map(|(k, v)| (k.len() + v.len()) as u64).sum();
    }

    Ok(stats)
}

struct OriginLsBatch {
    origin: String,
    keys: u64,
    bytes_in: u64,
    errors: u64,
    entries: Vec<(Vec<u8>, Vec<u8>)>,
}

fn read_single_ls_origin(origin: &str, ls_db: &Path, now_wk_us: u64) -> OriginLsBatch {
    let mut batch = OriginLsBatch {
        origin: origin.to_string(),
        keys: 0,
        bytes_in: 0,
        errors: 0,
        entries: Vec::new(),
    };
    let Ok(conn) = open_sqlite_ro(ls_db) else {
        batch.errors = 1;
        return batch;
    };
    let Ok(mut stmt) = conn.prepare("SELECT key, value, conversion_type, compression_type FROM data") else {
        batch.errors = 1;
        return batch;
    };
    let Ok(mut rows) = stmt.query([]) else {
        batch.errors = 1;
        return batch;
    };

    let mut origin_size = 0u64;
    while let Ok(Some(r)) = rows.next() {
        let Ok(key) = r.get::<_, String>(0) else { continue };
        let conv: i64 = r.get(2).unwrap_or(0);
        let comp: i64 = r.get(3).unwrap_or(0);

        let val_str = match r.get_ref(1) {
            Ok(ValueRef::Text(b)) => {
                batch.bytes_in += b.len() as u64;
                String::from_utf8_lossy(b).into_owned()
            }
            Ok(ValueRef::Blob(b)) => {
                batch.bytes_in += b.len() as u64;
                match decode_ff_ls_value(b, conv, comp) {
                    Ok(s) => s,
                    Err(_) => {
                        batch.errors += 1;
                        continue;
                    }
                }
            }
            _ => continue,
        };

        let mut lkey = Vec::with_capacity(origin.len() + key.len() + 4);
        lkey.push(b'_');
        lkey.extend_from_slice(origin.as_bytes());
        lkey.push(0x00);
        lkey.extend_from_slice(&encode_chromium_ls_str(&key));

        let lval = encode_chromium_ls_str(&val_str);
        origin_size += (key.len() + val_str.len()) as u64;
        batch.keys += 1;
        batch.entries.push((lkey, lval));
    }

    if batch.keys > 0 {
        let mut meta_k = Vec::with_capacity(5 + origin.len());
        meta_k.extend_from_slice(b"META:");
        meta_k.extend_from_slice(origin.as_bytes());
        batch.entries.push((meta_k, encode_meta_proto(now_wk_us, origin_size)));

        let mut acc_k = Vec::with_capacity(11 + origin.len());
        acc_k.extend_from_slice(b"METAACCESS:");
        acc_k.extend_from_slice(origin.as_bytes());
        let mut acc_v = vec![0x08];
        push_varint(&mut acc_v, now_wk_us);
        batch.entries.push((acc_k, acc_v));
    }

    batch
}
