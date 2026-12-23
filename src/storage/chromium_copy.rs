//! Direct Chromium -> Chromium binary migration (re-encrypted Cookies, merged LS LevelDB, parallel IDB copy).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rayon::prelude::*;

use crate::pipeline::site_filter::matches_site;
use crate::pipeline::watch::Watch;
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
                Some(f) => matches_site(&c.domain, f),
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
            if !matches_site(&origin, filter) {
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
/// Returns `(origins, bytes_out, files_that_could_not_be_copied)`.
pub fn copy_chromium_indexeddb(
    src_profile: &Path,
    dst_profile: &Path,
    domain_filter: Option<&HashSet<String>>,
    dry_run: bool,
    watch: &Watch,
) -> Result<(u64, u64, u64)> {
    let src_idb = src_profile.join("IndexedDB");
    if !src_idb.is_dir() {
        return Ok((0, 0, 0));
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
                if !matches_site(&origin, f) {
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

    let sites = watch.sites(dirs.len());
    let copies: Vec<Copied> = dirs
        .par_iter()
        .filter_map(|(src_dir, name)| {
            sites.run(|| {
                let mut copied = copy_dir_recursive(src_dir, &dst_idb.join(name), dry_run, true);
                let blob_name = name.replace(".leveldb", ".blob");
                let src_blob = src_idb.join(&blob_name);
                if src_blob.is_dir() {
                    copied.add(copy_dir_recursive(&src_blob, &dst_idb.join(&blob_name), dry_run, false));
                }
                copied
            })
        })
        .collect();

    let origins = copies.len() as u64;
    let mut total = Copied::default();
    copies.into_iter().for_each(|c| total.add(c));
    Ok((origins, total.bytes, total.failed))
}

#[derive(Default)]
struct Copied {
    bytes: u64,
    failed: u64,
}

impl Copied {
    fn add(&mut self, other: Copied) {
        self.bytes += other.bytes;
        self.failed += other.failed;
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path, dry_run: bool, skip_locks: bool) -> Copied {
    if !dry_run {
        let _ = fs::create_dir_all(dst);
    }
    let mut total = Copied::default();
    let Ok(rd) = fs::read_dir(src) else { return Copied { bytes: 0, failed: 1 } };
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        if skip_locks && matches!(name, "LOCK" | "LOG" | "LOG.old") {
            continue;
        }
        let target = dst.join(name);
        if p.is_dir() {
            total.add(copy_dir_recursive(&p, &target, dry_run, false));
        } else if p.is_file() {
            if dry_run {
                total.bytes += fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            } else {
                match fs::copy(&p, &target) {
                    Ok(n) => total.bytes += n,
                    Err(_) => total.failed += 1,
                }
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
