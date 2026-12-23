//! LEB128 varint and Chromium minimal little-endian integer encoding helpers.

use anyhow::{Result, bail};

pub fn push_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            out.push(byte | 0x80);
        } else {
            out.push(byte);
            break;
        }
    }
}

pub fn encode_varint(val: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    push_varint(&mut out, val);
    out
}

pub fn decode_varint(buf: &[u8], mut pos: usize) -> Result<(u64, usize)> {
    let mut val = 0u64;
    let mut shift = 0u32;
    loop {
        if pos >= buf.len() {
            bail!("truncated varint at offset {pos}");
        }
        let b = buf[pos];
        pos += 1;
        val |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Ok((val, pos));
        }
        shift += 7;
        if shift >= 64 {
            bail!("varint overflow");
        }
    }
}

/// Chromium `EncodeInt`: minimal little-endian unsigned integer bytes (`0` -> `[0x00]`).
pub fn encode_minimal_int(mut n: u64) -> Vec<u8> {
    if n == 0 {
        return vec![0x00];
    }
    let mut out = Vec::with_capacity(8);
    while n > 0 {
        out.push((n & 0xFF) as u8);
        n >>= 8;
    }
    out
}
