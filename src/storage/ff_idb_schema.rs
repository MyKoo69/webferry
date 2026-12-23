//! SQLite schema helpers for reading Firefox `idb/*.sqlite` metadata tables.

use std::collections::HashMap;

use rusqlite::Connection;

pub struct FfStore {
    pub ff_id: i64,
    pub auto_inc: bool,
    pub name: String,
    pub key_path: Option<String>,
}

pub struct FfIndex {
    pub ff_id: i64,
    pub name: String,
    pub key_path: Option<String>,
    pub unique: bool,
    pub multi_entry: bool,
}

pub fn load_object_stores(conn: &Connection) -> Vec<FfStore> {
    let mut out = Vec::new();
    if let Ok(mut st) =
        conn.prepare("SELECT id, auto_increment, name, key_path FROM object_store ORDER BY id")
    {
        if let Ok(rows) = st.query_map([], |r| {
            Ok(FfStore {
                ff_id: r.get(0)?,
                auto_inc: r.get::<_, i64>(1).unwrap_or(0) != 0,
                name: r.get(2)?,
                key_path: r.get(3).ok(),
            })
        }) {
            out.extend(rows.flatten());
        }
    }
    out
}

pub fn load_indexes_by_store(conn: &Connection) -> HashMap<i64, Vec<FfIndex>> {
    let mut map: HashMap<i64, Vec<FfIndex>> = HashMap::new();
    if let Ok(mut st) = conn.prepare(
        "SELECT id, object_store_id, name, key_path, unique_index, multientry FROM object_store_index ORDER BY id",
    ) {
        if let Ok(rows) = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(1)?,
                FfIndex {
                    ff_id: r.get(0)?,
                    name: r.get(2)?,
                    key_path: r.get(3).ok(),
                    unique: r.get::<_, i64>(4).unwrap_or(0) != 0,
                    multi_entry: r.get::<_, i64>(5).unwrap_or(0) != 0,
                },
            ))
        }) {
            for (os_id, idx) in rows.flatten() {
                map.entry(os_id).or_default().push(idx);
            }
        }
    }
    map
}

/// Splits Firefox `file_ids` into an optional externalized StructuredClone file (`.N`) and Blob IDs.
pub fn parse_file_ids(raw: Option<&str>) -> (Option<&str>, Vec<&str>) {
    let mut ext_sc = None;
    let mut blobs = Vec::new();
    if let Some(s) = raw {
        for tok in s.split_whitespace() {
            if let Some(stripped) = tok.strip_prefix('.') {
                if ext_sc.is_none() {
                    ext_sc = Some(stripped);
                }
            } else {
                blobs.push(tok);
            }
        }
    }
    (ext_sc, blobs)
}
