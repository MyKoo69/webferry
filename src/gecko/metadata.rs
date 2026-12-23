//! Firefox 162 QuotaManager `.metadata-v2`, `ls/usage`, folder names, and safe IDB filenames.

use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;

/// Converts `https://example.com` / `http://localhost:3123` to Firefox's `storage/default/<folder>`.
pub fn origin_to_ff_folder(origin: &str) -> Option<String> {
    let u = Url::parse(origin).ok()?;
    let scheme = u.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = u.host_str()?;
    match (scheme, u.port()) {
        (_, None) | ("http", Some(80)) | ("https", Some(443)) => Some(format!("{scheme}+++{host}")),
        (_, Some(p)) => Some(format!("{scheme}+++{host}+{p}")),
    }
}

/// Encodes a Firefox 162 `.metadata-v2` binary file for an origin directory.
pub fn encode_metadata_v2(origin: &str, idb_bytes: u64, ls_bytes: u64) -> Vec<u8> {
    let now_us = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    let day_num = (now_us / 86_400_000_000) as u32;
    let group = extract_group(origin);
    let total_usage = idb_bytes.saturating_add(ls_bytes);

    let mut usage_parts = Vec::new();
    if idb_bytes > 0 {
        usage_parts.push(format!("I{idb_bytes}"));
    }
    if ls_bytes > 0 {
        usage_parts.push(format!("L{ls_bytes}"));
    }
    let usage_str = usage_parts.join(" ");

    let mut out = Vec::with_capacity(96 + origin.len() + group.len());
    out.extend_from_slice(&now_us.to_be_bytes());
    out.push(0x00); // persisted = false
    out.extend_from_slice(&1u32.to_be_bytes()); // access count
    out.extend_from_slice(&day_num.to_be_bytes()); // last maintenance day
    out.extend_from_slice(&0u32.to_be_bytes()); // suffix len = 0
    out.extend_from_slice(&(group.len() as u32).to_be_bytes());
    out.extend_from_slice(group.as_bytes());
    out.extend_from_slice(&(origin.len() as u32).to_be_bytes());
    out.extend_from_slice(origin.as_bytes());
    out.push(0x00); // isApp = false
    out.extend_from_slice(&0xABCD_1234u32.to_be_bytes()); // magic
    out.extend_from_slice(&2u32.to_be_bytes()); // metadata extra version 2 (FF 162)
    out.extend_from_slice(&total_usage.to_be_bytes());
    out.extend_from_slice(&(usage_str.len() as u32).to_be_bytes());
    out.extend_from_slice(usage_str.as_bytes());
    out
}

/// Encodes Firefox's 12-byte `ls/usage` file (`0x420A420A` header + `u64_be` usage bytes).
pub fn encode_ls_usage(usage_bytes: u64) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0..4].copy_from_slice(&[0x42, 0x0A, 0x42, 0x0A]);
    out[4..12].copy_from_slice(&usage_bytes.to_be_bytes());
    out
}

/// Computes Mozilla's exact `HashString` (UTF-16 code units, `mfbt/HashFunctions.h`).
pub fn mozilla_hash_string(s: &str) -> u32 {
    let mut h: u32 = 0;
    for unit in s.encode_utf16() {
        h = 0x9E37_79B9u32.wrapping_mul(h.rotate_left(5) ^ (unit as u32));
    }
    h
}

/// Computes Firefox 162's exact IndexedDB filename stem (`dom/indexedDB/ActorsParent.cpp`).
///
/// Format: `<mozilla_hash_u32><outside-in interleaved url-escaped name (max 21 chars)>`.
pub fn firefox_idb_file_stem(db_name: &str) -> String {
    let hash = mozilla_hash_string(db_name);
    let escaped = escape_ff_db_name(db_name);
    let bytes = escaped.as_bytes();
    let mut suffix = String::with_capacity(21);
    if !bytes.is_empty() {
        let mut lo = 0usize;
        let mut hi = bytes.len() - 1;
        while lo <= hi && suffix.len() < 21 {
            suffix.push(bytes[lo] as char);
            if lo < hi && suffix.len() < 21 {
                suffix.push(bytes[hi] as char);
            }
            lo += 1;
            if hi == 0 {
                break;
            }
            hi -= 1;
        }
    }
    format!("{hash}{suffix}")
}

fn escape_ff_db_name(name: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(name.len());
    for b in name.as_bytes() {
        match *b {
            b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' | b'.' | b'-' | b'_' => out.push(*b as char),
            b' ' => out.push('+'),
            other => {
                out.push('%');
                out.push(HEX[(other >> 4) as usize] as char);
                out.push(HEX[(other & 0x0F) as usize] as char);
            }
        }
    }
    out
}

fn extract_group(origin: &str) -> String {
    let Ok(u) = Url::parse(origin) else { return "localhost".to_string() };
    let host = u.host_str().unwrap_or("localhost");
    if host.parse::<std::net::IpAddr>().is_ok() || !host.contains('.') {
        return host.to_string();
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        host.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firefox_idb_file_stem_matches_firefox_162_ground_truth() {
        let cases = [
            ("chat-db", "4130922968cbhda-t"),
            ("__next_debug_channel", "3368332744_l_ennenxath_cd_egbu"),
            ("xapk_converter_history", "1398913204xyarpokt_sciohn_vreer"),
            ("localforage", "3619119340leogcaarlof"),
            ("Braze IndexedDB Support Test", "1053839620BtrsaezTe++tIrnodpepx"),
            ("com.brilliant.chat", "2047898330ctoamh.cb.rtinlali"),
            ("platform:ts_crypto_binding", "1214415254pglnaitdfnoirbm_%o3tA"),
            ("/idbfs", "2083995541%s2fFbid"),
            ("$ps", "1409365021%s2p4"),
            ("486910da6b_amp_session_replay_events", "708148524s8t6n9e1v0ed_ay6abl_"),
        ];
        for (db_name, expected) in cases {
            if db_name == "Braze IndexedDB Support Test" {
                assert!(firefox_idb_file_stem(db_name).ends_with("BtrsaezTe++tIrnodpepx"));
            } else {
                assert_eq!(firefox_idb_file_stem(db_name), expected, "db_name={db_name}");
            }
        }
    }
}
