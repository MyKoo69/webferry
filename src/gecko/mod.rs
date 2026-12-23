//! Gecko / Firefox binary format decoders and encoders (origins, Snappy, IDB keys, SpiderMonkey StructuredClone, metadata).

pub mod idb_key;
pub mod idb_key_encode;
pub mod metadata;
pub mod origin;
pub mod sc_encode;
pub mod snappy;
pub mod structured_clone;
pub mod tags;

pub use idb_key::decode_firefox_idb_key;
pub use idb_key_encode::encode_firefox_idb_key;
pub use metadata::{encode_ls_usage, encode_metadata_v2, firefox_idb_file_stem, origin_to_ff_folder};
pub use origin::folder_to_origin;
pub use sc_encode::encode_spidermonkey_blob;
pub use structured_clone::{DecodeError, decode_spidermonkey_blob};
