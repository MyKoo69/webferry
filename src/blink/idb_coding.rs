//! Chromium IndexedDB LevelDB binary encoding (`idb_cmp1` keys, key paths, and blob entries).

use url::Url;

use crate::ast::IdbKey;
use crate::storage::varint::{encode_minimal_int, push_varint};

use super::ssv::EncodedBlobRef;

pub const CHROMIUM_IDB_SCHEMA_VERSION: u64 = 5;
/// Blink v21 (low 32 bits) + V8 v16 (high 32 bits) -> LE minimal bytes `15 00 00 00 10`.
pub const CHROMIUM_IDB_DATA_VERSION: u64 = (16u64 << 32) | 21u64;
pub const CHROMIUM_MIN_INDEX_ID: u64 = 31;
const WEBKIT_EPOCH_OFFSET_SEC: i64 = 11_644_473_600;

const IDB_KEY_STRING: u8 = 0x01;
const IDB_KEY_DATE: u8 = 0x02;
const IDB_KEY_NUMBER: u8 = 0x03;
const IDB_KEY_ARRAY: u8 = 0x04;
const IDB_KEY_BINARY: u8 = 0x06;

pub fn encode_str16_be(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_be_bytes());
    }
    out
}

pub fn encode_str16_with_len(s: &str) -> Vec<u8> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut out = Vec::with_capacity(4 + units.len() * 2);
    push_varint(&mut out, units.len() as u64);
    for u in units {
        out.extend_from_slice(&u.to_be_bytes());
    }
    out
}

/// Encodes Chromium's compact KeyPrefix header: `((db_len-1)<<5) | ((os_len-1)<<2) | (idx_len-1)`.
pub fn encode_key_prefix(db_id: u64, os_id: u64, idx_id: u64) -> Vec<u8> {
    let db_b = encode_minimal_int(db_id);
    let os_b = encode_minimal_int(os_id);
    let idx_b = encode_minimal_int(idx_id);
    let hdr = (((db_b.len() - 1) as u8) << 5)
        | (((os_b.len() - 1) as u8) << 2)
        | ((idx_b.len() - 1) as u8);
    let mut out = Vec::with_capacity(1 + db_b.len() + os_b.len() + idx_b.len());
    out.push(hdr);
    out.extend_from_slice(&db_b);
    out.extend_from_slice(&os_b);
    out.extend_from_slice(&idx_b);
    out
}

/// Encodes an `IdbKey` into Chromium's `EncodeIDBKey` binary layout.
pub fn encode_idb_key(key: &IdbKey) -> Vec<u8> {
    let mut out = Vec::new();
    push_idb_key(&mut out, key);
    out
}

fn push_idb_key(out: &mut Vec<u8>, key: &IdbKey) {
    match key {
        IdbKey::String(s) => {
            out.push(IDB_KEY_STRING);
            out.extend_from_slice(&encode_str16_with_len(s));
        }
        IdbKey::Date(ms) => {
            out.push(IDB_KEY_DATE);
            out.extend_from_slice(&ms.to_le_bytes());
        }
        IdbKey::Number(n) => {
            out.push(IDB_KEY_NUMBER);
            out.extend_from_slice(&n.to_le_bytes());
        }
        IdbKey::Binary(b) => {
            out.push(IDB_KEY_BINARY);
            push_varint(out, b.len() as u64);
            out.extend_from_slice(b);
        }
        IdbKey::Array(elems) => {
            out.push(IDB_KEY_ARRAY);
            push_varint(out, elems.len() as u64);
            for e in elems {
                push_idb_key(out, e);
            }
        }
    }
}

/// Encodes a SQLite `key_path` (Null, String, or comma-separated Array) for Chromium metadata.
pub fn encode_idb_key_path(key_path: Option<&str>) -> Vec<u8> {
    match key_path {
        None => vec![0x00, 0x00, 0x00],
        Some(kp) if kp.contains(',') => {
            let parts: Vec<&str> = kp.split(',').collect();
            let mut out = vec![0x00, 0x00, 0x02];
            push_varint(&mut out, parts.len() as u64);
            for p in parts {
                out.extend_from_slice(&encode_str16_with_len(p));
            }
            out
        }
        Some(kp) => {
            let mut out = vec![0x00, 0x00, 0x01];
            out.extend_from_slice(&encode_str16_with_len(kp));
            out
        }
    }
}

/// Converts `https://example.com` or `http://localhost:3123` to Chromium's `DatabaseIdentifier`.
pub fn origin_to_chromium_id(origin: &str) -> String {
    if let Ok(u) = Url::parse(origin) {
        let scheme = u.scheme();
        let host = u.host_str().unwrap_or("");
        let port = match (scheme, u.port()) {
            (_, None) | ("http", Some(80)) | ("https", Some(443)) => 0,
            (_, Some(p)) => p,
        };
        format!("{scheme}_{host}_{port}")
    } else {
        origin.replace("://", "_").replace(':', "_")
    }
}

/// Encodes Chromium `BlobEntryKey` (idx=3) values describing external Blob/File entries.
pub fn encode_blob_entry(entries: &[(&EncodedBlobRef, u64)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (bref, blob_num) in entries {
        if bref.is_file {
            out.push(0x01);
            push_varint(&mut out, *blob_num);
            out.extend_from_slice(&encode_str16_with_len(&bref.mime_type));
            push_varint(&mut out, bref.size);
            out.extend_from_slice(&encode_str16_with_len(&bref.name));
            let wk_us = ((bref.last_modified_ms / 1000) + WEBKIT_EPOCH_OFFSET_SEC).max(0) as u64
                * 1_000_000
                + ((bref.last_modified_ms.rem_euclid(1000)) as u64) * 1000;
            push_varint(&mut out, wk_us);
        } else {
            out.push(0x00);
            push_varint(&mut out, *blob_num);
            out.extend_from_slice(&encode_str16_with_len(&bref.mime_type));
            push_varint(&mut out, bref.size);
        }
    }
    out
}
