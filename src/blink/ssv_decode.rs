//! Pure-Rust decoder for Blink v18..21 + V8 v13..16 `SerializedScriptValue` binary wire format.

use std::collections::BTreeMap;

use anyhow::{Result, bail};

use crate::ast::value::{JsArray, JsBlob, JsFile, JsTypedArray, JsValue, TypedArrayKind};
use crate::storage::varint::decode_varint;

use super::idb_decode::DecodedBlobEntry;
use super::tags::*;

/// Decodes a Chromium `SerializedScriptValue` payload into an engine-neutral `JsValue` AST.
pub fn decode_v8_blink_ssv(buf: &[u8], blobs: &[DecodedBlobEntry]) -> Result<JsValue> {
    let mut dec = Decoder::new(buf, blobs);
    dec.parse_headers()?;
    dec.read_value()
}

struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
    end: usize,
    blobs: &'a [DecodedBlobEntry],
    refs: Vec<JsValue>,
}

impl<'a> Decoder<'a> {
    fn new(buf: &'a [u8], blobs: &'a [DecodedBlobEntry]) -> Self {
        Self {
            buf,
            pos: 0,
            end: buf.len(),
            blobs,
            refs: Vec::new(),
        }
    }

    fn parse_headers(&mut self) -> Result<()> {
        // Optional Blink version header: 0xFF <blink_ver>
        if self.pos + 2 <= self.end && self.buf[self.pos] == BLINK_VERSION_TAG {
            self.pos += 2;
        }
        // Optional Blink trailer offset header: 0xFE <offset:u64_be> <size:u32_be>
        if self.pos + 13 <= self.end && self.buf[self.pos] == BLINK_TRAILER_OFFSET_TAG {
            let trailer_off =
                u64::from_be_bytes(self.buf[self.pos + 1..self.pos + 9].try_into().unwrap()) as usize;
            let trailer_sz =
                u32::from_be_bytes(self.buf[self.pos + 9..self.pos + 13].try_into().unwrap()) as usize;
            self.pos += 13;
            if trailer_sz > 0 && trailer_off > self.pos && trailer_off <= self.buf.len() {
                self.end = trailer_off;
            }
        }
        // V8 ValueSerializer version header: 0xFF <v8_ver>
        if self.pos + 2 <= self.end && self.buf[self.pos] == V8_VERSION_TAG {
            self.pos += 2;
        }
        Ok(())
    }

    fn read_byte(&mut self) -> Result<u8> {
        if self.pos >= self.end {
            bail!("unexpected EOF in V8 SSV at {}", self.pos);
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn read_varint(&mut self) -> Result<u64> {
        let (v, np) = decode_varint(&self.buf[..self.end], self.pos)?;
        self.pos = np;
        Ok(v)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        if self.pos + len > self.end {
            bail!("truncated V8 payload of {len} bytes at {}", self.pos);
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    fn read_f64(&mut self) -> Result<f64> {
        let b = self.read_bytes(8)?;
        Ok(f64::from_le_bytes(b.try_into().unwrap()))
    }

    fn read_string_tag(&mut self, tag: u8) -> Result<String> {
        let len = self.read_varint()? as usize;
        let raw = self.read_bytes(len)?;
        match tag {
            TAG_ONE_BYTE_STRING => Ok(raw.iter().map(|&b| b as char).collect()),
            TAG_TWO_BYTE_STRING => {
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                Ok(String::from_utf16_lossy(&units))
            }
            b'S' => Ok(String::from_utf8_lossy(raw).into_owned()), // V8 Utf8String
            other => bail!("expected string tag, got 0x{other:02x}"),
        }
    }

    fn read_value(&mut self) -> Result<JsValue> {
        // Skip V8 padding bytes (0x00)
        let mut tag = self.read_byte()?;
        while tag == 0x00 {
            tag = self.read_byte()?;
        }

        match tag {
            TAG_UNDEFINED => Ok(JsValue::Undefined),
            TAG_NULL => Ok(JsValue::Null),
            TAG_TRUE => Ok(JsValue::Bool(true)),
            TAG_FALSE => Ok(JsValue::Bool(false)),
            TAG_INT32 => {
                let zz = self.read_varint()? as u32;
                let signed = ((zz >> 1) as i32) ^ (-((zz & 1) as i32));
                Ok(JsValue::Int32(signed))
            }
            b'U' => {
                let u = self.read_varint()?;
                if u <= i32::MAX as u64 {
                    Ok(JsValue::Int32(u as i32))
                } else {
                    Ok(JsValue::Double(u as f64))
                }
            }
            TAG_DOUBLE => Ok(JsValue::Double(self.read_f64()?)),
            TAG_BIGINT => {
                let bf = self.read_varint()?;
                let negative = (bf & 1) != 0;
                let byte_len = (bf >> 1) as usize;
                let raw = self.read_bytes(byte_len)?.to_vec();
                Ok(JsValue::BigInt { negative, le_limbs: raw })
            }
            TAG_ONE_BYTE_STRING | TAG_TWO_BYTE_STRING | b'S' => {
                Ok(JsValue::String(self.read_string_tag(tag)?))
            }
            TAG_DATE => {
                let v = JsValue::Date(self.read_f64()?);
                self.refs.push(v.clone());
                Ok(v)
            }
            TAG_REGEXP => {
                let stag = self.read_byte()?;
                let pattern = self.read_string_tag(stag)?;
                let flags = self.read_varint()? as u32;
                let v = JsValue::RegExp { pattern, flags };
                self.refs.push(v.clone());
                Ok(v)
            }
            TAG_ARRAY_BUFFER => {
                let len = self.read_varint()? as usize;
                let bytes = self.read_bytes(len)?.to_vec();
                let ab = JsValue::ArrayBuffer(bytes.clone());
                self.refs.push(ab.clone());
                // Check if an ArrayBufferView ('V') immediately follows this ArrayBuffer!
                if self.pos < self.end && self.buf[self.pos] == TAG_ARRAY_BUFFER_VIEW {
                    self.pos += 1;
                    return self.read_view_after_buffer(bytes);
                }
                Ok(ab)
            }
            b'^' => {
                let id = self.read_varint()? as usize;
                let target = self
                    .refs
                    .get(id)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("V8 ObjectReference {id} out of bounds"))?;
                if let JsValue::ArrayBuffer(bytes) = &target {
                    if self.pos < self.end && self.buf[self.pos] == TAG_ARRAY_BUFFER_VIEW {
                        self.pos += 1;
                        return self.read_view_after_buffer(bytes.clone());
                    }
                }
                Ok(target)
            }
            TAG_BEGIN_JS_OBJECT => self.read_object(),
            TAG_BEGIN_DENSE_ARRAY => self.read_dense_array(),
            TAG_BEGIN_SPARSE_ARRAY => self.read_sparse_array(),
            TAG_BEGIN_JS_MAP => self.read_map(),
            TAG_BEGIN_JS_SET => self.read_set(),
            TAG_HOST_OBJECT => self.read_host_object(),
            other => bail!("unsupported V8 wire tag 0x{other:02x} at pos {}", self.pos - 1),
        }
    }

    fn read_view_after_buffer(&mut self, buffer: Vec<u8>) -> Result<JsValue> {
        let vtag = self.read_byte()?;
        let byte_offset = self.read_varint()?;
        let byte_length = self.read_varint()?;
        let _flags = self.read_varint()?;
        let kind = view_tag_to_kind(vtag);
        let v = JsValue::TypedArray(JsTypedArray {
            kind,
            buffer,
            byte_offset,
            byte_length,
        });
        self.refs.push(v.clone());
        Ok(v)
    }

    fn read_object(&mut self) -> Result<JsValue> {
        let slot = self.refs.len();
        self.refs.push(JsValue::Undefined);
        let mut props = Vec::new();
        while self.pos < self.end && self.buf[self.pos] != TAG_END_JS_OBJECT {
            let k = value_to_prop_key(self.read_value()?);
            let v = self.read_value()?;
            props.push((k, v));
        }
        let _ = self.read_byte()?; // '{'
        let _count = self.read_varint()?;
        let v = JsValue::Object(props);
        self.refs[slot] = v.clone();
        Ok(v)
    }

    fn read_dense_array(&mut self) -> Result<JsValue> {
        let slot = self.refs.len();
        self.refs.push(JsValue::Undefined);
        let length = self.read_varint()? as u32;
        let mut elements = BTreeMap::new();
        for i in 0..length {
            if self.pos < self.end && self.buf[self.pos] == TAG_THE_HOLE {
                self.pos += 1;
            } else {
                elements.insert(i, self.read_value()?);
            }
        }
        let mut props = Vec::new();
        while self.pos < self.end && self.buf[self.pos] != TAG_END_DENSE_ARRAY {
            let k = value_to_prop_key(self.read_value()?);
            let v = self.read_value()?;
            props.push((k, v));
        }
        let _ = self.read_byte()?; // '$'
        let _extra = self.read_varint()?;
        let _len2 = self.read_varint()?;
        let v = JsValue::Array(JsArray { length, elements, props });
        self.refs[slot] = v.clone();
        Ok(v)
    }

    fn read_sparse_array(&mut self) -> Result<JsValue> {
        let slot = self.refs.len();
        self.refs.push(JsValue::Undefined);
        let length = self.read_varint()? as u32;
        let mut elements = BTreeMap::new();
        let mut props = Vec::new();
        while self.pos < self.end && self.buf[self.pos] != TAG_END_SPARSE_ARRAY {
            let k = self.read_value()?;
            let v = self.read_value()?;
            match &k {
                JsValue::Int32(i) if *i >= 0 && (*i as u32) < length => {
                    elements.insert(*i as u32, v);
                }
                _ => props.push((value_to_prop_key(k), v)),
            }
        }
        let _ = self.read_byte()?; // '@'
        let _prop_count = self.read_varint()?;
        let _len2 = self.read_varint()?;
        let v = JsValue::Array(JsArray { length, elements, props });
        self.refs[slot] = v.clone();
        Ok(v)
    }

    fn read_map(&mut self) -> Result<JsValue> {
        let slot = self.refs.len();
        self.refs.push(JsValue::Undefined);
        let mut entries = Vec::new();
        while self.pos < self.end && self.buf[self.pos] != TAG_END_JS_MAP {
            let k = self.read_value()?;
            let v = self.read_value()?;
            entries.push((k, v));
        }
        let _ = self.read_byte()?; // ':'
        let _count = self.read_varint()?;
        let v = JsValue::Map(entries);
        self.refs[slot] = v.clone();
        Ok(v)
    }

    fn read_set(&mut self) -> Result<JsValue> {
        let slot = self.refs.len();
        self.refs.push(JsValue::Undefined);
        let mut items = Vec::new();
        while self.pos < self.end && self.buf[self.pos] != TAG_END_JS_SET {
            items.push(self.read_value()?);
        }
        let _ = self.read_byte()?; // ','
        let _count = self.read_varint()?;
        let v = JsValue::Set(items);
        self.refs[slot] = v.clone();
        Ok(v)
    }

    fn read_host_object(&mut self) -> Result<JsValue> {
        let htag = self.read_byte()?;
        match htag {
            BLINK_BLOB_INDEX_TAG => {
                let idx = self.read_varint()? as usize;
                let entry = self
                    .blobs
                    .get(idx)
                    .ok_or_else(|| anyhow::anyhow!("Blink BlobIndex {idx} missing"))?;
                let v = JsValue::Blob(JsBlob {
                    file_index: idx as u32,
                    size: entry.size,
                    mime_type: entry.mime_type.clone(),
                });
                self.refs.push(v.clone());
                Ok(v)
            }
            BLINK_FILE_INDEX_TAG => {
                let idx = self.read_varint()? as usize;
                let entry = self
                    .blobs
                    .get(idx)
                    .ok_or_else(|| anyhow::anyhow!("Blink FileIndex {idx} missing"))?;
                let v = JsValue::File(JsFile {
                    file_index: idx as u32,
                    size: entry.size,
                    mime_type: entry.mime_type.clone(),
                    name: entry.name.clone(),
                    last_modified_ms: entry.last_modified_ms,
                });
                self.refs.push(v.clone());
                Ok(v)
            }
            other => bail!("unsupported Blink HostObject tag 0x{other:02x}"),
        }
    }
}

fn view_tag_to_kind(tag: u8) -> TypedArrayKind {
    match tag {
        b'b' => TypedArrayKind::Int8,
        b'B' => TypedArrayKind::Uint8,
        b'C' => TypedArrayKind::Uint8Clamped,
        b'w' => TypedArrayKind::Int16,
        b'W' => TypedArrayKind::Uint16,
        b'd' => TypedArrayKind::Int32,
        b'D' => TypedArrayKind::Uint32,
        b'f' => TypedArrayKind::Float32,
        b'F' => TypedArrayKind::Float64,
        b'q' => TypedArrayKind::BigInt64,
        b'Q' => TypedArrayKind::BigUint64,
        b'h' => TypedArrayKind::Float16,
        b'?' => TypedArrayKind::DataView,
        _ => TypedArrayKind::Uint8,
    }
}

fn value_to_prop_key(v: JsValue) -> String {
    match v {
        JsValue::String(s) => s,
        JsValue::Int32(i) => i.to_string(),
        JsValue::Double(d) if d.fract() == 0.0 && !d.is_nan() => format!("{}", d as i64),
        JsValue::Double(d) => d.to_string(),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blink::ssv::encode_v8_blink_ssv;
    use crate::gecko::{decode_spidermonkey_blob, encode_spidermonkey_blob};

    #[test]
    fn full_bidirectional_ast_roundtrip_blink_and_spidermonkey() {
        let mut elems = BTreeMap::new();
        elems.insert(0, JsValue::Int32(-42));
        elems.insert(1, JsValue::Double(3.14159));
        elems.insert(2, JsValue::String("héllo 🚀".into()));
        let orig = JsValue::Object(vec![
            ("ok".into(), JsValue::Bool(true)),
            ("empty".into(), JsValue::Null),
            ("missing".into(), JsValue::Undefined),
            ("when".into(), JsValue::Date(1_735_000_000_000.0)),
            ("re".into(), JsValue::RegExp { pattern: "^abc$".into(), flags: 2 }),
            ("big".into(), JsValue::BigInt { negative: true, le_limbs: vec![1, 2, 3, 4, 5, 6, 7, 8] }),
            ("buf".into(), JsValue::ArrayBuffer(vec![0xDE, 0xAD, 0xBE, 0xEF])),
            (
                "u8".into(),
                JsValue::TypedArray(JsTypedArray {
                    kind: TypedArrayKind::Uint8,
                    buffer: vec![10, 20, 30, 40],
                    byte_offset: 1,
                    byte_length: 2,
                }),
            ),
            ("arr".into(), JsValue::Array(JsArray { length: 3, elements: elems, props: vec![] })),
            ("map".into(), JsValue::Map(vec![(JsValue::String("k".into()), JsValue::Int32(7))])),
            ("set".into(), JsValue::Set(vec![JsValue::String("x".into()), JsValue::Bool(false)])),
        ]);

        // AST -> Blink/V8 -> AST -> SpiderMonkey -> AST
        let encoded = encode_v8_blink_ssv(&orig);
        let decoded_from_v8 = decode_v8_blink_ssv(&encoded.bytes, &[]).expect("v8 decode");
        let sm_bytes = encode_spidermonkey_blob(&decoded_from_v8).expect("sm encode");
        let decoded_from_sm = decode_spidermonkey_blob(&sm_bytes).expect("sm decode").value;
        assert_eq!(format!("{decoded_from_sm:?}"), format!("{orig:?}"));
    }
}
