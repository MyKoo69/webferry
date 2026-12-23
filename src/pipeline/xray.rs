//! Live Binary X-Ray inspector loader (reads Firefox origins and transcodes records on demand).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::types::ValueRef;

use crate::ast::{IdbKey, JsValue};
use crate::blink::{encode_idb_key, encode_v8_blink_ssv};
use crate::gecko::{DecodeError, decode_firefox_idb_key, decode_spidermonkey_blob, folder_to_origin};
use crate::storage::cookies::open_sqlite_ro;
use crate::storage::ff_idb_schema::parse_file_ids;

#[derive(Debug, Clone)]
pub struct XRayOrigin {
    pub origin: String,
    pub idb_dir: PathBuf,
    pub db_count: usize,
}

#[derive(Debug, Clone)]
pub struct XRayRecord {
    pub origin: String,
    pub db_name: String,
    pub store_name: String,
    pub ff_key_bytes: Vec<u8>,
    pub cr_key_bytes: Vec<u8>,
    pub decoded_key: Option<IdbKey>,
    pub ff_raw_bytes: Vec<u8>,
    pub v8_bytes: Vec<u8>,
    pub ast_value: Option<JsValue>,
    pub error: Option<String>,
}

/// Lists all HTTP(S) IndexedDB origins inside a Firefox profile.
pub fn list_xray_origins(ff_profile: &Path) -> Vec<XRayOrigin> {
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
        let db_count = fs::read_dir(&idb_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().and_then(|e| e.to_str()) == Some("sqlite"))
            .count();
        if db_count == 0 {
            continue;
        }
        if let Some(fname) = folder.file_name().and_then(|n| n.to_str()) {
            if let Some(origin) = folder_to_origin(fname) {
                out.push(XRayOrigin {
                    origin,
                    idb_dir,
                    db_count,
                });
            }
        }
    }
    out.sort_by(|a, b| a.origin.cmp(&b.origin));
    out
}

/// Decodes up to `limit` records from `idb_dir` for side-by-side SpiderMonkey/AST/V8 inspection.
pub fn load_xray_records(origin: &str, idb_dir: &Path, limit: usize) -> Vec<XRayRecord> {
    let mut files: Vec<PathBuf> = fs::read_dir(idb_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("sqlite"))
        .collect();
    files.sort();

    let mut records = Vec::new();
    for db_path in files {
        if records.len() >= limit {
            break;
        }
        let files_dir = db_path.with_extension("files");
        let Ok(conn) = open_sqlite_ro(&db_path) else { continue };
        let db_name: String = conn
            .query_row("SELECT name FROM database LIMIT 1", [], |r| r.get(0))
            .unwrap_or_else(|_| db_path.file_stem().unwrap_or_default().to_string_lossy().into_owned());

        let mut store_names: HashMap<i64, String> = HashMap::new();
        if let Ok(mut st) = conn.prepare("SELECT id, name FROM object_store") {
            if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                for (id, name) in rows.flatten() {
                    store_names.insert(id, name);
                }
            }
        }

        let rem = (limit - records.len()) as i64;
        let Ok(mut stmt) = conn.prepare(
            "SELECT object_store_id, key, file_ids, data FROM object_data LIMIT ?1",
        ) else {
            continue;
        };
        let Ok(mut rows) = stmt.query([rem]) else { continue };

        while let Ok(Some(r)) = rows.next() {
            let osid: i64 = r.get(0).unwrap_or(0);
            let Ok(ff_key_bytes) = r.get::<_, Vec<u8>>(1) else { continue };
            let file_ids: Option<String> = r.get(2).ok();
            let store_name = store_names
                .get(&osid)
                .cloned()
                .unwrap_or_else(|| format!("store#{osid}"));

            let data_bytes = match r.get_ref(3) {
                Ok(ValueRef::Blob(b)) => b.to_vec(),
                Ok(ValueRef::Integer(_)) => {
                    let (ext, _) = parse_file_ids(file_ids.as_deref());
                    let Some(eid) = ext else { continue };
                    let Ok(b) = fs::read(files_dir.join(eid)) else { continue };
                    b
                }
                _ => continue,
            };

            let (decoded_key, cr_key_bytes) = match decode_firefox_idb_key(&ff_key_bytes) {
                Ok(k) => {
                    let cr = encode_idb_key(&k);
                    (Some(k), cr)
                }
                Err(_) => (None, Vec::new()),
            };

            match decode_spidermonkey_blob(&data_bytes) {
                Ok(dec) => {
                    let enc = encode_v8_blink_ssv(&dec.value);
                    records.push(XRayRecord {
                        origin: origin.to_string(),
                        db_name: db_name.clone(),
                        store_name,
                        ff_key_bytes,
                        cr_key_bytes,
                        decoded_key,
                        ff_raw_bytes: dec.raw_bytes,
                        v8_bytes: enc.bytes,
                        ast_value: Some(dec.value),
                        error: None,
                    });
                }
                Err(DecodeError::Unclonable(tag)) => {
                    records.push(XRayRecord {
                        origin: origin.to_string(),
                        db_name: db_name.clone(),
                        store_name,
                        ff_key_bytes,
                        cr_key_bytes,
                        decoded_key,
                        ff_raw_bytes: Vec::new(),
                        v8_bytes: Vec::new(),
                        ast_value: None,
                        error: Some(format!("Objet navigateur non portable (tag 0x{tag:08x})")),
                    });
                }
                Err(e) => {
                    records.push(XRayRecord {
                        origin: origin.to_string(),
                        db_name: db_name.clone(),
                        store_name,
                        ff_key_bytes,
                        cr_key_bytes,
                        decoded_key,
                        ff_raw_bytes: Vec::new(),
                        v8_bytes: Vec::new(),
                        ast_value: None,
                        error: Some(e.to_string()),
                    });
                }
            }
        }
    }
    records
}
