//! Pure-Rust LevelDB `.ldb`/`.sst` SSTable and `.log` WAL reader for non-destructive merging.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{Result, bail};

use super::leveldb_log::{VALUE_TYPE_DELETE, VALUE_TYPE_PUT, parse_log_records};
use super::varint::decode_varint;

const SSTABLE_MAGIC: u64 = 0xDB47_7524_8B80_FB57;

/// Reads all live `(key -> value)` pairs from an existing LevelDB directory.
pub fn read_leveldb_entries(db_dir: &Path) -> HashMap<Vec<u8>, Vec<u8>> {
    let mut live: HashMap<Vec<u8>, (u64, u8, Vec<u8>)> = HashMap::new();
    if !db_dir.is_dir() {
        return HashMap::new();
    }

    let mut tables = Vec::new();
    let mut logs = Vec::new();
    if let Ok(rd) = fs::read_dir(db_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            match p.extension().and_then(|e| e.to_str()) {
                Some("ldb" | "sst") => tables.push(p),
                Some("log") => logs.push(p),
                _ => {}
            }
        }
    }
    tables.sort();
    logs.sort();

    for path in tables {
        if let Ok(data) = fs::read(&path) {
            let _ = read_sstable_into(&data, &mut live);
        }
    }
    for path in logs {
        if let Ok(data) = fs::read(&path) {
            read_log_into(&data, &mut live);
        }
    }

    live.into_iter()
        .filter_map(|(k, (_, vt, v))| (vt == VALUE_TYPE_PUT).then_some((k, v)))
        .collect()
}

fn read_sstable_into(data: &[u8], live: &mut HashMap<Vec<u8>, (u64, u8, Vec<u8>)>) -> Result<()> {
    if data.len() < 48 {
        bail!("SSTable too short");
    }
    let footer = &data[data.len() - 48..];
    let magic = u64::from_le_bytes(footer[40..48].try_into().unwrap());
    if magic != SSTABLE_MAGIC {
        bail!("invalid SSTable magic");
    }
    let (_, p) = decode_varint(footer, 0)?;
    let (_, p) = decode_varint(footer, p)?;
    let (idx_off, p) = decode_varint(footer, p)?;
    let (idx_sz, _) = decode_varint(footer, p)?;

    for (_, handle) in read_block(data, idx_off as usize, idx_sz as usize)? {
        let (boff, hp) = decode_varint(&handle, 0)?;
        let (bsz, _) = decode_varint(&handle, hp)?;
        for (ikey, val) in read_block(data, boff as usize, bsz as usize)? {
            if ikey.len() < 8 {
                continue;
            }
            let ukey = ikey[..ikey.len() - 8].to_vec();
            let st = u64::from_le_bytes(ikey[ikey.len() - 8..].try_into().unwrap());
            let vt = (st & 0xFF) as u8;
            let seq = st >> 8;
            insert_if_newer(live, ukey, seq, vt, val);
        }
    }
    Ok(())
}

fn read_block(data: &[u8], offset: usize, size: usize) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    if offset + size + 1 > data.len() {
        bail!("block out of bounds");
    }
    let comp = data[offset + size];
    let owned;
    let raw: &[u8] = match comp {
        0 => &data[offset..offset + size],
        1 => {
            owned = snap::raw::Decoder::new().decompress_vec(&data[offset..offset + size])?;
            &owned
        }
        _ => bail!("unsupported SSTable compression {comp}"),
    };
    if raw.len() < 4 {
        return Ok(Vec::new());
    }
    let num_restarts = u32::from_le_bytes(raw[raw.len() - 4..].try_into().unwrap()) as usize;
    let end = raw.len().saturating_sub(4 + num_restarts * 4);
    let mut pos = 0;
    let mut prev = Vec::new();
    let mut out = Vec::new();

    while pos < end {
        let (shared, p) = decode_varint(raw, pos)?;
        let (non_shared, p) = decode_varint(raw, p)?;
        let (vlen, p) = decode_varint(raw, p)?;
        let (sh, ns, vl) = (shared as usize, non_shared as usize, vlen as usize);
        if p + ns + vl > end || sh > prev.len() {
            break;
        }
        let mut key = Vec::with_capacity(sh + ns);
        key.extend_from_slice(&prev[..sh]);
        key.extend_from_slice(&raw[p..p + ns]);
        let val = raw[p + ns..p + ns + vl].to_vec();
        pos = p + ns + vl;
        prev = key.clone();
        out.push((key, val));
    }
    Ok(out)
}

fn read_log_into(data: &[u8], live: &mut HashMap<Vec<u8>, (u64, u8, Vec<u8>)>) {
    for wb in parse_log_records(data) {
        if wb.len() < 12 {
            continue;
        }
        let seq = u64::from_le_bytes(wb[0..8].try_into().unwrap());
        let count = u32::from_le_bytes(wb[8..12].try_into().unwrap());
        let mut pos = 12;
        for i in 0..count {
            if pos >= wb.len() {
                break;
            }
            let tag = wb[pos];
            pos += 1;
            let Ok((klen, p)) = decode_varint(&wb, pos) else { break };
            let klen = klen as usize;
            if p + klen > wb.len() {
                break;
            }
            let key = wb[p..p + klen].to_vec();
            pos = p + klen;
            let cur_seq = seq + i as u64;

            if tag == VALUE_TYPE_PUT {
                let Ok((vlen, vp)) = decode_varint(&wb, pos) else { break };
                let vlen = vlen as usize;
                if vp + vlen > wb.len() {
                    break;
                }
                let val = wb[vp..vp + vlen].to_vec();
                pos = vp + vlen;
                insert_if_newer(live, key, cur_seq, VALUE_TYPE_PUT, val);
            } else {
                insert_if_newer(live, key, cur_seq, VALUE_TYPE_DELETE, Vec::new());
            }
        }
    }
}

fn insert_if_newer(
    live: &mut HashMap<Vec<u8>, (u64, u8, Vec<u8>)>,
    key: Vec<u8>,
    seq: u64,
    vt: u8,
    val: Vec<u8>,
) {
    match live.get(&key) {
        Some((old_seq, _, _)) if *old_seq >= seq => {}
        _ => {
            live.insert(key, (seq, vt, val));
        }
    }
}
