//! Pure-Rust binary storage engines (varints, LevelDB, cross-platform cookies, Gecko & Chromium R/W).

pub mod chromium_cookies_read;
pub mod chromium_copy;
pub mod cookie_crypto;
pub mod cookie_file;
pub mod cookie_record;
pub mod cookies;
pub mod ff_idb_schema;
pub mod gecko_write;
pub mod indexeddb;
pub mod leveldb_log;
pub mod leveldb_read;
pub mod leveldb_write;
pub mod localstorage;
pub mod varint;
