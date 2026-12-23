//! Multi-threaded Rayon pipeline orchestrator running Cookies, localStorage, and IndexedDB transcoding.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rayon::prelude::*;

use crate::gecko::folder_to_origin;
use crate::storage::cookies::transcode_cookies;
use crate::storage::indexeddb::transcode_origin_idb;
use crate::storage::localstorage::transcode_localstorage;

use super::profiles::{SourceProfile, TargetProfile};
use super::state::{PipelineOptions, PipelineSnapshot, Stage};

/// Runs the full zero-browser binary pipeline, updating `shared` live for the TUI or CLI.
pub fn run_pipeline(
    source: &SourceProfile,
    target: &TargetProfile,
    options: &PipelineOptions,
    cancel: &Arc<AtomicBool>,
    shared: &Arc<Mutex<PipelineSnapshot>>,
) {
    let t0 = Instant::now();
    let filter = (!options.domain_filter.is_empty()).then_some(&options.domain_filter);

    {
        let mut s = shared.lock().unwrap();
        *s = PipelineSnapshot {
            stage: Stage::Cookies,
            cookies_total: source.cookie_count,
            ls_origins_total: source.ls_origins,
            idb_origins_total: source.idb_origins,
            ..Default::default()
        };
        let mode = if options.dry_run {
            "DRY-RUN (mémoire seule)".to_string()
        } else {
            format!("BINAIRE PUR → {}", target.user_data_dir.display())
        };
        s.push_log(format!(
            "▶ {} v{} ══▶ {} [{}]",
            source.browser, source.version, target.browser, mode
        ));
    }

    if !options.dry_run {
        let _ = fs::create_dir_all(target.profile_dir());
    }

    // 1. Cookies (v17 -> v24 encrypted with platform cipher)
    if options.migrate_cookies && !cancel.load(Ordering::Relaxed) {
        update_stage(shared, Stage::Cookies, t0);
        match transcode_cookies(
            &source.path,
            &target.browser,
            &target.user_data_dir,
            &target.profile_dir(),
            filter,
            options.dry_run,
            |done, host| {
                let mut s = shared.lock().unwrap();
                s.cookies_done = done;
                s.current_origin = host.to_string();
                s.elapsed_sec = t0.elapsed().as_secs_f64();
            },
        ) {
            Ok(st) => {
                let mut s = shared.lock().unwrap();
                s.cookies_done = st.written;
                if filter.is_some() || st.written > s.cookies_total {
                    s.cookies_total = st.written;
                }
                s.elapsed_sec = t0.elapsed().as_secs_f64();
                s.push_log(format!(
                    "✓ Cookies : {} transcodés ({} expirés ignorés)",
                    st.written, st.skipped_expired
                ));
            }
            Err(e) => {
                let mut s = shared.lock().unwrap();
                s.push_log(format!("✖ Cookies erreur : {e}"));
            }
        }
    }

    // 2. localStorage (SQLite+Snappy -> LevelDB WAL)
    if options.migrate_localstorage && !cancel.load(Ordering::Relaxed) {
        update_stage(shared, Stage::LocalStorage, t0);
        match transcode_localstorage(
            &source.path,
            &target.profile_dir(),
            filter,
            options.dry_run,
            |origin, nkeys| {
                let mut s = shared.lock().unwrap();
                s.ls_origins_done += 1;
                s.ls_keys_done += nkeys;
                s.current_origin = origin.to_string();
                s.elapsed_sec = t0.elapsed().as_secs_f64();
            },
        ) {
            Ok(st) => {
                let mut s = shared.lock().unwrap();
                s.ls_origins_done = st.origins;
                if filter.is_some() || st.origins > s.ls_origins_total {
                    s.ls_origins_total = st.origins;
                }
                s.ls_keys_done = st.keys;
                s.bytes_in += st.bytes_in;
                s.bytes_out += st.bytes_out;
                s.elapsed_sec = t0.elapsed().as_secs_f64();
                s.push_log(format!(
                    "✓ localStorage : {} clés sur {} origines ({:.1} Ko LevelDB)",
                    st.keys,
                    st.origins,
                    st.bytes_out as f64 / 1024.0
                ));
            }
            Err(e) => {
                let mut s = shared.lock().unwrap();
                s.push_log(format!("✖ localStorage erreur : {e}"));
            }
        }
    }

    // 3. IndexedDB (Parallel across all CPU cores with Rayon!)
    if options.migrate_indexeddb && !cancel.load(Ordering::Relaxed) {
        let idb_targets = collect_idb_targets(&source.path, filter);
        {
            let mut s = shared.lock().unwrap();
            s.stage = Stage::IndexedDb;
            s.idb_origins_total = idb_targets.len() as u64;
            s.elapsed_sec = t0.elapsed().as_secs_f64();
            s.push_log(format!(
                "⚡ IndexedDB : transcodage parallèle Rayon ({} threads) sur {} origines…",
                rayon::current_num_threads(),
                idb_targets.len()
            ));
        }

        let prof_dir = target.profile_dir();
        let dry_run = options.dry_run;

        idb_targets.par_iter().for_each(|(origin, idb_dir)| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let st = transcode_origin_idb(origin, idb_dir, &prof_dir, dry_run);
            let mut s = shared.lock().unwrap();
            s.idb_origins_done += 1;
            s.idb_dbs_done += st.dbs_converted;
            s.idb_records_done += st.records_converted;
            s.idb_unclonable += st.records_unclonable;
            s.idb_failed += st.records_failed;
            s.idb_blobs_copied += st.blobs_copied;
            s.bytes_in += st.bytes_in;
            s.bytes_out += st.bytes_out;
            s.type_counts.merge(&st.type_counts);
            s.elapsed_sec = t0.elapsed().as_secs_f64();

            if !st.sample_ff_hex.is_empty() {
                s.current_origin = st.origin.clone();
                s.current_db = st.sample_db.clone();
                s.current_ff_hex = st.sample_ff_hex;
                s.current_v8_hex = st.sample_v8_hex;
            }
            if st.blobs_copied > 0 || st.records_converted >= 500 {
                let blob_note = if st.blobs_copied > 0 {
                    format!(" • {} blob(s)", st.blobs_copied)
                } else {
                    String::new()
                };
                s.push_log(format!(
                    "  ◈ {} : {} DB • {} recs{}",
                    st.origin, st.dbs_converted, st.records_converted, blob_note
                ));
            }
        });

        let mut s = shared.lock().unwrap();
        s.elapsed_sec = t0.elapsed().as_secs_f64();
        let msg = format!(
            "✓ IndexedDB : {} bases • {} enregistrements • {} blobs ({} CryptoKey/RTC ignorés, {} erreurs)",
            s.idb_dbs_done, s.idb_records_done, s.idb_blobs_copied, s.idb_unclonable, s.idb_failed
        );
        s.push_log(msg);
    }

    let mut s = shared.lock().unwrap();
    s.elapsed_sec = t0.elapsed().as_secs_f64();
    if cancel.load(Ordering::Relaxed) {
        s.stage = Stage::Cancelled;
        s.push_log("■ Opération annulée.".to_string());
    } else {
        s.stage = Stage::Done;
        let mb = s.bytes_out as f64 / (1024.0 * 1024.0);
        let speed = mb / s.elapsed_sec.max(0.001);
        let msg = format!(
            "★ TERMINÉ en {:.2}s — {:.2} Mo générés ({:.1} Mo/s) en binaire pur !",
            s.elapsed_sec, mb, speed
        );
        s.push_log(msg);
    }
}

fn update_stage(shared: &Arc<Mutex<PipelineSnapshot>>, stage: Stage, t0: Instant) {
    let mut s = shared.lock().unwrap();
    s.stage = stage;
    s.elapsed_sec = t0.elapsed().as_secs_f64();
}

fn collect_idb_targets(
    ff_profile: &std::path::Path,
    filter: Option<&std::collections::HashSet<String>>,
) -> Vec<(String, PathBuf)> {
    let default_dir = ff_profile.join("storage").join("default");
    let Ok(rd) = fs::read_dir(&default_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let folder = entry.path();
        let idb_dir = folder.join("idb");
        if !idb_dir.is_dir() {
            continue;
        }
        let has_sqlite = fs::read_dir(&idb_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|f| f.path().extension().and_then(|e| e.to_str()) == Some("sqlite"));
        if !has_sqlite {
            continue;
        }
        let Some(fname) = folder.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(origin) = folder_to_origin(fname) else { continue };
        if let Some(f) = filter {
            let ol = origin.to_lowercase();
            if !f.iter().any(|d| ol.contains(d)) {
                continue;
            }
        }
        out.push((origin, idb_dir));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
