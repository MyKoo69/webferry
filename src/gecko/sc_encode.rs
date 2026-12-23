//! Pure-Rust encoder for SpiderMonkey's `JS_STRUCTURED_CLONE` binary format + raw Snappy.

use anyhow::Result;

use crate::ast::JsValue;
use crate::ast::value::TypedArrayKind;

use super::tags::*;

/// Scope 3 (`DifferentProcessForIndexedDB`) — exact Firefox 162 `SCTAG_HEADER` payload.
const FF162_HEADER_DATA: u32 = 0x0000_0003;

/// Encodes a `JsValue` AST into Snappy-compressed SpiderMonkey StructuredClone bytes.
pub fn encode_spidermonkey_blob(val: &JsValue) -> Result<Vec<u8>> {
    let raw = encode_spidermonkey_raw(val);
    let mut enc = snap::raw::Encoder::new();
    Ok(enc.compress_vec(&raw)?)
}

/// Encodes a `JsValue` AST into uncompressed 8-byte-aligned SpiderMonkey StructuredClone bytes.
pub fn encode_spidermonkey_raw(val: &JsValue) -> Vec<u8> {
    let mut enc = Encoder {
        buf: Vec::with_capacity(256),
    };
    enc.write_pair(SCTAG_HEADER, FF162_HEADER_DATA);
    enc.write_value(val);
    enc.buf
}

struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    fn write_pair(&mut self, tag: u32, data: u32) {
        self.buf.extend_from_slice(&data.to_le_bytes());
        self.buf.extend_from_slice(&tag.to_le_bytes());
    }

    fn write_u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn write_f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn write_bytes_padded(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
        let pad = (8 - (data.len() % 8)) % 8;
        self.buf.resize(self.buf.len() + pad, 0);
    }

    fn write_string(&mut self, s: &str) {
        if s.chars().all(|c| (c as u32) <= 0xFF) {
            let bytes: Vec<u8> = s.chars().map(|c| c as u8).collect();
            self.write_pair(SCTAG_STRING, (bytes.len() as u32) | 0x8000_0000);
            self.write_bytes_padded(&bytes);
        } else {
            let units: Vec<u16> = s.encode_utf16().collect();
            self.write_pair(SCTAG_STRING, units.len() as u32);
            let mut raw = Vec::with_capacity(units.len() * 2);
            for u in units {
                raw.extend_from_slice(&u.to_le_bytes());
            }
            self.write_bytes_padded(&raw);
        }
    }

    fn write_value(&mut self, val: &JsValue) {
        match val {
            JsValue::Null => self.write_pair(SCTAG_NULL, 0),
            JsValue::Undefined => self.write_pair(SCTAG_UNDEFINED, 0),
            JsValue::Bool(b) => self.write_pair(SCTAG_BOOLEAN, u32::from(*b)),
            JsValue::Int32(n) => self.write_pair(SCTAG_INT, *n as u32),
            JsValue::Double(d) => {
                // Canonicalize NaN so it never collides with SpiderMonkey tag space (> 0xFFF00000).
                let f = if d.is_nan() { f64::from_bits(0x7FF8_0000_0000_0000) } else { *d };
                self.write_f64(f);
            }
            JsValue::BigInt { negative, le_limbs } => {
                let mut padded = le_limbs.clone();
                let rem = padded.len() % 8;
                if rem != 0 {
                    padded.resize(padded.len() + (8 - rem), 0);
                }
                let limbs = (padded.len() / 8) as u32;
                let data = limbs | if *negative && limbs > 0 { 0x8000_0000 } else { 0 };
                self.write_pair(SCTAG_BIGINT, data);
                self.buf.extend_from_slice(&padded);
            }
            JsValue::String(s) => self.write_string(s),
            JsValue::Date(ms) => {
                self.write_pair(SCTAG_DATE_OBJECT, 0);
                self.write_f64(*ms);
            }
            JsValue::RegExp { pattern, flags } => {
                self.write_pair(SCTAG_REGEXP_OBJECT, *flags);
                self.write_string(pattern);
            }
            JsValue::ArrayBuffer(bytes) => {
                self.write_pair(SCTAG_ARRAY_BUFFER_OBJECT_V2, 0);
                self.write_u64(bytes.len() as u64);
                self.write_bytes_padded(bytes);
            }
            JsValue::TypedArray(ta) => {
                if ta.kind == TypedArrayKind::DataView {
                    self.write_pair(SCTAG_DATA_VIEW_OBJECT_V2, 0);
                    self.write_u64(ta.byte_length);
                } else {
                    self.write_pair(SCTAG_TYPED_ARRAY_V2, typed_array_to_scalar(ta.kind));
                    let elem_count = ta.byte_length / ta.kind.elem_size().max(1);
                    self.write_u64(elem_count);
                }
                self.write_pair(SCTAG_ARRAY_BUFFER_OBJECT_V2, 0);
                self.write_u64(ta.buffer.len() as u64);
                self.write_bytes_padded(&ta.buffer);
                self.write_u64(ta.byte_offset);
            }
            JsValue::Array(arr) => {
                self.write_pair(SCTAG_ARRAY_OBJECT, arr.length);
                for (&idx, elem) in &arr.elements {
                    self.write_pair(SCTAG_INT, idx);
                    self.write_value(elem);
                }
                for (k, v) in &arr.props {
                    self.write_string(k);
                    self.write_value(v);
                }
                self.write_pair(SCTAG_END_OF_KEYS, 0);
            }
            JsValue::Object(props) => {
                self.write_pair(SCTAG_OBJECT_OBJECT, 0);
                for (k, v) in props {
                    self.write_string(k);
                    self.write_value(v);
                }
                self.write_pair(SCTAG_END_OF_KEYS, 0);
            }
            JsValue::Map(entries) => {
                self.write_pair(SCTAG_MAP_OBJECT, 0);
                for (k, v) in entries {
                    self.write_value(k);
                    self.write_value(v);
                }
                self.write_pair(SCTAG_END_OF_KEYS, 0);
            }
            JsValue::Set(items) => {
                self.write_pair(SCTAG_SET_OBJECT, 0);
                for item in items {
                    self.write_value(item);
                }
                self.write_pair(SCTAG_END_OF_KEYS, 0);
            }
            JsValue::Blob(b) => {
                self.write_pair(SCTAG_DOM_BLOB, b.file_index);
                self.write_u64(b.size);
                let mime = b.mime_type.as_bytes();
                self.write_u64(mime.len() as u64);
                self.write_bytes_padded(mime);
            }
            JsValue::File(f) => {
                self.write_pair(SCTAG_DOM_FILE, f.file_index);
                self.write_u64(f.size);
                let mime = f.mime_type.as_bytes();
                self.write_u64(mime.len() as u64);
                self.write_bytes_padded(mime);
                self.write_u64(f.last_modified_ms as u64);
                let name = f.name.as_bytes();
                self.write_u64(name.len() as u64);
                self.write_bytes_padded(name);
            }
        }
    }
}

fn typed_array_to_scalar(kind: TypedArrayKind) -> u32 {
    match kind {
        TypedArrayKind::Int8 => 0,
        TypedArrayKind::Uint8 => 1,
        TypedArrayKind::Int16 => 2,
        TypedArrayKind::Uint16 => 3,
        TypedArrayKind::Int32 => 4,
        TypedArrayKind::Uint32 => 5,
        TypedArrayKind::Float32 => 6,
        TypedArrayKind::Float64 => 7,
        TypedArrayKind::Uint8Clamped => 8,
        TypedArrayKind::BigInt64 => 9,
        TypedArrayKind::BigUint64 => 10,
        TypedArrayKind::Float16 => 11,
        TypedArrayKind::DataView => 1,
    }
}
