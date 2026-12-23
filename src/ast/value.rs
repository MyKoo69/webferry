//! Engine-neutral JavaScript value AST bridged from SpiderMonkey to Blink/V8.

use std::collections::BTreeMap;

/// Typed JavaScript array supporting both dense and sparse layouts plus extra properties.
#[derive(Debug, Clone)]
pub struct JsArray {
    pub length: u32,
    pub elements: BTreeMap<u32, JsValue>,
    pub props: Vec<(String, JsValue)>,
}

/// JavaScript TypedArray or DataView referencing a backing ArrayBuffer.
#[derive(Debug, Clone)]
pub struct JsTypedArray {
    pub kind: TypedArrayKind,
    pub buffer: Vec<u8>,
    pub byte_offset: u64,
    pub byte_length: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedArrayKind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
    Float16,
    DataView,
}

impl TypedArrayKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8Array",
            Self::Uint8 => "Uint8Array",
            Self::Uint8Clamped => "Uint8ClampedArray",
            Self::Int16 => "Int16Array",
            Self::Uint16 => "Uint16Array",
            Self::Int32 => "Int32Array",
            Self::Uint32 => "Uint32Array",
            Self::Float32 => "Float32Array",
            Self::Float64 => "Float64Array",
            Self::BigInt64 => "BigInt64Array",
            Self::BigUint64 => "BigUint64Array",
            Self::Float16 => "Float16Array",
            Self::DataView => "DataView",
        }
    }

    pub fn elem_size(self) -> u64 {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped | Self::DataView => 1,
            Self::Int16 | Self::Uint16 | Self::Float16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 | Self::BigInt64 | Self::BigUint64 => 8,
        }
    }
}

/// External Blob metadata referencing a file index in Firefox's `file_ids` column.
#[derive(Debug, Clone)]
pub struct JsBlob {
    pub file_index: u32,
    pub size: u64,
    pub mime_type: String,
}

/// External File metadata referencing a file index in Firefox's `file_ids` column.
#[derive(Debug, Clone)]
pub struct JsFile {
    pub file_index: u32,
    pub size: u64,
    pub mime_type: String,
    pub name: String,
    pub last_modified_ms: i64,
}

/// Engine-neutral JavaScript value decoded from SpiderMonkey StructuredClone.
#[derive(Debug, Clone)]
pub enum JsValue {
    Null,
    Undefined,
    Bool(bool),
    Int32(i32),
    Double(f64),
    BigInt { negative: bool, le_limbs: Vec<u8> },
    String(String),
    Date(f64),
    RegExp { pattern: String, flags: u32 },
    ArrayBuffer(Vec<u8>),
    TypedArray(JsTypedArray),
    Array(JsArray),
    Object(Vec<(String, JsValue)>),
    Map(Vec<(JsValue, JsValue)>),
    Set(Vec<JsValue>),
    Blob(JsBlob),
    File(JsFile),
}

/// Aggregated counters of decoded JS value kinds for live TUI telemetry.
#[derive(Debug, Default, Clone, Copy)]
pub struct TypeCounts {
    pub objects: u64,
    pub strings: u64,
    pub arrays: u64,
    pub ints: u64,
    pub doubles: u64,
    pub bools: u64,
    pub binaries: u64,
    pub blobs: u64,
    pub dates: u64,
    pub maps_sets: u64,
}

impl TypeCounts {
    pub fn merge(&mut self, other: &TypeCounts) {
        self.objects += other.objects;
        self.strings += other.strings;
        self.arrays += other.arrays;
        self.ints += other.ints;
        self.doubles += other.doubles;
        self.bools += other.bools;
        self.binaries += other.binaries;
        self.blobs += other.blobs;
        self.dates += other.dates;
        self.maps_sets += other.maps_sets;
    }
}
