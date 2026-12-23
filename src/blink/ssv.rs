//! Pure-Rust Blink v21 + V8 v16 `SerializedScriptValue` binary encoder.

use crate::ast::JsValue;
use crate::storage::varint::push_varint;

use super::tags::*;

#[derive(Debug, Clone)]
pub struct EncodedBlobRef {
    pub is_file: bool,
    pub ff_file_index: u32,
    pub size: u64,
    pub mime_type: String,
    pub name: String,
    pub last_modified_ms: i64,
}

pub struct EncodedSsv {
    pub bytes: Vec<u8>,
    pub blobs: Vec<EncodedBlobRef>,
}

/// Encodes an engine-neutral `JsValue` AST into Blink v21 + V8 v16 wire bytes.
pub fn encode_v8_blink_ssv(val: &JsValue) -> EncodedSsv {
    let mut enc = Encoder::new();
    enc.write_value(val);
    enc.finish()
}

struct Encoder {
    v8: Vec<u8>,
    blobs: Vec<EncodedBlobRef>,
    interfaces: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        let mut v8 = Vec::with_capacity(128);
        v8.push(V8_VERSION_TAG);
        v8.push(V8_FORMAT_VERSION);
        Self {
            v8,
            blobs: Vec::new(),
            interfaces: Vec::new(),
        }
    }

    fn write_string(&mut self, s: &str) {
        if s.chars().all(|c| (c as u32) <= 0xFF) {
            self.v8.push(TAG_ONE_BYTE_STRING);
            let len = s.chars().count();
            push_varint(&mut self.v8, len as u64);
            self.v8.extend(s.chars().map(|c| c as u8));
        } else {
            self.v8.push(TAG_TWO_BYTE_STRING);
            let units: Vec<u16> = s.encode_utf16().collect();
            push_varint(&mut self.v8, (units.len() * 2) as u64);
            for u in units {
                self.v8.extend_from_slice(&u.to_le_bytes());
            }
        }
    }

    fn write_bigint(&mut self, negative: bool, le_limbs: &[u8]) {
        self.v8.push(TAG_BIGINT);
        if le_limbs.is_empty() || le_limbs.iter().all(|&b| b == 0) {
            self.v8.push(0);
            return;
        }
        // V8 expects bitfield = (byte_length << 1) | sign_bit, with byte_length multiple of 8.
        let bitfield = ((le_limbs.len() as u64) << 1) | u64::from(negative);
        push_varint(&mut self.v8, bitfield);
        self.v8.extend_from_slice(le_limbs);
    }

    fn push_interface(&mut self, tag: u8) {
        if !self.interfaces.contains(&tag) {
            self.interfaces.push(tag);
        }
    }

    fn write_value(&mut self, val: &JsValue) {
        match val {
            JsValue::Undefined => self.v8.push(TAG_UNDEFINED),
            JsValue::Null => self.v8.push(TAG_NULL),
            JsValue::Bool(true) => self.v8.push(TAG_TRUE),
            JsValue::Bool(false) => self.v8.push(TAG_FALSE),
            JsValue::Int32(n) => {
                self.v8.push(TAG_INT32);
                let zigzag = ((*n << 1) ^ (*n >> 31)) as u32;
                push_varint(&mut self.v8, zigzag as u64);
            }
            JsValue::Double(d) => {
                self.v8.push(TAG_DOUBLE);
                self.v8.extend_from_slice(&d.to_le_bytes());
            }
            JsValue::BigInt { negative, le_limbs } => self.write_bigint(*negative, le_limbs),
            JsValue::String(s) => self.write_string(s),
            JsValue::Date(ms) => {
                self.v8.push(TAG_DATE);
                self.v8.extend_from_slice(&ms.to_le_bytes());
            }
            JsValue::RegExp { pattern, flags } => {
                self.v8.push(TAG_REGEXP);
                self.write_string(pattern);
                push_varint(&mut self.v8, *flags as u64);
            }
            JsValue::ArrayBuffer(bytes) => {
                self.v8.push(TAG_ARRAY_BUFFER);
                push_varint(&mut self.v8, bytes.len() as u64);
                self.v8.extend_from_slice(bytes);
            }
            JsValue::TypedArray(ta) => {
                // V8 expects the backing ArrayBuffer immediately before the ArrayBufferView.
                self.v8.push(TAG_ARRAY_BUFFER);
                push_varint(&mut self.v8, ta.buffer.len() as u64);
                self.v8.extend_from_slice(&ta.buffer);
                self.v8.push(TAG_ARRAY_BUFFER_VIEW);
                self.v8.push(typed_array_view_tag(ta.kind));
                push_varint(&mut self.v8, ta.byte_offset);
                push_varint(&mut self.v8, ta.byte_length);
                push_varint(&mut self.v8, 0); // view flags
            }
            JsValue::Blob(b) => {
                let idx = self.blobs.len() as u64;
                self.blobs.push(EncodedBlobRef {
                    is_file: false,
                    ff_file_index: b.file_index,
                    size: b.size,
                    mime_type: b.mime_type.clone(),
                    name: String::new(),
                    last_modified_ms: 0,
                });
                self.push_interface(BLINK_BLOB_INDEX_TAG);
                self.v8.push(TAG_HOST_OBJECT);
                self.v8.push(BLINK_BLOB_INDEX_TAG);
                push_varint(&mut self.v8, idx);
            }
            JsValue::File(f) => {
                let idx = self.blobs.len() as u64;
                self.blobs.push(EncodedBlobRef {
                    is_file: true,
                    ff_file_index: f.file_index,
                    size: f.size,
                    mime_type: f.mime_type.clone(),
                    name: f.name.clone(),
                    last_modified_ms: f.last_modified_ms,
                });
                self.push_interface(BLINK_FILE_INDEX_TAG);
                self.v8.push(TAG_HOST_OBJECT);
                self.v8.push(BLINK_FILE_INDEX_TAG);
                push_varint(&mut self.v8, idx);
            }
            JsValue::Array(arr) => {
                let use_dense = arr.props.is_empty()
                    && (arr.length == 0 || (arr.elements.len() * 2) >= arr.length as usize);
                if use_dense {
                    self.v8.push(TAG_BEGIN_DENSE_ARRAY);
                    push_varint(&mut self.v8, arr.length as u64);
                    for i in 0..arr.length {
                        if let Some(elem) = arr.elements.get(&i) {
                            self.write_value(elem);
                        } else {
                            self.v8.push(TAG_THE_HOLE);
                        }
                    }
                    self.v8.push(TAG_END_DENSE_ARRAY);
                    push_varint(&mut self.v8, 0);
                    push_varint(&mut self.v8, arr.length as u64);
                } else {
                    self.v8.push(TAG_BEGIN_SPARSE_ARRAY);
                    push_varint(&mut self.v8, arr.length as u64);
                    let mut count = 0u64;
                    for (&idx, elem) in &arr.elements {
                        self.write_value(&JsValue::Int32(idx as i32));
                        self.write_value(elem);
                        count += 1;
                    }
                    for (k, v) in &arr.props {
                        self.write_string(k);
                        self.write_value(v);
                        count += 1;
                    }
                    self.v8.push(TAG_END_SPARSE_ARRAY);
                    push_varint(&mut self.v8, count);
                    push_varint(&mut self.v8, arr.length as u64);
                }
            }
            JsValue::Object(props) => {
                self.v8.push(TAG_BEGIN_JS_OBJECT);
                for (k, v) in props {
                    self.write_string(k);
                    self.write_value(v);
                }
                self.v8.push(TAG_END_JS_OBJECT);
                push_varint(&mut self.v8, props.len() as u64);
            }
            JsValue::Map(entries) => {
                self.v8.push(TAG_BEGIN_JS_MAP);
                for (k, v) in entries {
                    self.write_value(k);
                    self.write_value(v);
                }
                self.v8.push(TAG_END_JS_MAP);
                push_varint(&mut self.v8, (entries.len() * 2) as u64);
            }
            JsValue::Set(items) => {
                self.v8.push(TAG_BEGIN_JS_SET);
                for item in items {
                    self.write_value(item);
                }
                self.v8.push(TAG_END_JS_SET);
                push_varint(&mut self.v8, items.len() as u64);
            }
        }
    }

    fn finish(self) -> EncodedSsv {
        let mut trailer = Vec::new();
        if !self.interfaces.is_empty() {
            trailer.push(BLINK_TRAILER_REQUIRES_INTERFACES_TAG);
            trailer.extend_from_slice(&(self.interfaces.len() as u32).to_be_bytes());
            trailer.extend_from_slice(&self.interfaces);
        }

        const HEADER_LEN: u64 = 15; // 2 (version) + 1 (0xFE) + 8 (offset) + 4 (size)
        let (trailer_off, trailer_sz) = if trailer.is_empty() {
            (0u64, 0u32)
        } else {
            (HEADER_LEN + self.v8.len() as u64, trailer.len() as u32)
        };

        let mut bytes = Vec::with_capacity(HEADER_LEN as usize + self.v8.len() + trailer.len());
        bytes.push(BLINK_VERSION_TAG);
        bytes.push(BLINK_FORMAT_VERSION);
        bytes.push(BLINK_TRAILER_OFFSET_TAG);
        bytes.extend_from_slice(&trailer_off.to_be_bytes());
        bytes.extend_from_slice(&trailer_sz.to_be_bytes());
        bytes.extend_from_slice(&self.v8);
        bytes.extend_from_slice(&trailer);

        EncodedSsv {
            bytes,
            blobs: self.blobs,
        }
    }
}
