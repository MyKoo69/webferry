//! Pure-Rust decoder for SpiderMonkey's `JS_STRUCTURED_CLONE` 64-bit word stream.

use std::collections::BTreeMap;

use thiserror::Error;

use crate::ast::value::{JsArray, JsBlob, JsFile, JsTypedArray, JsValue, TypeCounts, TypedArrayKind};

use super::snappy::decompress_firefox_idb_data;
use super::tags::*;

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("non-portable browser object tag 0x{0:08x}")]
    Unclonable(u32),
    #[error("decompression error: {0}")]
    Decompress(String),
    #[error("unexpected EOF at offset {0}")]
    Eof(usize),
    #[error("malformed SpiderMonkey stream: {0}")]
    Invalid(String),
}

pub struct DecodedRecord {
    pub value: JsValue,
    pub stats: TypeCounts,
    pub raw_bytes: Vec<u8>,
}

/// Decompresses and decodes a Firefox IDB record into a `JsValue` AST.
pub fn decode_spidermonkey_blob(compressed: &[u8]) -> Result<DecodedRecord, DecodeError> {
    let raw_bytes = decompress_firefox_idb_data(compressed)
        .map_err(|e| DecodeError::Decompress(e.to_string()))?;
    let mut dec = Decoder::new(&raw_bytes);
    let value = dec.decode()?;
    Ok(DecodedRecord {
        value,
        stats: dec.stats,
        raw_bytes,
    })
}

struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
    all_objs: Vec<JsValue>,
    stats: TypeCounts,
}

impl<'a> Decoder<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            pos: 0,
            all_objs: Vec::new(),
            stats: TypeCounts::default(),
        }
    }

    fn read_pair(&mut self) -> Result<(u32, u32), DecodeError> {
        if self.pos + 8 > self.buf.len() {
            return Err(DecodeError::Eof(self.pos));
        }
        let data = u32::from_le_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        let tag = u32::from_le_bytes(self.buf[self.pos + 4..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok((tag, data))
    }

    fn peek_tag(&self) -> Result<u32, DecodeError> {
        if self.pos + 8 > self.buf.len() {
            return Err(DecodeError::Eof(self.pos));
        }
        Ok(u32::from_le_bytes(self.buf[self.pos + 4..self.pos + 8].try_into().unwrap()))
    }

    fn read_u64(&mut self) -> Result<u64, DecodeError> {
        if self.pos + 8 > self.buf.len() {
            return Err(DecodeError::Eof(self.pos));
        }
        let v = u64::from_le_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok(v)
    }

    fn read_f64(&mut self) -> Result<f64, DecodeError> {
        Ok(f64::from_bits(self.read_u64()?))
    }

    fn read_padded(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        if self.pos + len > self.buf.len() {
            return Err(DecodeError::Eof(self.pos));
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += (len + 7) & !7;
        Ok(slice)
    }

    fn read_string_payload(&mut self, data: u32) -> Result<String, DecodeError> {
        let is_latin1 = (data & 0x8000_0000) != 0;
        let len = (data & 0x7FFF_FFFF) as usize;
        if is_latin1 {
            let bytes = self.read_padded(len)?;
            Ok(bytes.iter().map(|&b| b as char).collect())
        } else {
            let bytes = self.read_padded(len * 2)?;
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Ok(String::from_utf16_lossy(&units))
        }
    }

    fn decode(&mut self) -> Result<JsValue, DecodeError> {
        if self.buf.len() < 8 {
            return Ok(JsValue::Undefined);
        }
        let (tag, _) = self.read_pair()?;
        if tag == SCTAG_HEADER {
            if self.pos + 8 <= self.buf.len() && self.peek_tag()? == SCTAG_TRANSFER_MAP_HEADER {
                let _ = self.read_pair()?;
            }
        } else {
            self.pos -= 8;
        }
        self.read_value()
    }

    fn read_value(&mut self) -> Result<JsValue, DecodeError> {
        let (tag, data) = self.read_pair()?;

        // Tags <= 0xFFF00000 are raw IEEE-754 doubles (including NaN and ±Infinity).
        if tag <= SCTAG_FLOAT_MAX {
            self.stats.doubles += 1;
            let bits = (data as u64) | ((tag as u64) << 32);
            return Ok(JsValue::Double(f64::from_bits(bits)));
        }

        match tag {
            SCTAG_NULL => Ok(JsValue::Null),
            SCTAG_UNDEFINED => Ok(JsValue::Undefined),
            SCTAG_BOOLEAN => {
                self.stats.bools += 1;
                Ok(JsValue::Bool(data != 0))
            }
            SCTAG_INT => {
                self.stats.ints += 1;
                Ok(JsValue::Int32(data as i32))
            }
            SCTAG_STRING => {
                self.stats.strings += 1;
                Ok(JsValue::String(self.read_string_payload(data)?))
            }
            SCTAG_BIGINT | SCTAG_BIGINT_OBJECT => {
                let negative = (data & 0x8000_0000) != 0;
                let limbs = (data & 0x7FFF_FFFF) as usize;
                let raw = self.read_padded(limbs * 8)?.to_vec();
                let val = JsValue::BigInt { negative, le_limbs: raw };
                if tag == SCTAG_BIGINT_OBJECT {
                    self.all_objs.push(val.clone());
                }
                Ok(val)
            }
            SCTAG_DATE_OBJECT => {
                self.stats.dates += 1;
                let val = JsValue::Date(self.read_f64()?);
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_REGEXP_OBJECT => {
                let (stag, sdata) = self.read_pair()?;
                if stag != SCTAG_STRING {
                    return Err(DecodeError::Invalid(format!("RegExp pattern tag 0x{stag:08x}")));
                }
                let pattern = self.read_string_payload(sdata)?;
                let val = JsValue::RegExp { pattern, flags: data };
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_BOOLEAN_OBJECT => {
                self.stats.bools += 1;
                let val = JsValue::Bool(data != 0);
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_NUMBER_OBJECT => {
                self.stats.doubles += 1;
                let val = JsValue::Double(self.read_f64()?);
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_STRING_OBJECT => {
                self.stats.strings += 1;
                let val = JsValue::String(self.read_string_payload(data)?);
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_BACK_REFERENCE_OBJECT => self
                .all_objs
                .get(data as usize)
                .cloned()
                .ok_or_else(|| DecodeError::Invalid(format!("backref {data} out of bounds"))),
            SCTAG_ARRAY_BUFFER_OBJECT_V2 | SCTAG_RESIZABLE_ARRAY_BUFFER => {
                self.stats.binaries += 1;
                let blen = self.read_u64()? as usize;
                if tag == SCTAG_RESIZABLE_ARRAY_BUFFER {
                    let _max_len = self.read_u64()?;
                }
                let val = JsValue::ArrayBuffer(self.read_padded(blen)?.to_vec());
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_ARRAY_BUFFER_OBJECT_OLD => {
                self.stats.binaries += 1;
                let val = JsValue::ArrayBuffer(self.read_padded(data as usize)?.to_vec());
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_TYPED_ARRAY_V2 | SCTAG_DATA_VIEW_OBJECT_V2 => {
                self.stats.binaries += 1;
                let is_dv = tag == SCTAG_DATA_VIEW_OBJECT_V2;
                let kind = if is_dv { TypedArrayKind::DataView } else { scalar_to_typed_array(data) };
                let count_or_len = self.read_u64()?;
                let slot = self.all_objs.len();
                self.all_objs.push(JsValue::Undefined);
                let backing = match self.read_value()? {
                    JsValue::ArrayBuffer(b) => b,
                    other => return Err(DecodeError::Invalid(format!("expected ArrayBuffer, got {other:?}"))),
                };
                let byte_offset = self.read_u64()?;
                let byte_length = if is_dv { count_or_len } else { count_or_len * kind.elem_size() };
                let val = JsValue::TypedArray(JsTypedArray {
                    kind,
                    buffer: backing,
                    byte_offset,
                    byte_length,
                });
                self.all_objs[slot] = val.clone();
                Ok(val)
            }
            SCTAG_TYPED_ARRAY_OBJECT_OLD => {
                self.stats.binaries += 1;
                let kind = scalar_to_typed_array(data);
                let count = self.read_u64()?;
                let blen = (count * kind.elem_size()) as usize;
                let buffer = self.read_padded(blen)?.to_vec();
                let val = JsValue::TypedArray(JsTypedArray {
                    kind,
                    buffer,
                    byte_offset: 0,
                    byte_length: blen as u64,
                });
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_OBJECT_OBJECT => self.read_object(),
            SCTAG_ARRAY_OBJECT => self.read_array(data),
            SCTAG_MAP_OBJECT => self.read_map(),
            SCTAG_SET_OBJECT => self.read_set(),
            SCTAG_DOM_BLOB => {
                self.stats.blobs += 1;
                let size = self.read_u64()?;
                let mime_len = self.read_u64()? as usize;
                let mime_type = String::from_utf8_lossy(self.read_padded(mime_len)?).into_owned();
                let val = JsValue::Blob(JsBlob { file_index: data, size, mime_type });
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_DOM_FILE | SCTAG_DOM_FILE_NO_LASTMOD => {
                self.stats.blobs += 1;
                let size = self.read_u64()?;
                let mime_len = self.read_u64()? as usize;
                let mime_type = String::from_utf8_lossy(self.read_padded(mime_len)?).into_owned();
                let last_modified_ms = if tag == SCTAG_DOM_FILE { self.read_u64()? as i64 } else { 0 };
                let name_len = self.read_u64()? as usize;
                let name = String::from_utf8_lossy(self.read_padded(name_len)?).into_owned();
                let val = JsValue::File(JsFile {
                    file_index: data,
                    size,
                    mime_type,
                    name,
                    last_modified_ms,
                });
                self.all_objs.push(val.clone());
                Ok(val)
            }
            SCTAG_DOM_CRYPTOKEY
            | SCTAG_DOM_RTC_CERTIFICATE
            | SCTAG_DOM_RTC_CERTIFICATE_V2
            | SCTAG_DOM_WASM_MODULE
            | SCTAG_DOM_MUTABLE_FILE => Err(DecodeError::Unclonable(tag)),
            other => Err(DecodeError::Invalid(format!(
                "unsupported tag 0x{other:08x} at pos {}",
                self.pos - 8
            ))),
        }
    }

    fn read_object(&mut self) -> Result<JsValue, DecodeError> {
        self.stats.objects += 1;
        let slot = self.all_objs.len();
        self.all_objs.push(JsValue::Undefined);
        let mut props = Vec::new();
        while self.peek_tag()? != SCTAG_END_OF_KEYS {
            let k = self.read_value()?;
            let v = self.read_value()?;
            props.push((key_to_string(k), v));
        }
        let _ = self.read_pair()?;
        let val = JsValue::Object(props);
        self.all_objs[slot] = val.clone();
        Ok(val)
    }

    fn read_array(&mut self, length: u32) -> Result<JsValue, DecodeError> {
        self.stats.arrays += 1;
        let slot = self.all_objs.len();
        self.all_objs.push(JsValue::Undefined);
        let mut elements = BTreeMap::new();
        let mut props = Vec::new();
        while self.peek_tag()? != SCTAG_END_OF_KEYS {
            let k = self.read_value()?;
            let v = self.read_value()?;
            match &k {
                JsValue::Int32(i) if *i >= 0 && (*i as u32) < length => {
                    elements.insert(*i as u32, v);
                }
                JsValue::String(s) if s.parse::<u32>().ok().is_some_and(|i| i < length) => {
                    elements.insert(s.parse::<u32>().unwrap(), v);
                }
                _ => props.push((key_to_string(k), v)),
            }
        }
        let _ = self.read_pair()?;
        let val = JsValue::Array(JsArray { length, elements, props });
        self.all_objs[slot] = val.clone();
        Ok(val)
    }

    fn read_map(&mut self) -> Result<JsValue, DecodeError> {
        self.stats.maps_sets += 1;
        let slot = self.all_objs.len();
        self.all_objs.push(JsValue::Undefined);
        let mut entries = Vec::new();
        while self.peek_tag()? != SCTAG_END_OF_KEYS {
            let k = self.read_value()?;
            let v = self.read_value()?;
            entries.push((k, v));
        }
        let _ = self.read_pair()?;
        let val = JsValue::Map(entries);
        self.all_objs[slot] = val.clone();
        Ok(val)
    }

    fn read_set(&mut self) -> Result<JsValue, DecodeError> {
        self.stats.maps_sets += 1;
        let slot = self.all_objs.len();
        self.all_objs.push(JsValue::Undefined);
        let mut items = Vec::new();
        while self.peek_tag()? != SCTAG_END_OF_KEYS {
            items.push(self.read_value()?);
        }
        let _ = self.read_pair()?;
        let val = JsValue::Set(items);
        self.all_objs[slot] = val.clone();
        Ok(val)
    }
}

fn key_to_string(k: JsValue) -> String {
    match k {
        JsValue::String(s) => s,
        JsValue::Int32(i) => i.to_string(),
        JsValue::Double(d) if d.fract() == 0.0 && !d.is_nan() => format!("{}", d as i64),
        JsValue::Double(d) => d.to_string(),
        other => format!("{other:?}"),
    }
}
