//! Pure-Rust Firefox `idb/*.sqlite` -> Chromium `IndexedDB/<origin>.indexeddb.leveldb` transcoder.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::types::ValueRef;

use crate::ast::{IdbKey, TypeCounts};
use crate::blink::{
    CHROMIUM_IDB_DATA_VERSION, CHROMIUM_IDB_SCHEMA_VERSION, CHROMIUM_MIN_INDEX_ID,
    EncodedBlobRef, encode_blob_entry, encode_idb_key, encode_idb_key_path, encode_key_prefix,
    encode_str16_be, encode_str16_with_len, encode_v8_blink_ssv, origin_to_chromium_id,
};
use crate::gecko::{DecodeError, decode_firefox_idb_key, decode_spidermonkey_blob};

use super::cookies::open_sqlite_ro;
use super::ff_idb_schema::{load_indexes_by_store, load_object_stores, parse_file_ids};
use super::leveldb_write::write_fresh_leveldb;
use super::varint::{encode_minimal_int, encode_varint};

#[derive(Debug, Default, Clone)]
pub struct OriginIdbStats {
    pub origin: String,
    pub dbs_converted: u64,
    pub stores_converted: u64,
    pub indexes_converted: u64,
    pub records_converted: u64,
    pub records_unclonable: u64,
    pub records_failed: u64,
    pub blobs_copied: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub type_counts: TypeCounts,
    pub sample_db: String,
    pub sample_ff_hex: Vec<u8>,
    pub sample_v8_hex: Vec<u8>,
}

/// Transcodes every Firefox IDB SQLite file for `origin` into Chromium's `idb_cmp1` LevelDB.
pub fn transcode_origin_idb(
    origin: &str,
    ff_idb_dir: &Path,
    chromium_profile_dir: &Path,
    dry_run: bool,
) -> OriginIdbStats {
    let mut stats = OriginIdbStats {
        origin: origin.to_string(),
        ..Default::default()
    };

    let mut sqlite_files: Vec<PathBuf> = fs::read_dir(ff_idb_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("sqlite"))
        .collect();
    sqlite_files.sort();
    if sqlite_files.is_empty() {
        return stats;
    }

    let origin_id = origin_to_chromium_id(origin);
    let origin_key_str = format!("{origin_id}@1");
    let idb_root = chromium_profile_dir.join("IndexedDB");
    let ldb_dir = idb_root.join(format!("{origin_id}.indexeddb.leveldb"));
    let blob_root = idb_root.join(format!("{origin_id}.indexeddb.blob"));

    let p0 = encode_key_prefix(0, 0, 0);
    let mut entries: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (cat(&p0, &[0x00]), encode_minimal_int(CHROMIUM_IDB_SCHEMA_VERSION)),
        (cat(&p0, &[0x01]), encode_minimal_int(0)), // patched with final db_id
        (cat(&p0, &[0x02]), encode_minimal_int(CHROMIUM_IDB_DATA_VERSION)),
        (cat(&p0, &[0x32, 0x00]), vec![0x08, 0x01]),
    ];

    let mut blob_copies: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut any_blobs = false;
    let mut db_id = 0u64;

    for db_path in sqlite_files {
        let files_dir = db_path.with_extension("files");
        let Ok(conn) = open_sqlite_ro(&db_path) else { continue };
        let Ok((db_name, db_version)): rusqlite::Result<(String, i64)> =
            conn.query_row("SELECT name, version FROM database LIMIT 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
        else {
            continue;
        };
        if db_name.is_empty() || db_version <= 0 {
            continue;
        }

        let os_rows = load_object_stores(&conn);
        let idx_by_os = load_indexes_by_store(&conn);

        db_id += 1;
        stats.dbs_converted += 1;

        // DatabaseNameKey (0xC9)
        let mut db_name_k = cat(&p0, &[0xC9]);
        db_name_k.extend_from_slice(&encode_str16_with_len(&origin_key_str));
        db_name_k.extend_from_slice(&encode_str16_with_len(&db_name));
        entries.push((db_name_k, encode_minimal_int(db_id)));

        let pd = encode_key_prefix(db_id, 0, 0);
        let mut blob_gen_num = 2u64;
        let mut max_os_id = 0u64;

        for (os_idx, os) in os_rows.iter().enumerate() {
            let cr_os_id = (os_idx + 1) as u64;
            max_os_id = cr_os_id;
            stats.stores_converted += 1;

            let os_indexes = idx_by_os.get(&os.ff_id).map(Vec::as_slice).unwrap_or(&[]);
            let mut idx_id_map: HashMap<i64, u64> = HashMap::new();
            let mut max_idx_id = CHROMIUM_MIN_INDEX_ID - 1;

            for (i_off, idx) in os_indexes.iter().enumerate() {
                let cr_idx_id = CHROMIUM_MIN_INDEX_ID + i_off as u64;
                idx_id_map.insert(idx.ff_id, cr_idx_id);
                max_idx_id = cr_idx_id;
                stats.indexes_converted += 1;

                let mut ip = cat(&pd, &[0x64]);
                ip.extend_from_slice(&encode_varint(cr_os_id));
                ip.extend_from_slice(&encode_varint(cr_idx_id));
                entries.push((cat(&ip, &[0x00]), encode_str16_be(&idx.name)));
                entries.push((cat(&ip, &[0x01]), vec![u8::from(idx.unique)]));
                entries.push((cat(&ip, &[0x02]), encode_idb_key_path(idx.key_path.as_deref())));
                entries.push((cat(&ip, &[0x03]), vec![u8::from(idx.multi_entry)]));
            }

            let mut rec_version = 1u64;
            let mut key_gen_next = 1u64;
            let mut pk_map: HashMap<Vec<u8>, (u64, Vec<u8>)> = HashMap::new();

            if let Ok(mut stmt) = conn.prepare(
                "SELECT key, file_ids, data FROM object_data WHERE object_store_id = ?1",
            ) {
                if let Ok(mut rows) = stmt.query([os.ff_id]) {
                    while let Ok(Some(r)) = rows.next() {
                        let Ok(ff_key_blob) = r.get::<_, Vec<u8>>(0) else { continue };
                        let file_ids_str: Option<String> = r.get(1).ok();
                        let (ext_sc_id, ff_fids) = parse_file_ids(file_ids_str.as_deref());

                        let data_bytes = match r.get_ref(2) {
                            Ok(ValueRef::Blob(b)) => b.to_vec(),
                            Ok(ValueRef::Integer(_)) => {
                                let Some(eid) = ext_sc_id else {
                                    stats.records_failed += 1;
                                    continue;
                                };
                                match fs::read(files_dir.join(eid)) {
                                    Ok(b) => b,
                                    Err(_) => {
                                        stats.records_failed += 1;
                                        continue;
                                    }
                                }
                            }
                            _ => continue,
                        };
                        stats.bytes_in += data_bytes.len() as u64;

                        let Ok(dec_key) = decode_firefox_idb_key(&ff_key_blob) else {
                            stats.records_failed += 1;
                            continue;
                        };
                        let cr_key = encode_idb_key(&dec_key);

                        let decoded = match decode_spidermonkey_blob(&data_bytes) {
                            Ok(d) => d,
                            Err(DecodeError::Unclonable(_)) => {
                                stats.records_unclonable += 1;
                                continue;
                            }
                            Err(_) => {
                                stats.records_failed += 1;
                                continue;
                            }
                        };
                        stats.type_counts.merge(&decoded.stats);
                        let encoded = encode_v8_blink_ssv(&decoded.value);

                        let mut cr_blobs: Vec<(&EncodedBlobRef, u64)> = Vec::new();
                        if !encoded.blobs.is_empty() {
                            let mut ok = true;
                            for bref in &encoded.blobs {
                                let Some(fid) = ff_fids.get(bref.ff_file_index as usize) else {
                                    ok = false;
                                    break;
                                };
                                let src = files_dir.join(fid);
                                if !src.is_file() {
                                    ok = false;
                                    break;
                                }
                                let bnum = blob_gen_num;
                                blob_gen_num += 1;
                                let dst = blob_root
                                    .join(format!("{db_id:x}"))
                                    .join(format!("{:02x}", (bnum >> 8) & 0xFF))
                                    .join(format!("{bnum:x}"));
                                blob_copies.push((src, dst));
                                cr_blobs.push((bref, bnum));
                                stats.blobs_copied += 1;
                                any_blobs = true;
                            }
                            if !ok {
                                stats.records_failed += 1;
                                continue;
                            }
                        }

                        rec_version += 1;
                        if let IdbKey::Number(n) = dec_key {
                            if n >= key_gen_next as f64 && n.is_finite() {
                                key_gen_next = (n as u64).saturating_add(1);
                            }
                        }

                        let mut val_with_ver = encode_varint(rec_version);
                        val_with_ver.extend_from_slice(&encoded.bytes);
                        entries.push((cat(&encode_key_prefix(db_id, cr_os_id, 1), &cr_key), val_with_ver));
                        entries.push((
                            cat(&encode_key_prefix(db_id, cr_os_id, 2), &cr_key),
                            encode_minimal_int(rec_version),
                        ));
                        if !cr_blobs.is_empty() {
                            entries.push((
                                cat(&encode_key_prefix(db_id, cr_os_id, 3), &cr_key),
                                encode_blob_entry(&cr_blobs),
                            ));
                        }

                        if stats.sample_ff_hex.is_empty() {
                            stats.sample_db = db_name.clone();
                            stats.sample_ff_hex = decoded.raw_bytes.iter().take(48).copied().collect();
                            stats.sample_v8_hex = encoded.bytes.iter().take(48).copied().collect();
                        }

                        pk_map.insert(ff_key_blob, (rec_version, cr_key));
                        stats.records_converted += 1;
                    }
                }
            }

            // Copy pre-computed secondary indexes directly from Firefox SQLite tables.
            for tbl in ["index_data", "unique_index_data"] {
                let sql = format!(
                    "SELECT index_id, value, object_data_key FROM {tbl} WHERE object_store_id = ?1"
                );
                if let Ok(mut stmt) = conn.prepare(&sql) {
                    if let Ok(mut rows) = stmt.query([os.ff_id]) {
                        while let Ok(Some(r)) = rows.next() {
                            let Ok(ff_idx_id) = r.get::<_, i64>(0) else { continue };
                            let Ok(ff_val) = r.get::<_, Vec<u8>>(1) else { continue };
                            let Ok(ff_pk) = r.get::<_, Vec<u8>>(2) else { continue };
                            let (Some(&cr_idx_id), Some((rver, cr_pk))) =
                                (idx_id_map.get(&ff_idx_id), pk_map.get(&ff_pk))
                            else {
                                continue;
                            };
                            let Ok(dec_idx_key) = decode_firefox_idb_key(&ff_val) else { continue };
                            let cr_idx_key = encode_idb_key(&dec_idx_key);

                            let mut lk = encode_key_prefix(db_id, cr_os_id, cr_idx_id);
                            lk.extend_from_slice(&cr_idx_key);
                            lk.push(0x00); // sequence number = 0
                            lk.extend_from_slice(cr_pk);

                            let mut lv = encode_varint(*rver);
                            lv.extend_from_slice(cr_pk);
                            entries.push((lk, lv));
                        }
                    }
                }
            }

            // ObjectStore metadata (0x32 <os_id> <field>) & ObjectStoreNamesKey (0xC8)
            let mut op = cat(&pd, &[0x32]);
            op.extend_from_slice(&encode_varint(cr_os_id));
            entries.push((cat(&op, &[0x00]), encode_str16_be(&os.name)));
            entries.push((cat(&op, &[0x01]), encode_idb_key_path(os.key_path.as_deref())));
            entries.push((cat(&op, &[0x02]), vec![u8::from(os.auto_inc)]));
            entries.push((cat(&op, &[0x03]), vec![0x00]));
            entries.push((cat(&op, &[0x04]), encode_minimal_int(rec_version)));
            entries.push((cat(&op, &[0x05]), encode_minimal_int(max_idx_id)));
            entries.push((cat(&op, &[0x06]), vec![u8::from(os.key_path.is_some())]));
            entries.push((cat(&op, &[0x07]), encode_minimal_int(key_gen_next)));
            entries.push((
                cat(&cat(&pd, &[0xC8]), &encode_str16_with_len(&os.name)),
                encode_minimal_int(cr_os_id),
            ));
        }

        // DatabaseMetaDataKey: 3=MAX_OBJECT_STORE_ID, 4=USER_VERSION, 5=BLOB_KEY_GENERATOR
        entries.push((cat(&pd, &[0x03]), encode_minimal_int(max_os_id)));
        entries.push((cat(&pd, &[0x04]), encode_minimal_int(db_version as u64)));
        entries.push((cat(&pd, &[0x05]), encode_minimal_int(blob_gen_num)));
    }

    if db_id == 0 {
        return stats;
    }

    entries[1] = (cat(&p0, &[0x01]), encode_minimal_int(db_id));
    if any_blobs {
        entries.push((cat(&p0, &[0x03]), Vec::new()));
        entries.push((cat(&p0, &[0x04]), Vec::new()));
    }

    if !dry_run {
        match write_fresh_leveldb(&ldb_dir, &entries, b"idb_cmp1") {
            Ok(written) => stats.bytes_out += written,
            Err(_) => {
                // Nothing reached the disk: every record of this site is lost, and the report must say so.
                stats.records_failed += stats.records_converted.max(1);
                stats.records_converted = 0;
                stats.blobs_copied = 0;
                return stats;
            }
        }
        for (src, dst) in blob_copies {
            if let Some(parent) = dst.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::copy(&src, &dst) {
                Ok(copied) => stats.bytes_out += copied,
                Err(_) => {
                    stats.blobs_copied -= 1;
                    stats.records_failed += 1;
                }
            }
        }
    } else {
        stats.bytes_out = entries.iter().map(|(k, v)| (k.len() + v.len()) as u64).sum();
    }

    stats
}

fn cat(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    out.extend_from_slice(a);
    out.extend_from_slice(b);
    out
}
