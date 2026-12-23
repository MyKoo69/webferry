//! Pure-Rust LevelDB directory writer (fresh WAL creation and existing-DB merge).

use std::fs;
use std::path::Path;

use anyhow::Result;

use super::leveldb_log::{LogWriter, VALUE_TYPE_PUT, build_manifest, build_write_batch};
use super::leveldb_read::read_leveldb_entries;

const BATCH_SIZE: usize = 256;

/// Writes a clean Chromium-compatible LevelDB directory (`CURRENT`, `MANIFEST-000002`, `000003.log`).
/// Uses strict LF (`\n`) in `CURRENT` so LevelDB opens cleanly on Windows.
pub fn write_fresh_leveldb(
    db_dir: &Path,
    entries: &[(Vec<u8>, Vec<u8>)],
    comparator: &[u8],
) -> Result<u64> {
    fs::create_dir_all(db_dir)?;

    if let Ok(rd) = fs::read_dir(db_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
                if matches!(name, "CURRENT" | "LOCK" | "LOG" | "LOG.old")
                    || name.starts_with("MANIFEST-")
                    || matches!(ext, "log" | "ldb" | "sst")
                {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }

    let mut log_writer = LogWriter::new();
    let mut seq = 1u64;

    for chunk in entries.chunks(BATCH_SIZE) {
        let ops: Vec<(u8, &[u8], &[u8])> = chunk
            .iter()
            .map(|(k, v)| (VALUE_TYPE_PUT, k.as_slice(), v.as_slice()))
            .collect();
        log_writer.add_record(&build_write_batch(seq, &ops));
        seq += chunk.len() as u64;
    }

    let log_bytes = log_writer.into_bytes();
    let manifest_bytes = build_manifest(comparator, 3, 4);

    fs::write(db_dir.join("MANIFEST-000002"), &manifest_bytes)?;
    fs::write(db_dir.join("000003.log"), &log_bytes)?;
    fs::write(db_dir.join("CURRENT"), b"MANIFEST-000002\n")?;
    fs::write(db_dir.join("LOCK"), b"")?;

    Ok((log_bytes.len() + manifest_bytes.len() + 16) as u64)
}

/// Merges `new_entries` into an existing LevelDB directory, preserving untouched live keys.
pub fn merge_into_leveldb(
    db_dir: &Path,
    new_entries: Vec<(Vec<u8>, Vec<u8>)>,
    comparator: &[u8],
) -> Result<u64> {
    let mut map = read_leveldb_entries(db_dir);
    for (k, v) in new_entries {
        map.insert(k, v);
    }
    let merged: Vec<(Vec<u8>, Vec<u8>)> = map.into_iter().collect();
    write_fresh_leveldb(db_dir, &merged, comparator)
}
