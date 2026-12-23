//! Pure-Rust decoder for Mozilla's sortable IndexedDB binary key format (`dom/indexedDB/Key.cpp`).

use anyhow::{Result, bail};

use crate::ast::IdbKey;

const E_TERMINATOR: u8 = 0x00;
const E_FLOAT: u8 = 0x10;
const E_DATE: u8 = 0x20;
const E_STRING: u8 = 0x30;
const E_BINARY: u8 = 0x40;
const E_ARRAY: u8 = 0x50;

/// Decodes a Firefox `object_data.key` or `index_data.value` BLOB into an `IdbKey`.
pub fn decode_firefox_idb_key(buf: &[u8]) -> Result<IdbKey> {
    if buf.is_empty() {
        bail!("empty Firefox IDB key");
    }
    let (key, _) = decode_at(buf, 0, 0)?;
    Ok(key)
}

fn decode_at(buf: &[u8], mut pos: usize, type_offset: u8) -> Result<(IdbKey, usize)> {
    if pos >= buf.len() {
        return Ok((IdbKey::Array(Vec::new()), pos));
    }
    let raw_type = buf[pos];
    if raw_type < type_offset {
        bail!("key byte 0x{raw_type:02x} below nesting offset 0x{type_offset:02x}");
    }
    let eff = raw_type - type_offset;

    // Arrays add E_ARRAY (0x50) to the first element's tag byte per nesting level.
    if eff >= E_ARRAY {
        let next_offset = type_offset.saturating_add(E_ARRAY);
        if eff == E_ARRAY {
            return Ok((IdbKey::Array(Vec::new()), pos + 1));
        }
        let mut items = Vec::new();
        let (first, next_pos) = decode_at(buf, pos, next_offset)?;
        items.push(first);
        pos = next_pos;

        while pos < buf.len() {
            let b = buf[pos];
            if b == E_TERMINATOR {
                pos += 1;
                break;
            }
            if b < type_offset.saturating_add(E_FLOAT) {
                break;
            }
            let (elem, np) = decode_at(buf, pos, type_offset)?;
            items.push(elem);
            pos = np;
        }
        return Ok((IdbKey::Array(items), pos));
    }

    pos += 1;
    match eff {
        E_FLOAT => {
            let (val, np) = decode_float(buf, pos);
            Ok((IdbKey::Number(val), np))
        }
        E_DATE => {
            let (ms, np) = decode_float(buf, pos);
            Ok((IdbKey::Date(ms), np))
        }
        E_STRING => {
            let (s, np) = decode_string(buf, pos);
            Ok((IdbKey::String(s), np))
        }
        E_BINARY => {
            let (b, np) = decode_binary(buf, pos);
            Ok((IdbKey::Binary(b), np))
        }
        _ => bail!("unknown Firefox IDB key tag 0x{raw_type:02x} (eff 0x{eff:02x}) at {pos}"),
    }
}

fn decode_float(buf: &[u8], pos: usize) -> (f64, usize) {
    let mut raw = [0u8; 8];
    let take = (buf.len() - pos).min(8);
    raw[..take].copy_from_slice(&buf[pos..pos + take]);
    let mut bits = u64::from_be_bytes(raw);
    if (bits & 0x8000_0000_0000_0000) != 0 {
        bits &= 0x7FFF_FFFF_FFFF_FFFF;
    } else {
        bits = !bits;
    }
    (f64::from_bits(bits), pos + take)
}

fn decode_string(buf: &[u8], mut pos: usize) -> (String, usize) {
    let mut units: Vec<u16> = Vec::new();
    while pos < buf.len() {
        let b0 = buf[pos];
        if b0 == E_TERMINATOR {
            pos += 1;
            break;
        }
        pos += 1;
        if (b0 & 0x80) == 0 {
            units.push((b0 - 1) as u16);
        } else if (b0 & 0x40) == 0 {
            let b1 = buf.get(pos).copied().unwrap_or(0);
            pos += 1;
            let c = (((b0 & 0x3F) as u16) << 8) | (b1 as u16);
            units.push(c.wrapping_add(0x7F));
        } else {
            let b1 = buf.get(pos).copied().unwrap_or(0);
            let b2 = buf.get(pos + 1).copied().unwrap_or(0);
            pos += 2;
            let c = (((b0 & 0x3F) as u16) << 10) | ((b1 as u16) << 2) | ((b2 as u16) >> 6);
            units.push(c);
        }
    }
    (String::from_utf16_lossy(&units), pos)
}

fn decode_binary(buf: &[u8], mut pos: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    while pos < buf.len() {
        let b0 = buf[pos];
        if b0 == E_TERMINATOR {
            pos += 1;
            break;
        }
        pos += 1;
        if (b0 & 0x80) == 0 {
            out.push(b0 - 1);
        } else {
            let b1 = buf.get(pos).copied().unwrap_or(0);
            pos += 1;
            let val = ((((b0 & 0x3F) as u16) << 8) | (b1 as u16)) + 0x7F;
            out.push(val as u8);
        }
    }
    (out, pos)
}
