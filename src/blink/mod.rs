//! Blink v21 / V8 v16 binary encoders & decoders and Chromium IndexedDB codecs.

pub mod idb_coding;
pub mod idb_decode;
pub mod ssv;
pub mod ssv_decode;
pub mod tags;

pub use idb_coding::{
    CHROMIUM_IDB_DATA_VERSION, CHROMIUM_IDB_SCHEMA_VERSION, CHROMIUM_MIN_INDEX_ID,
    encode_blob_entry, encode_idb_key, encode_idb_key_path, encode_key_prefix, encode_str16_be,
    encode_str16_with_len, origin_to_chromium_id,
};
pub use idb_decode::{
    DecodedBlobEntry, chromium_idb_dir_to_origin, decode_blob_entries, decode_idb_key,
    decode_idb_key_path, decode_key_prefix, decode_minimal_int, decode_str16_be,
    decode_str16_with_len, unwrap_chromium_idb_value,
};
pub use ssv::{EncodedBlobRef, encode_v8_blink_ssv};
pub use ssv_decode::decode_v8_blink_ssv;
