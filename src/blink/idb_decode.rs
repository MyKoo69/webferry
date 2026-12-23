//! Pure-Rust decoders for Chromium `idb_cmp1` prefixes, IDBKeys, KeyPaths, and BlobEntryKey metadata.

use std::borrow::Cow;
use std::fs;
use std::path::Path;

use anyhow::{Result, bail};

use crate::ast::IdbKey;
use crate::storage::varint::decode_varint;

const WEBKIT_EPOCH_OFFSET_SEC: i64 = 11_644_473_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPrefix {
    pub db_id: u64,
    pub os_id: u64,
    pub idx_id: u64,
}

#[derive(Debug, Clone)]
pub struct DecodedBlobEntry {
    pub blob_number: u64,
    pub mime_type: String,
    pub size: u64,
    pub name: String,
    pub last_modified_ms: i64,
}

/// Decodes Chromium's compact KeyPrefix header, returning `(prefix, next_offset)`.
pub fn decode_key_prefix(buf: &[u8]) -> Result<(KeyPrefix, usize)> {
    if buf.is_empty() {
        bail!("empty KeyPrefix");
    }
    let hdr = buf[0];
    let db_len = ((hdr >> 5) & 0x07) as usize + 1;
    let os_len = ((hdr >> 2) & 0x07) as usize + 1;
    let idx_len = (hdr & 0x03) as usize + 1;
    let total = 1 + db_len + os_len + idx_len;
    if buf.len() < total {
        bail!("truncated KeyPrefix ({} < {total})", buf.len());
    }
    let db_id = decode_minimal_int(&buf[1..1 + db_len]);
    let os_id = decode_minimal_int(&buf[1 + db_len..1 + db_len + os_len]);
    let idx_id = decode_minimal_int(&buf[1 + db_len + os_len..total]);
    Ok((KeyPrefix { db_id, os_id, idx_id }, total))
}

/// Decodes Chromium minimal little-endian integer bytes (`EncodeInt`).
pub fn decode_minimal_int(bytes: &[u8]) -> u64 {
    let mut val = 0u64;
    for (i, &b) in bytes.iter().take(8).enumerate() {
        val |= (b as u64) << (i * 8);
    }
    val
}

pub fn decode_str16_be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

pub fn decode_str16_with_len(buf: &[u8], pos: usize) -> Result<(String, usize)> {
    let (char_len, p) = decode_varint(buf, pos)?;
    let byte_len = (char_len as usize) * 2;
    if p + byte_len > buf.len() {
        bail!("truncated UTF-16-BE string at {p}");
    }
    Ok((decode_str16_be(&buf[p..p + byte_len]), p + byte_len))
}

/// Decodes a Chromium `EncodeIDBKey` slice starting at `pos`.
pub fn decode_idb_key(buf: &[u8], mut pos: usize) -> Result<(IdbKey, usize)> {
    if pos >= buf.len() {
        bail!("empty Chromium IDBKey at {pos}");
    }
    let tag = buf[pos];
    pos += 1;
    match tag {
        0x01 => {
            let (s, np) = decode_str16_with_len(buf, pos)?;
            Ok((IdbKey::String(s), np))
        }
        0x02 => {
            if pos + 8 > buf.len() {
                bail!("truncated Date IDBKey");
            }
            let ms = f64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap());
            Ok((IdbKey::Date(ms), pos + 8))
        }
        0x03 => {
            if pos + 8 > buf.len() {
                bail!("truncated Number IDBKey");
            }
            let n = f64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap());
            Ok((IdbKey::Number(n), pos + 8))
        }
        0x04 => {
            let (len, mut p) = decode_varint(buf, pos)?;
            let mut items = Vec::with_capacity((len as usize).min(1024));
            for _ in 0..len {
                let (item, np) = decode_idb_key(buf, p)?;
                items.push(item);
                p = np;
            }
            Ok((IdbKey::Array(items), p))
        }
        0x06 => {
            let (len, p) = decode_varint(buf, pos)?;
            let len = len as usize;
            if p + len > buf.len() {
                bail!("truncated Binary IDBKey");
            }
            Ok((IdbKey::Binary(buf[p..p + len].to_vec()), p + len))
        }
        other => bail!("unknown Chromium IDBKey tag 0x{other:02x}"),
    }
}

/// Decodes Chromium `EncodeIDBKeyPath` into Firefox's SQLite `key_path` format (None, String, or comma-joined Array).
pub fn decode_idb_key_path(buf: &[u8]) -> Result<Option<String>> {
    if buf.len() < 3 || buf[0] != 0x00 || buf[1] != 0x00 {
        return Ok(None);
    }
    match buf[2] {
        0x00 => Ok(None),
        0x01 => {
            let (s, _) = decode_str16_with_len(buf, 3)?;
            Ok(Some(s))
        }
        0x02 => {
            let (count, mut p) = decode_varint(buf, 3)?;
            let mut parts = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let (s, np) = decode_str16_with_len(buf, p)?;
                parts.push(s);
                p = np;
            }
            Ok(Some(parts.join(",")))
        }
        _ => Ok(None),
    }
}

/// Decodes all `BlobEntryKey` (idx=3) external Blob/File descriptors for one record.
pub fn decode_blob_entries(buf: &[u8]) -> Result<Vec<DecodedBlobEntry>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let kind = buf[pos];
        pos += 1;
        let (blob_number, p) = decode_varint(buf, pos)?;
        let (mime_type, p) = decode_str16_with_len(buf, p)?;
        let (size, mut p) = decode_varint(buf, p)?;
        let (name, last_modified_ms) = if kind == 0x01 {
            let (fname, p2) = decode_str16_with_len(buf, p)?;
            let (wk_us, p3) = decode_varint(buf, p2)?;
            p = p3;
            let unix_ms = (wk_us as i64 / 1000) - (WEBKIT_EPOCH_OFFSET_SEC * 1000);
            (fname, unix_ms)
        } else {
            (String::new(), 0)
        };
        pos = p;
        out.push(DecodedBlobEntry {
            blob_number,
            mime_type,
            size,
            name,
            last_modified_ms,
        });
    }
    Ok(out)
}

/// Unwraps Chromium's `IDBValueWrapper` layers (`0xFF 0x11 0x01` Blob-wrapped and/or `0xFF 0x11 0x02` Snappy).
/// Returns `(raw_ssv_bytes, optional_wrapper_blob_index_to_exclude_from_user_files)`.
pub fn unwrap_chromium_idb_value<'a>(
    raw: &'a [u8],
    blobs: &[DecodedBlobEntry],
    blob_root: &Path,
    db_id: u64,
) -> Result<(Cow<'a, [u8]>, Option<usize>)> {
    let mut cur: Cow<'a, [u8]> = Cow::Borrowed(raw);
    let mut wrapper_blob_idx: Option<usize> = None;

    // Layer 1 (optional): 0xFF 0x11 0x01 <varint_len> <varint_blob_index> (kReplaceWithBlob)
    if cur.len() >= 4 && cur[0] == 0xFF && cur[1] == 0x11 && cur[2] == 0x01 {
        let (_, p1) = decode_varint(&cur, 3)?;
        let (blob_idx, _) = decode_varint(&cur, p1)?;
        let idx = blob_idx as usize;
        let entry = blobs
            .get(idx)
            .ok_or_else(|| anyhow::anyhow!("IDBValueWrapper blob index {idx} out of bounds"))?;
        let path = blob_root
            .join(format!("{db_id:x}"))
            .join(format!("{:02x}", (entry.blob_number >> 8) & 0xFF))
            .join(format!("{:x}", entry.blob_number));
        cur = Cow::Owned(fs::read(&path)?);
        wrapper_blob_idx = Some(idx);
    }

    // Layer 2 (optional): 0xFF 0x11 0x02 <raw_snappy_bytes> (kCompressedWithSnappy)
    if cur.len() >= 4 && cur[0] == 0xFF && cur[1] == 0x11 && cur[2] == 0x02 {
        let decompressed = snap::raw::Decoder::new().decompress_vec(&cur[3..])?;
        cur = Cow::Owned(decompressed);
    }

    Ok((cur, wrapper_blob_idx))
}

/// Parses a Chromium IndexedDB folder name (`https_example.com_0.indexeddb.leveldb`) into an origin URL.
pub fn chromium_idb_dir_to_origin(dir_name: &str) -> Option<String> {
    let stem = dir_name.strip_suffix(".indexeddb.leveldb")?;
    let (scheme, rest) = stem.split_once('_')?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let (host, port_str) = rest.rsplit_once('_')?;
    if host.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if port_str == "0" {
        Some(format!("{scheme}://{host}"))
    } else {
        Some(format!("{scheme}://{host}:{port_str}"))
    }
}
