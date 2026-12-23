//! Parses Chromium `IndexedDB/<origin>.indexeddb.leveldb` entries into an in-memory DB tree.

use std::collections::HashMap;

use crate::blink::{
    CHROMIUM_MIN_INDEX_ID, DecodedBlobEntry, decode_blob_entries, decode_idb_key,
    decode_idb_key_path, decode_key_prefix, decode_minimal_int, decode_str16_be,
    decode_str16_with_len,
};
use crate::storage::varint::decode_varint;

#[derive(Default)]
pub struct CrDb {
    pub name: String,
    pub version: u64,
    pub stores: HashMap<u64, CrStore>,
}

#[derive(Default)]
pub struct CrStore {
    pub name: String,
    pub key_path: Option<String>,
    pub auto_inc: bool,
    pub key_generator: u64,
    pub indexes: HashMap<u64, CrIndex>,
    pub records: Vec<(Vec<u8>, Vec<u8>)>,         // (cr_pk_raw, ssv_bytes)
    pub blobs: HashMap<Vec<u8>, Vec<DecodedBlobEntry>>,
    pub index_rows: Vec<(u64, Vec<u8>, Vec<u8>)>, // (cr_idx_id, cr_idx_key_raw, cr_pk_raw)
}

#[derive(Default)]
pub struct CrIndex {
    pub name: String,
    pub key_path: String,
    pub unique: bool,
    pub multi_entry: bool,
}

/// Reconstructs all Chromium IndexedDB databases, object stores, indexes, records, and blob refs.
pub fn parse_chromium_leveldb(live: &HashMap<Vec<u8>, Vec<u8>>) -> HashMap<u64, CrDb> {
    let mut dbs: HashMap<u64, CrDb> = HashMap::new();

    for (k, v) in live {
        let Ok((pfx, off)) = decode_key_prefix(k) else { continue };
        let tail = &k[off..];
        if tail.is_empty() {
            continue;
        }

        // Global DatabaseNameKey (db=0, os=0, idx=0, tag=0xC9)
        if pfx.db_id == 0 && pfx.os_id == 0 && pfx.idx_id == 0 && tail[0] == 0xC9 {
            if let Ok((_, p1)) = decode_str16_with_len(tail, 1) {
                if let Ok((db_name, _)) = decode_str16_with_len(tail, p1) {
                    let db_id = decode_minimal_int(v);
                    if db_id > 0 {
                        dbs.entry(db_id).or_default().name = db_name;
                    }
                }
            }
            continue;
        }

        if pfx.db_id == 0 {
            continue;
        }
        let db = dbs.entry(pfx.db_id).or_default();

        // Database & ObjectStore & Index metadata (os=0, idx=0)
        if pfx.os_id == 0 && pfx.idx_id == 0 {
            match tail[0] {
                0x04 => db.version = decode_minimal_int(v),
                0x32 => {
                    if let Ok((os_id, p)) = decode_varint(tail, 1) {
                        if let Some(&field) = tail.get(p) {
                            let st = db.stores.entry(os_id).or_default();
                            match field {
                                0x00 => st.name = decode_str16_be(v),
                                0x01 => st.key_path = decode_idb_key_path(v).ok().flatten(),
                                0x02 => st.auto_inc = v.first().copied().unwrap_or(0) != 0,
                                0x03 => st.key_generator = decode_minimal_int(v),
                                _ => {}
                            }
                        }
                    }
                }
                0x64 => {
                    if let Ok((os_id, p1)) = decode_varint(tail, 1) {
                        if let Ok((idx_id, p2)) = decode_varint(tail, p1) {
                            if let Some(&field) = tail.get(p2) {
                                let st = db.stores.entry(os_id).or_default();
                                let idx = st.indexes.entry(idx_id).or_default();
                                match field {
                                    0x00 => idx.name = decode_str16_be(v),
                                    0x01 => idx.unique = v.first().copied().unwrap_or(0) != 0,
                                    0x02 => {
                                        idx.key_path =
                                            decode_idb_key_path(v).ok().flatten().unwrap_or_default()
                                    }
                                    0x03 => idx.multi_entry = v.first().copied().unwrap_or(0) != 0,
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            continue;
        }

        // ObjectStore data & indexes (os > 0)
        let st = db.stores.entry(pfx.os_id).or_default();
        match pfx.idx_id {
            1 => {
                // ObjectStoreDataKey: value = varint(version) + SSV
                if let Ok((_, vp)) = decode_varint(v, 0) {
                    st.records.push((tail.to_vec(), v[vp..].to_vec()));
                }
            }
            3 => {
                if let Ok(entries) = decode_blob_entries(v) {
                    st.blobs.insert(tail.to_vec(), entries);
                }
            }
            idx_id if idx_id >= CHROMIUM_MIN_INDEX_ID => {
                // IndexDataKey: tail = idx_key + varint(seq) + primary_key
                if let Ok((_, p1)) = decode_idb_key(tail, 0) {
                    if let Ok((_, p2)) = decode_varint(tail, p1) {
                        if p2 < tail.len() {
                            st.index_rows
                                .push((idx_id, tail[..p1].to_vec(), tail[p2..].to_vec()));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    dbs
}
