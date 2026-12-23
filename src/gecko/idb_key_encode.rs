//! Pure-Rust encoder for Mozilla's sortable IndexedDB binary key format (`dom/indexedDB/Key.cpp`).

use crate::ast::IdbKey;

const E_TERMINATOR: u8 = 0x00;
const E_FLOAT: u8 = 0x10;
const E_DATE: u8 = 0x20;
const E_STRING: u8 = 0x30;
const E_BINARY: u8 = 0x40;
const E_ARRAY: u8 = 0x50;

/// Encodes an engine-neutral `IdbKey` into Firefox's `object_data.key` / `index_data.value` BLOB.
pub fn encode_firefox_idb_key(key: &IdbKey) -> Vec<u8> {
    let mut out = Vec::with_capacity(32);
    encode_key_inner(key, 0, &mut out);
    // Mozilla trims trailing 0x00 bytes at the very end of the encoded key buffer.
    while out.len() > 1 && out.last() == Some(&0x00) {
        out.pop();
    }
    out
}

fn encode_key_inner(key: &IdbKey, type_offset: u8, out: &mut Vec<u8>) {
    match key {
        IdbKey::Number(n) => {
            out.push(E_FLOAT.wrapping_add(type_offset));
            encode_float(*n, out);
        }
        IdbKey::Date(ms) => {
            out.push(E_DATE.wrapping_add(type_offset));
            encode_float(*ms, out);
        }
        IdbKey::String(s) => {
            out.push(E_STRING.wrapping_add(type_offset));
            encode_string(s, out);
            out.push(E_TERMINATOR);
        }
        IdbKey::Binary(bytes) => {
            out.push(E_BINARY.wrapping_add(type_offset));
            encode_binary(bytes, out);
            out.push(E_TERMINATOR);
        }
        IdbKey::Array(items) => {
            if items.is_empty() {
                out.push(E_ARRAY.wrapping_add(type_offset));
                return;
            }
            let next_offset = type_offset.wrapping_add(E_ARRAY);
            encode_key_inner(&items[0], next_offset, out);
            for elem in &items[1..] {
                encode_key_inner(elem, type_offset, out);
            }
            out.push(E_TERMINATOR);
        }
    }
}

fn encode_float(val: f64, out: &mut Vec<u8>) {
    let mut bits = if val == 0.0 { 0u64 } else { val.to_bits() };
    if (bits & 0x8000_0000_0000_0000) != 0 {
        bits = !bits;
    } else {
        bits |= 0x8000_0000_0000_0000;
    }
    out.extend_from_slice(&bits.to_be_bytes());
}

fn encode_string(s: &str, out: &mut Vec<u8>) {
    for unit in s.encode_utf16() {
        if unit <= 0x7E {
            out.push((unit + 1) as u8);
        } else if unit <= 0x3FFF + 0x7F {
            let adj = unit - 0x7F;
            out.push(0x80 | ((adj >> 8) as u8 & 0x3F));
            out.push((adj & 0xFF) as u8);
        } else {
            out.push(0xC0 | ((unit >> 10) as u8 & 0x3F));
            out.push(((unit >> 2) & 0xFF) as u8);
            out.push(((unit & 0x03) << 6) as u8);
        }
    }
}

fn encode_binary(bytes: &[u8], out: &mut Vec<u8>) {
    for &b in bytes {
        if b <= 0x7E {
            out.push(b + 1);
        } else {
            let adj = (b as u16) - 0x7F;
            out.push(0x80 | ((adj >> 8) as u8 & 0x3F));
            out.push((adj & 0xFF) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gecko::decode_firefox_idb_key;

    #[test]
    fn firefox_key_roundtrip_all_types() {
        let cases = vec![
            IdbKey::Number(0.0),
            IdbKey::Number(1.0),
            IdbKey::Number(-42.5),
            IdbKey::Number(123456.789),
            IdbKey::Date(1_700_000_000_000.0),
            IdbKey::String("hello world".into()),
            IdbKey::String("café 🔥 日本語".into()),
            IdbKey::Binary(vec![0, 1, 126, 127, 128, 255]),
            IdbKey::Array(vec![
                IdbKey::String("comp".into()),
                IdbKey::Number(7.0),
                IdbKey::Date(1_700_000_000_000.0),
            ]),
        ];
        for key in cases {
            let enc = encode_firefox_idb_key(&key);
            let dec = decode_firefox_idb_key(&enc).expect("roundtrip decode");
            assert_eq!(dec, key);
        }
    }
}
