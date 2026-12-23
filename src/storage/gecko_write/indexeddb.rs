//! Transcodes Chromium `IndexedDB/<origin>.indexeddb.leveldb` directly into Firefox 162 `idb/*.sqlite`.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::Result;
use rusqlite::{Connection, params};

use crate::blink::{
    chromium_idb_dir_to_origin, decode_idb_key, decode_v8_blink_ssv, unwrap_chromium_idb_value,
};
use crate::gecko::{
    encode_firefox_idb_key, encode_metadata_v2, encode_spidermonkey_blob, firefox_idb_file_stem,
    origin_to_ff_folder,
};
use crate::storage::leveldb_read::read_leveldb_entries;

use super::chromium_idb_parse::parse_chromium_leveldb;

const FF_IDB_V432_DDL: &str = "
PRAGMA user_version = 432;
PRAGMA journal_mode = WAL;
CREATE TABLE IF NOT EXISTS database(
    name TEXT PRIMARY KEY,
    origin TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 0,
    last_vacuum_time INTEGER NOT NULL DEFAULT 0,
    last_analyze_time INTEGER NOT NULL DEFAULT 0,
    last_vacuum_size INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS object_store(
    id INTEGER PRIMARY KEY,
    auto_increment INTEGER NOT NULL DEFAULT 0,
    name TEXT NOT NULL,
    key_path TEXT
);
CREATE TABLE IF NOT EXISTS object_store_index(
    id INTEGER PRIMARY KEY,
    object_store_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    key_path TEXT NOT NULL,
    unique_index INTEGER NOT NULL,
    multientry INTEGER NOT NULL,
    locale TEXT,
    is_auto_locale BOOLEAN NOT NULL,
    FOREIGN KEY (object_store_id) REFERENCES object_store(id)
);
CREATE TABLE IF NOT EXISTS object_data(
    object_store_id INTEGER NOT NULL,
    key BLOB NOT NULL,
    index_data_values BLOB DEFAULT NULL,
    file_ids TEXT,
    data BLOB NOT NULL,
    PRIMARY KEY (object_store_id, key),
    FOREIGN KEY (object_store_id) REFERENCES object_store(id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS index_data(
    index_id INTEGER NOT NULL,
    value BLOB NOT NULL,
    object_data_key BLOB NOT NULL,
    object_store_id INTEGER NOT NULL,
    value_locale BLOB,
    PRIMARY KEY (index_id, value, object_data_key),
    FOREIGN KEY (index_id) REFERENCES object_store_index(id),
    FOREIGN KEY (object_store_id, object_data_key) REFERENCES object_data(object_store_id, key)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS unique_index_data(
    index_id INTEGER NOT NULL,
    value BLOB NOT NULL,
    object_store_id INTEGER NOT NULL,
    object_data_key BLOB NOT NULL,
    value_locale BLOB,
    PRIMARY KEY (index_id, value),
    FOREIGN KEY (index_id) REFERENCES object_store_index(id),
    FOREIGN KEY (object_store_id, object_data_key) REFERENCES object_data(object_store_id, key)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS file(id INTEGER PRIMARY KEY, refcount INTEGER NOT NULL);
";

/// Partial indexes and refcount triggers added after inserts so the schema matches Firefox 162 byte-for-byte.
const FF_IDB_V432_POST_DDL: &str = "
CREATE INDEX IF NOT EXISTS index_data_value_locale_index
    ON index_data (index_id, value_locale, object_data_key, value) WHERE value_locale IS NOT NULL;
CREATE INDEX IF NOT EXISTS unique_index_data_value_locale_index
    ON unique_index_data (index_id, value_locale, object_data_key, value) WHERE value_locale IS NOT NULL;
CREATE TRIGGER IF NOT EXISTS object_data_insert_trigger
    AFTER INSERT ON object_data FOR EACH ROW WHEN NEW.file_ids IS NOT NULL
    BEGIN SELECT update_refcount(NULL, NEW.file_ids); END;
CREATE TRIGGER IF NOT EXISTS object_data_update_trigger
    AFTER UPDATE OF file_ids ON object_data FOR EACH ROW WHEN OLD.file_ids IS NOT NULL OR NEW.file_ids IS NOT NULL
    BEGIN SELECT update_refcount(OLD.file_ids, NEW.file_ids); END;
CREATE TRIGGER IF NOT EXISTS object_data_delete_trigger
    AFTER DELETE ON object_data FOR EACH ROW WHEN OLD.file_ids IS NOT NULL
    BEGIN SELECT update_refcount(OLD.file_ids, NULL); END;
CREATE TRIGGER IF NOT EXISTS file_update_trigger
    AFTER UPDATE ON file FOR EACH ROW WHEN NEW.refcount = 0
    BEGIN DELETE FROM file WHERE id = OLD.id; END;
";

#[derive(Debug, Default, Clone)]
pub struct OriginToGeckoStats {
    pub origin: String,
    pub dbs: u64,
    pub records: u64,
    pub failed: u64,
    pub blobs: u64,
    pub bytes_out: u64,
}

/// Transcodes one Chromium `.indexeddb.leveldb` (+ `.indexeddb.blob`) directory into Firefox 162 SQLite.
pub fn transcode_chromium_origin_to_firefox(
    ldb_dir: &Path,
    ff_profile: &Path,
    dry_run: bool,
) -> Result<OriginToGeckoStats> {
    let dir_name = ldb_dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let Some(origin) = chromium_idb_dir_to_origin(dir_name) else {
        return Ok(OriginToGeckoStats::default());
    };
    let Some(ff_folder) = origin_to_ff_folder(&origin) else {
        return Ok(OriginToGeckoStats::default());
    };
    let mut stats = OriginToGeckoStats {
        origin: origin.clone(),
        ..Default::default()
    };

    let blob_root = ldb_dir.with_file_name(dir_name.replace(".leveldb", ".blob"));
    let live = read_leveldb_entries(ldb_dir);
    let dbs = parse_chromium_leveldb(&live);
    if dbs.is_empty() {
        return Ok(stats);
    }

    let origin_dir = ff_profile.join("storage").join("default").join(ff_folder);
    let idb_dir = origin_dir.join("idb");
    if !dry_run {
        fs::create_dir_all(&idb_dir)?;
    }

    let mut total_idb_bytes = 0u64;

    for (&db_id, db) in &dbs {
        if db.name.is_empty() || db.version == 0 {
            continue;
        }
        stats.dbs += 1;

        let stem = firefox_idb_file_stem(&db.name);
        let db_path = idb_dir.join(format!("{stem}.sqlite"));
        let files_dir = idb_dir.join(format!("{stem}.files"));

        let mut conn = if dry_run {
            None
        } else {
            let _ = fs::remove_file(&db_path);
            let _ = fs::remove_file(db_path.with_extension("sqlite-wal"));
            let _ = fs::remove_file(db_path.with_extension("sqlite-shm"));
            fs::create_dir_all(&files_dir)?;
            let c = Connection::open(&db_path)?;
            c.execute_batch(FF_IDB_V432_DDL)?;
            c.execute(
                "INSERT INTO database(name, origin, version, last_vacuum_time, last_analyze_time, last_vacuum_size) VALUES (?1, ?2, ?3, 0, 0, 0)",
                params![db.name, origin, db.version as i64],
            )?;
            Some(c)
        };

        let mut next_ff_file_id = 1i64;
        let mut store_ids: Vec<u64> = db.stores.keys().copied().collect();
        store_ids.sort();

        for (os_seq, cr_os_id) in store_ids.into_iter().enumerate() {
            let ff_os_id = (os_seq + 1) as i64;
            let st = &db.stores[&cr_os_id];
            let mut idx_id_map: HashMap<u64, (i64, bool)> = HashMap::new();

            if let Some(c) = conn.as_mut() {
                let ff_auto_inc = if st.auto_inc { st.key_generator.max(1) as i64 } else { 0 };
                c.execute(
                    "INSERT INTO object_store(id, auto_increment, name, key_path) VALUES (?1, ?2, ?3, ?4)",
                    params![ff_os_id, ff_auto_inc, st.name, st.key_path],
                )?;
                let mut idx_keys: Vec<u64> = st.indexes.keys().copied().collect();
                idx_keys.sort();
                for (i_seq, cr_idx_id) in idx_keys.into_iter().enumerate() {
                    let ff_idx_id = (ff_os_id * 1000) + (i_seq as i64 + 1);
                    let idx = &st.indexes[&cr_idx_id];
                    c.execute(
                        "INSERT INTO object_store_index(id, object_store_id, name, key_path, unique_index, multientry, locale, is_auto_locale) VALUES (?1,?2,?3,?4,?5,?6,NULL,0)",
                        params![
                            ff_idx_id,
                            ff_os_id,
                            idx.name,
                            idx.key_path,
                            i64::from(idx.unique),
                            i64::from(idx.multi_entry),
                        ],
                    )?;
                    idx_id_map.insert(cr_idx_id, (ff_idx_id, idx.unique));
                }
            }

            let mut pk_cr_to_ff: HashMap<&[u8], Vec<u8>> = HashMap::new();
            let tx = conn.as_mut().map(|c| c.transaction()).transpose()?;

            let debug = std::env::var_os("G2B_DEBUG").is_some();
            for (cr_pk, ssv_bytes) in &st.records {
                let dec_pk = match decode_idb_key(cr_pk, 0) {
                    Ok((k, _)) => k,
                    Err(e) => {
                        if debug {
                            eprintln!("[idb-err] {} / {} pk: {e}", stats.origin, db.name);
                        }
                        stats.failed += 1;
                        continue;
                    }
                };
                let ff_pk = encode_firefox_idb_key(&dec_pk);
                let rec_blobs = st.blobs.get(cr_pk).map(Vec::as_slice).unwrap_or(&[]);

                let (unwrapped_ssv, wrapper_blob_idx) =
                    match unwrap_chromium_idb_value(ssv_bytes, rec_blobs, &blob_root, db_id) {
                        Ok(pair) => pair,
                        Err(e) => {
                            if debug {
                                eprintln!("[idb-err] {} / {} unwrap: {e}", stats.origin, db.name);
                            }
                            stats.failed += 1;
                            continue;
                        }
                    };

                let ast_val = match decode_v8_blink_ssv(&unwrapped_ssv, rec_blobs) {
                    Ok(v) => v,
                    Err(e) => {
                        if debug {
                            eprintln!("[idb-err] {} / {} ssv: {e}", stats.origin, db.name);
                        }
                        stats.failed += 1;
                        continue;
                    }
                };
                let ff_data = match encode_spidermonkey_blob(&ast_val) {
                    Ok(d) => d,
                    Err(e) => {
                        if debug {
                            eprintln!("[idb-err] {} / {} sc_enc: {e}", stats.origin, db.name);
                        }
                        stats.failed += 1;
                        continue;
                    }
                };

                let mut ff_fids = Vec::new();
                if !rec_blobs.is_empty() {
                    for (b_idx, b) in rec_blobs.iter().enumerate() {
                        if wrapper_blob_idx == Some(b_idx) {
                            continue;
                        }
                        let src_blob = blob_root
                            .join(format!("{db_id:x}"))
                            .join(format!("{:02x}", (b.blob_number >> 8) & 0xFF))
                            .join(format!("{:x}", b.blob_number));
                        if !dry_run && src_blob.is_file() {
                            let fid = next_ff_file_id;
                            next_ff_file_id += 1;
                            let dst = files_dir.join(fid.to_string());
                            if let Ok(n) = fs::copy(&src_blob, &dst) {
                                total_idb_bytes += n;
                                stats.blobs += 1;
                            }
                            if let Some(t) = tx.as_ref() {
                                let _ = t.execute("INSERT INTO file(id, refcount) VALUES (?1, 1)", [fid]);
                            }
                            ff_fids.push(fid.to_string());
                        }
                    }
                }
                let fids_col = (!ff_fids.is_empty()).then(|| ff_fids.join(" "));

                if let Some(t) = tx.as_ref() {
                    let stored = t.execute(
                        "INSERT OR REPLACE INTO object_data(object_store_id, key, index_data_values, file_ids, data) VALUES (?1,?2,NULL,?3,?4)",
                        params![ff_os_id, ff_pk, fids_col, ff_data],
                    );
                    if stored.is_err() {
                        stats.failed += 1;
                        continue;
                    }
                }
                pk_cr_to_ff.insert(cr_pk.as_slice(), ff_pk);
                stats.records += 1;
            }

            if let Some(t) = tx {
                for (cr_idx_id, cr_idx_key, cr_pk) in &st.index_rows {
                    let (Some(&(ff_idx_id, is_unique)), Some(ff_pk)) =
                        (idx_id_map.get(cr_idx_id), pk_cr_to_ff.get(cr_pk.as_slice()))
                    else {
                        continue;
                    };
                    let Ok((dec_ik, _)) = decode_idb_key(cr_idx_key, 0) else { continue };
                    let ff_ik = encode_firefox_idb_key(&dec_ik);
                    let tbl = if is_unique { "unique_index_data" } else { "index_data" };
                    let sql = format!(
                        "INSERT OR IGNORE INTO {tbl}(index_id, value, object_data_key, object_store_id, value_locale) VALUES (?1,?2,?3,?4,NULL)"
                    );
                    let _ = t.execute(&sql, params![ff_idx_id, ff_ik, ff_pk, ff_os_id]);
                }
                t.commit()?;
            }
        }

        if let Some(c) = conn {
            let _ = c.execute_batch(FF_IDB_V432_POST_DDL);
            let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            drop(c);
            total_idb_bytes += fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
        }
    }

    if !dry_run && stats.dbs > 0 {
        let ls_usage = read_existing_ls_usage(&origin_dir);
        let meta = encode_metadata_v2(&origin, total_idb_bytes, ls_usage);
        fs::write(origin_dir.join(".metadata-v2"), meta)?;
        stats.bytes_out = total_idb_bytes;
    }

    Ok(stats)
}

/// Removes cached `storage.sqlite*` in a Firefox profile so QuotaManager cleanly rescans `.metadata-v2`.
pub fn invalidate_firefox_storage_cache(ff_profile: &Path) {
    for suffix in ["storage.sqlite", "storage.sqlite-wal", "storage.sqlite-shm"] {
        let _ = fs::remove_file(ff_profile.join(suffix));
    }
}

fn read_existing_ls_usage(origin_dir: &Path) -> u64 {
    let usage_path = origin_dir.join("ls").join("usage");
    if let Ok(b) = fs::read(usage_path) {
        if b.len() == 12 {
            return u64::from_be_bytes(b[4..12].try_into().unwrap());
        }
    }
    0
}
