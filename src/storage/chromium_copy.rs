//! Direct Chromium -> Chromium binary migration (re-encrypted Cookies, merged LS LevelDB, parallel IDB copy).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rayon::prelude::*;

use crate::blink::chromium_idb_dir_to_origin;
use crate::storage::chromium_cookies_read::{
    ChromiumCookieExtractStats, extract_chromium_cookies, write_cookie_records_to_chromium,
};
use crate::storage::cookie_record::CookieRecord;
use crate::storage::leveldb_read::read_leveldb_entries;
use crate::storage::leveldb_write::merge_into_leveldb;

/// Copies cookies between Chromium profiles (uses `override_cookies` from the extension bridge if provided).
pub fn copy_chromium_cookies(
    src_browser: &str,
    src_ud: &Path,
    src_profile: &Path,
    dst_browser: &str,
    dst_ud: &Path,
    dst_profile: &Path,
    domain_filter: Option<&HashSet<String>>,
    override_cookies: Option<&[CookieRecord]>,
    dry_run: bool,
) -> Result<(u64, ChromiumCookieExtractStats)> {
    if let Some(ext_cookies) = override_cookies {
        let filtered: Vec<CookieRecord> = ext_cookies
            .iter()
            .filter(|c| match domain_filter {
                Some(f) => {
                    let dl = c.domain.to_lowercase();
                    f.iter().any(|d| dl.contains(d))
                }
                None => true,
            })
            .cloned()
            .collect();
        let written = write_cookie_records_to_chromium(&filtered, dst_browser, dst_ud, dst_profile, dry_run)?;
        return Ok((
            written,
            ChromiumCookieExtractStats {
                extracted: filtered.len() as u64,
                ..Default::default()
            },
        ));
    }

    let (records, estats) = extract_chromium_cookies(src_browser, src_ud, src_profile, domain_filter)?;
    let written = write_cookie_records_to_chromium(&records, dst_browser, dst_ud, dst_profile, dry_run)?;
    Ok((written, estats))
}

/// Merges Chromium `Local Storage/leveldb` entries directly into another Chromium profile (zero re-encoding).
/// Returns `(item_count, unique_origins, bytes_out)`.
pub fn copy_chromium_localstorage(
    src_profile: &Path,
    dst_profile: &Path,
    domain_filter: Option<&HashSet<String>>,
    dry_run: bool,
) -> Result<(u64, u64, u64)> {
    let src_ldb = src_profile.join("Local Storage").join("leveldb");
    if !src_ldb.is_dir() {
        return Ok((0, 0, 0));
    }
    let live = read_leveldb_entries(&src_ldb);
    let mut entries = Vec::with_capacity(live.len() + 1);
    entries.push((b"VERSION".to_vec(), b"1".to_vec()));

    let mut item_count = 0u64;
    let mut origins = HashSet::new();
    for (k, v) in live {
        if k == b"VERSION" {
            continue;
        }
        let origin = extract_ls_key_origin(&k).unwrap_or_default();
        if let Some(filter) = domain_filter {
            let ol = origin.to_lowercase();
            if !filter.iter().any(|d| ol.contains(d)) {
                continue;
            }
        }
        if k.starts_with(b"_") {
            item_count += 1;
            if !origin.is_empty() {
                origins.insert(origin);
            }
        }
        entries.push((k, v));
    }

    let bytes = if dry_run || entries.len() <= 1 {
        entries.iter().map(|(k, v)| (k.len() + v.len()) as u64).sum()
    } else {
        let dst_ldb = dst_profile.join("Local Storage").join("leveldb");
        merge_into_leveldb(&dst_ldb, entries, b"leveldb.BytewiseComparator")?
    };
    Ok((item_count, origins.len() as u64, bytes))
}

/// Copies Chromium `IndexedDB/*.indexeddb.leveldb` (+ `.indexeddb.blob`) directly in parallel with Rayon.
pub fn copy_chromium_indexeddb(
    src_profile: &Path,
    dst_profile: &Path,
    domain_filter: Option<&HashSet<String>>,
    dry_run: bool,
) -> Result<(u64, u64)> {
    let src_idb = src_profile.join("IndexedDB");
    if !src_idb.is_dir() {
        return Ok((0, 0));
    }

    let dirs: Vec<(PathBuf, String)> = fs::read_dir(&src_idb)?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            let origin = chromium_idb_dir_to_origin(&name)?;
            if let Some(f) = domain_filter {
                let ol = origin.to_lowercase();
                if !f.iter().any(|d| ol.contains(d)) {
                    return None;
                }
            }
            Some((p, name))
        })
        .collect();

    let dst_idb = dst_profile.join("IndexedDB");
    if !dry_run {
        fs::create_dir_all(&dst_idb)?;
    }

    let sizes: Vec<u64> = dirs
        .par_iter()
        .map(|(src_dir, name)| {
            let mut copied = copy_dir_recursive(src_dir, &dst_idb.join(name), dry_run, true);
            let blob_name = name.replace(".leveldb", ".blob");
            let src_blob = src_idb.join(&blob_name);
            if src_blob.is_dir() {
                copied += copy_dir_recursive(&src_blob, &dst_idb.join(&blob_name), dry_run, false);
            }
            copied
        })
        .collect();

    Ok((sizes.len() as u64, sizes.into_iter().sum()))
}

fn copy_dir_recursive(src: &Path, dst: &Path, dry_run: bool, skip_locks: bool) -> u64 {
    if !dry_run {
        let _ = fs::create_dir_all(dst);
    }
    let mut total = 0u64;
    let Ok(rd) = fs::read_dir(src) else { return 0 };
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        if skip_locks && matches!(name, "LOCK" | "LOG" | "LOG.old") {
            continue;
        }
        let target = dst.join(name);
        if p.is_dir() {
            total += copy_dir_recursive(&p, &target, dry_run, false);
        } else if p.is_file() {
            if dry_run {
                total += fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            } else if let Ok(n) = fs::copy(&p, &target) {
                total += n;
            }
        }
    }
    total
}

fn extract_ls_key_origin(key: &[u8]) -> Option<String> {
    if let Some(rest) = key.strip_prefix(b"_") {
        let sep = rest.iter().position(|&b| b == 0x00)?;
        Some(String::from_utf8_lossy(&rest[..sep]).into_owned())
    } else if let Some(rest) = key.strip_prefix(b"META:") {
        Some(String::from_utf8_lossy(rest).into_owned())
    } else if let Some(rest) = key.strip_prefix(b"METAACCESS:") {
        Some(String::from_utf8_lossy(rest).into_owned())
    } else {
        None
    }
}
