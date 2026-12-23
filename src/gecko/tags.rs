//! SpiderMonkey `JS_STRUCTURED_CLONE` and Gecko DOM tag constants.

use crate::ast::value::TypedArrayKind;

pub const SCTAG_FLOAT_MAX: u32 = 0xFFF0_0000;
pub const SCTAG_HEADER: u32 = 0xFFF1_0000;
pub const SCTAG_TRANSFER_MAP_HEADER: u32 = 0xFFF2_0000;

pub const SCTAG_NULL: u32 = 0xFFFF_0000;
pub const SCTAG_UNDEFINED: u32 = 0xFFFF_0001;
pub const SCTAG_BOOLEAN: u32 = 0xFFFF_0002;
pub const SCTAG_INT: u32 = 0xFFFF_0003;
pub const SCTAG_STRING: u32 = 0xFFFF_0004;
pub const SCTAG_DATE_OBJECT: u32 = 0xFFFF_0005;
pub const SCTAG_REGEXP_OBJECT: u32 = 0xFFFF_0006;
pub const SCTAG_ARRAY_OBJECT: u32 = 0xFFFF_0007;
pub const SCTAG_OBJECT_OBJECT: u32 = 0xFFFF_0008;
pub const SCTAG_ARRAY_BUFFER_OBJECT_OLD: u32 = 0xFFFF_0009;
pub const SCTAG_BOOLEAN_OBJECT: u32 = 0xFFFF_000A;
pub const SCTAG_NUMBER_OBJECT: u32 = 0xFFFF_000B;
pub const SCTAG_STRING_OBJECT: u32 = 0xFFFF_000C;
pub const SCTAG_BACK_REFERENCE_OBJECT: u32 = 0xFFFF_000D;
pub const SCTAG_TYPED_ARRAY_OBJECT_OLD: u32 = 0xFFFF_000E;
pub const SCTAG_MAP_OBJECT: u32 = 0xFFFF_0011;
pub const SCTAG_SET_OBJECT: u32 = 0xFFFF_0012;
pub const SCTAG_END_OF_KEYS: u32 = 0xFFFF_0013;
pub const SCTAG_BIGINT: u32 = 0xFFFF_001D;
pub const SCTAG_BIGINT_OBJECT: u32 = 0xFFFF_001E;
pub const SCTAG_ARRAY_BUFFER_OBJECT_V2: u32 = 0xFFFF_001F;
pub const SCTAG_TYPED_ARRAY_V2: u32 = 0xFFFF_0020;
pub const SCTAG_DATA_VIEW_OBJECT_V2: u32 = 0xFFFF_0021;
pub const SCTAG_RESIZABLE_ARRAY_BUFFER: u32 = 0xFFFF_0023;

// Gecko DOM tags (dom/base/StructuredCloneTags.h)
pub const SCTAG_DOM_BLOB: u32 = 0xFFFF_8001;
pub const SCTAG_DOM_FILE_NO_LASTMOD: u32 = 0xFFFF_8002;
pub const SCTAG_DOM_MUTABLE_FILE: u32 = 0xFFFF_8004;
pub const SCTAG_DOM_FILE: u32 = 0xFFFF_8005;
pub const SCTAG_DOM_WASM_MODULE: u32 = 0xFFFF_8007;
pub const SCTAG_DOM_CRYPTOKEY: u32 = 0xFFFF_8009;
pub const SCTAG_DOM_RTC_CERTIFICATE: u32 = 0xFFFF_800A;
pub const SCTAG_DOM_RTC_CERTIFICATE_V2: u32 = 0xFFFF_800F;

/// Maps SpiderMonkey `js::Scalar::Type` enum integers to `TypedArrayKind`.
pub fn scalar_to_typed_array(scalar: u32) -> TypedArrayKind {
    match scalar {
        0 => TypedArrayKind::Int8,
        1 => TypedArrayKind::Uint8,
        2 => TypedArrayKind::Int16,
        3 => TypedArrayKind::Uint16,
        4 => TypedArrayKind::Int32,
        5 => TypedArrayKind::Uint32,
        6 => TypedArrayKind::Float32,
        7 => TypedArrayKind::Float64,
        8 => TypedArrayKind::Uint8Clamped,
        9 => TypedArrayKind::BigInt64,
        10 => TypedArrayKind::BigUint64,
        11 => TypedArrayKind::Float16,
        _ => TypedArrayKind::Uint8,
    }
}
