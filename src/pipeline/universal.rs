//! Universal N <-> N migration router supporting Gecko <-> Chromium and Chromium <-> Chromium.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Result, bail};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::pipeline::site_filter::matches_site;
use crate::blink::chromium_idb_dir_to_origin;
use crate::gecko::folder_to_origin;
use crate::storage::chromium_cookies_read::{extract_chromium_cookies, write_cookie_records_to_chromium};
use crate::storage::chromium_copy::{
    copy_chromium_cookies, copy_chromium_indexeddb, copy_chromium_localstorage,
};
use crate::storage::cookie_record::{CookieRecord, extract_firefox_cookies};
use crate::storage::cookies::transcode_cookies;
use crate::storage::gecko_write::cookies::write_cookies_to_firefox;
use crate::storage::gecko_write::indexeddb::{
    OriginToGeckoStats, invalidate_firefox_storage_cache, transcode_chromium_origin_to_firefox,
};
use crate::storage::gecko_write::localstorage::transcode_chromium_ls_to_firefox;
use crate::storage::indexeddb::transcode_origin_idb;
use crate::storage::localstorage::transcode_localstorage;

use super::open_state::{chromium_is_open, gecko_is_open};
use super::profiles::{discover_chromium_targets, discover_gecko_profiles};
use super::watch::Watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Gecko,
    Chromium,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserEndpoint {
    pub id: String,
    pub engine: EngineKind,
    pub browser: String,
    pub profile_name: String,
    pub user_data_dir: PathBuf,
    pub profile_dir: PathBuf,
    pub is_sandbox: bool,
}

impl BrowserEndpoint {
    /// Whether the browser is running, in which case its files must not be written.
    pub fn is_open(&self) -> bool {
        !self.is_sandbox
            && match self.engine {
                EngineKind::Gecko => gecko_is_open(&self.profile_dir),
                EngineKind::Chromium => chromium_is_open(&self.user_data_dir),
            }
    }
}

#[derive(Debug, Clone)]
pub struct UniversalOptions {
    pub cookies: bool,
    pub localstorage: bool,
    pub indexeddb: bool,
    pub dry_run: bool,
    pub domain_filter: HashSet<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalReport {
    pub direction: String,
    pub elapsed_sec: f64,
    pub cookies_written: u64,
    pub cookies_skipped_v20: u64,
    pub ls_origins: u64,
    pub ls_keys: u64,
    pub ls_failed: u64,
    pub idb_origins: u64,
    pub idb_dbs: u64,
    pub idb_records: u64,
    pub idb_blobs: u64,
    pub idb_failed: u64,
    pub bytes_out: u64,
}

/// Discovers every installed Gecko and Chromium browser profile as a unified endpoint list.
pub fn discover_all_endpoints(custom_output: Option<PathBuf>) -> Vec<BrowserEndpoint> {
    let mut out = Vec::new();
    for g in discover_gecko_profiles() {
        out.push(BrowserEndpoint {
            id: endpoint_id("gecko", &g.browser, &g.name),
            engine: EngineKind::Gecko,
            browser: g.browser,
            profile_name: g.name,
            user_data_dir: g.path.clone(),
            profile_dir: g.path,
            is_sandbox: false,
        });
    }
    for c in discover_chromium_targets(custom_output) {
        let prof_dir = c.profile_dir();
        out.push(BrowserEndpoint {
            id: endpoint_id("chromium", &c.browser, if c.profile_name.is_empty() { "Default" } else { &c.profile_name }),
            engine: EngineKind::Chromium,
            browser: c.browser,
            profile_name: c.profile_name,
            user_data_dir: c.user_data_dir,
            profile_dir: prof_dir,
            is_sandbox: c.is_sandbox,
        });
    }
    out
}

/// Names a profile by its folder and never by its position: the order of the list changes as soon as a browser
/// receives data, and callers keep IDs between two calls.
fn endpoint_id(engine: &str, browser: &str, folder: &str) -> String {
    let slug = browser.to_lowercase().replace([' ', '(', ')'], "-");
    format!("{engine}:{}:{folder}", slug.trim_matches('-'))
}

/// Resolves an endpoint by exact ID or case-insensitive browser/engine substring (e.g. `"firefox"`, `"helium"`).
pub fn find_endpoint(endpoints: &[BrowserEndpoint], query: &str) -> Option<BrowserEndpoint> {
    let q = query.trim().to_lowercase();
    if let Some(exact) = endpoints.iter().find(|e| e.id.to_lowercase() == q) {
        return Some(exact.clone());
    }
    endpoints
        .iter()
        .find(|e| !e.is_sandbox && (e.browser.to_lowercase().contains(&q) || e.id.to_lowercase().contains(&q)))
        .or_else(|| endpoints.iter().find(|e| e.browser.to_lowercase().contains(&q) || e.id.to_lowercase().contains(&q)))
        .cloned()
}

/// Executes a migration in ANY direction: Gecko -> Chromium, Chromium -> Gecko, or Chromium -> Chromium.
pub fn run_universal_migration(
    from: &BrowserEndpoint,
    to: &BrowserEndpoint,
    opts: &UniversalOptions,
    override_cookies: Option<&[CookieRecord]>,
) -> Result<UniversalReport> {
    run_watched_migration(from, to, opts, override_cookies, &Watch::default())
}

/// Same as [`run_universal_migration`], but can be followed and cancelled through `watch`.
pub fn run_watched_migration(
    from: &BrowserEndpoint,
    to: &BrowserEndpoint,
    opts: &UniversalOptions,
    override_cookies: Option<&[CookieRecord]>,
    watch: &Watch,
) -> Result<UniversalReport> {
    let t0 = Instant::now();
    let filter = (!opts.domain_filter.is_empty()).then_some(&opts.domain_filter);
    let mut rep = UniversalReport {
        direction: format!("{:?} ({}) -> {:?} ({})", from.engine, from.browser, to.engine, to.browser),
        ..Default::default()
    };

    match (from.engine, to.engine) {
        (EngineKind::Gecko, EngineKind::Chromium) => {
            if opts.cookies {
                if let Some(ext) = override_cookies {
                    rep.cookies_written = write_cookie_records_to_chromium(
                        &filter_cookie_slice(ext, filter), &to.browser, &to.user_data_dir, &to.profile_dir, opts.dry_run,
                    )?;
                } else {
                    let st = transcode_cookies(
                        &from.profile_dir, &to.browser, &to.user_data_dir, &to.profile_dir, filter, opts.dry_run, |_, _| {},
                    )?;
                    rep.cookies_written = st.written;
                }
            }
            if opts.localstorage {
                let st = transcode_localstorage(&from.profile_dir, &to.profile_dir, filter, opts.dry_run, |_, _| {})?;
                rep.ls_origins = st.origins;
                rep.ls_keys = st.keys;
                rep.ls_failed = st.errors;
                rep.bytes_out += st.bytes_out;
            }
            if opts.indexeddb {
                let targets = collect_ff_idb_dirs(&from.profile_dir, filter);
                let sites = watch.sites(targets.len());
                let results: Vec<_> = targets
                    .par_iter()
                    .filter_map(|(orig, dir)| {
                        sites.run(|| transcode_origin_idb(orig, dir, &to.profile_dir, opts.dry_run))
                    })
                    .collect();
                for r in results {
                    // A folder without any database, or a site that could not be written, is not a site copied.
                    let written = r.records_converted > 0 || r.records_failed == 0;
                    rep.idb_origins += u64::from(r.dbs_converted > 0 && written);
                    rep.idb_dbs += r.dbs_converted;
                    rep.idb_records += r.records_converted;
                    rep.idb_blobs += r.blobs_copied;
                    rep.idb_failed += r.records_failed;
                    rep.bytes_out += r.bytes_out;
                }
            }
        }

        (EngineKind::Chromium, EngineKind::Gecko) => {
            if opts.cookies {
                let cookies = if let Some(ext) = override_cookies {
                    filter_cookie_slice(ext, filter)
                } else {
                    let (recs, est) = extract_chromium_cookies(
                        &from.browser, &from.user_data_dir, &from.profile_dir, filter,
                    )?;
                    rep.cookies_skipped_v20 = est.skipped_v20;
                    recs
                };
                rep.cookies_written = write_cookies_to_firefox(&cookies, &to.profile_dir, opts.dry_run)?;
            }
            if opts.localstorage {
                let st = transcode_chromium_ls_to_firefox(&from.profile_dir, &to.profile_dir, filter, opts.dry_run)?;
                rep.ls_origins = st.origins;
                rep.ls_keys = st.keys;
                rep.ls_failed = st.failed;
                rep.bytes_out += st.bytes_out;
            }
            if opts.indexeddb {
                let dirs = collect_chromium_idb_dirs(&from.profile_dir, filter);
                let sites = watch.sites(dirs.len());
                let results: Vec<_> = dirs
                    .par_iter()
                    .filter_map(|d| {
                        sites.run(|| {
                            transcode_chromium_origin_to_firefox(d, &to.profile_dir, opts.dry_run)
                                .unwrap_or(OriginToGeckoStats { failed: 1, ..Default::default() })
                        })
                    })
                    .collect();
                for r in results {
                    rep.idb_failed += r.failed;
                    if r.dbs > 0 {
                        rep.idb_origins += 1;
                        rep.idb_dbs += r.dbs;
                        rep.idb_records += r.records;
                        rep.idb_blobs += r.blobs;
                        rep.bytes_out += r.bytes_out;
                    }
                }
            }
            if !opts.dry_run && (opts.localstorage || opts.indexeddb) {
                invalidate_firefox_storage_cache(&to.profile_dir);
            }
        }

        (EngineKind::Chromium, EngineKind::Chromium) => {
            if opts.cookies {
                let (w, est) = copy_chromium_cookies(
                    &from.browser, &from.user_data_dir, &from.profile_dir,
                    &to.browser, &to.user_data_dir, &to.profile_dir,
                    filter, override_cookies, opts.dry_run,
                )?;
                rep.cookies_written = w;
                rep.cookies_skipped_v20 = est.skipped_v20;
            }
            if opts.localstorage {
                let (keys, origins, bytes) =
                    copy_chromium_localstorage(&from.profile_dir, &to.profile_dir, filter, opts.dry_run)?;
                rep.ls_keys = keys;
                rep.ls_origins = origins;
                rep.bytes_out += bytes;
            }
            if opts.indexeddb {
                let (origs, bytes, failed) =
                    copy_chromium_indexeddb(&from.profile_dir, &to.profile_dir, filter, opts.dry_run, watch)?;
                rep.idb_origins = origs;
                rep.idb_failed = failed;
                rep.bytes_out += bytes;
            }
        }

        (EngineKind::Gecko, EngineKind::Gecko) => {
            if opts.cookies {
                let cookies = if let Some(ext) = override_cookies {
                    filter_cookie_slice(ext, filter)
                } else {
                    extract_firefox_cookies(&from.profile_dir, filter)?.0
                };
                rep.cookies_written = write_cookies_to_firefox(&cookies, &to.profile_dir, opts.dry_run)?;
            } else {
                bail!("Pour Gecko -> Gecko sans filtre, copie directement le dossier storage/default");
            }
        }
    }

    rep.elapsed_sec = t0.elapsed().as_secs_f64();
    Ok(rep)
}

fn filter_cookie_slice(cookies: &[CookieRecord], filter: Option<&HashSet<String>>) -> Vec<CookieRecord> {
    match filter {
        None => cookies.to_vec(),
        Some(f) => cookies
            .iter()
            .filter(|c| matches_site(&c.domain, f))
            .cloned()
            .collect(),
    }
}

fn collect_ff_idb_dirs(ff_profile: &Path, filter: Option<&HashSet<String>>) -> Vec<(String, PathBuf)> {
    let default_dir = ff_profile.join("storage").join("default");
    let Ok(rd) = fs::read_dir(&default_dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let idb = p.join("idb");
        let files = fs::read_dir(&idb).into_iter().flatten().flatten();
        if !files.map(|f| f.path()).any(|f| f.extension().is_some_and(|e| e == "sqlite")) {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(origin) = folder_to_origin(name) else { continue };
        if let Some(f) = filter {
            if !matches_site(&origin, f) {
                continue;
            }
        }
        out.push((origin, idb));
    }
    out
}

fn collect_chromium_idb_dirs(profile_dir: &Path, filter: Option<&HashSet<String>>) -> Vec<PathBuf> {
    let idb_root = profile_dir.join("IndexedDB");
    let Ok(rd) = fs::read_dir(&idb_root) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(origin) = chromium_idb_dir_to_origin(name) else { continue };
        if let Some(f) = filter {
            if !matches_site(&origin, f) {
                continue;
            }
        }
        out.push(p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_keeps_its_id_whatever_its_place_in_the_list() {
        assert_eq!(endpoint_id("gecko", "Zen Browser", "qq11.Default (release)"), "gecko:zen-browser:qq11.Default (release)");
        assert_eq!(endpoint_id("chromium", "Sandbox (Test)", "Default"), "chromium:sandbox--test:Default");
        assert_ne!(endpoint_id("chromium", "Chrome", "Profile 1"), endpoint_id("chromium", "Chrome", "Profile 10"));
    }
}
