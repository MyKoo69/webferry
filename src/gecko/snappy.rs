//! Snappy decompression for Firefox IndexedDB records (both raw Snappy and Mozilla framed Snappy).

use anyhow::{Result, bail};

use super::tags::SCTAG_HEADER;

const SNAPPY_STREAM_MAGIC: &[u8] = b"\xff\x06\x00\x00sNaPpY";

/// Decompresses Firefox `object_data.data` or externalized `.files/<id>` payloads.
pub fn decompress_firefox_idb_data(blob: &[u8]) -> Result<Vec<u8>> {
    if blob.is_empty() {
        return Ok(Vec::new());
    }
    if blob.starts_with(SNAPPY_STREAM_MAGIC) {
        return decompress_mozilla_framed_snappy(blob);
    }
    // Already uncompressed StructuredClone header (SCTAG_HEADER at bytes 4..8)
    if blob.len() >= 8 && u32::from_le_bytes(blob[4..8].try_into().unwrap()) == SCTAG_HEADER {
        return Ok(blob.to_vec());
    }
    let mut dec = snap::raw::Decoder::new();
    Ok(dec.decompress_vec(blob)?)
}

/// Decompresses Mozilla's framed Snappy chunks (used when IDB records are externalized to `.files/`).
/// Mozilla writes custom checksum headers, so each compressed chunk body is decoded with raw Snappy.
fn decompress_mozilla_framed_snappy(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() * 2);
    let mut dec = snap::raw::Decoder::new();
    let mut pos = 0;

    while pos + 4 <= data.len() {
        let ctype = data[pos];
        let clen =
            (data[pos + 1] as usize) | ((data[pos + 2] as usize) << 8) | ((data[pos + 3] as usize) << 16);
        pos += 4;
        if pos + clen > data.len() {
            bail!("truncated Snappy frame chunk at offset {pos}");
        }
        let chunk = &data[pos..pos + clen];
        pos += clen;

        match ctype {
            0xFF => continue, // Stream identifier ("sNaPpY")
            0x00 if chunk.len() >= 4 => {
                let raw = dec.decompress_vec(&chunk[4..])?;
                out.extend_from_slice(&raw);
            }
            0x01 if chunk.len() >= 4 => {
                out.extend_from_slice(&chunk[4..]);
            }
            0x80..=0xFD => continue, // Skippable padding/metadata
            other => bail!("unsupported Snappy frame chunk 0x{other:02x}"),
        }
    }
    Ok(out)
}
