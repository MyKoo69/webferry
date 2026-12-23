//! Blink v21 and V8 v16 `SerializedScriptValue` wire tag constants.

use crate::ast::value::TypedArrayKind;

pub const BLINK_VERSION_TAG: u8 = 0xFF;
pub const BLINK_FORMAT_VERSION: u8 = 21;
pub const BLINK_TRAILER_OFFSET_TAG: u8 = 0xFE;
pub const BLINK_TRAILER_REQUIRES_INTERFACES_TAG: u8 = 0xA0;

pub const BLINK_BLOB_INDEX_TAG: u8 = b'i';
pub const BLINK_FILE_INDEX_TAG: u8 = b'e';

pub const V8_VERSION_TAG: u8 = 0xFF;
pub const V8_FORMAT_VERSION: u8 = 16;

pub const TAG_UNDEFINED: u8 = b'_';
pub const TAG_NULL: u8 = b'0';
pub const TAG_TRUE: u8 = b'T';
pub const TAG_FALSE: u8 = b'F';
pub const TAG_INT32: u8 = b'I';
pub const TAG_DOUBLE: u8 = b'N';
pub const TAG_BIGINT: u8 = b'Z';
pub const TAG_ONE_BYTE_STRING: u8 = b'"';
pub const TAG_TWO_BYTE_STRING: u8 = b'c';
pub const TAG_DATE: u8 = b'D';
pub const TAG_REGEXP: u8 = b'R';
pub const TAG_ARRAY_BUFFER: u8 = b'B';
pub const TAG_ARRAY_BUFFER_VIEW: u8 = b'V';
pub const TAG_BEGIN_JS_OBJECT: u8 = b'o';
pub const TAG_END_JS_OBJECT: u8 = b'{';
pub const TAG_BEGIN_DENSE_ARRAY: u8 = b'A';
pub const TAG_END_DENSE_ARRAY: u8 = b'$';
pub const TAG_BEGIN_SPARSE_ARRAY: u8 = b'a';
pub const TAG_END_SPARSE_ARRAY: u8 = b'@';
pub const TAG_THE_HOLE: u8 = b'-';
pub const TAG_BEGIN_JS_MAP: u8 = b';';
pub const TAG_END_JS_MAP: u8 = b':';
pub const TAG_BEGIN_JS_SET: u8 = b'\'';
pub const TAG_END_JS_SET: u8 = b',';
pub const TAG_HOST_OBJECT: u8 = b'\\';

pub fn typed_array_view_tag(kind: TypedArrayKind) -> u8 {
    match kind {
        TypedArrayKind::Int8 => b'b',
        TypedArrayKind::Uint8 => b'B',
        TypedArrayKind::Uint8Clamped => b'C',
        TypedArrayKind::Int16 => b'w',
        TypedArrayKind::Uint16 => b'W',
        TypedArrayKind::Int32 => b'd',
        TypedArrayKind::Uint32 => b'D',
        TypedArrayKind::Float32 => b'f',
        TypedArrayKind::Float64 => b'F',
        TypedArrayKind::BigInt64 => b'q',
        TypedArrayKind::BigUint64 => b'Q',
        TypedArrayKind::Float16 => b'h',
        TypedArrayKind::DataView => b'?',
    }
}
