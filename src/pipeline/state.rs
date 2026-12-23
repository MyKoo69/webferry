//! Shared configuration and live telemetry snapshot structs for the transcoding pipeline.

use std::collections::HashSet;

use crate::ast::TypeCounts;

#[derive(Debug, Clone)]
pub struct PipelineOptions {
    pub migrate_cookies: bool,
    pub migrate_localstorage: bool,
    pub migrate_indexeddb: bool,
    pub dry_run: bool,
    pub domain_filter: HashSet<String>,
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self {
            migrate_cookies: true,
            migrate_localstorage: true,
            migrate_indexeddb: true,
            dry_run: false,
            domain_filter: HashSet::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Cookies,
    LocalStorage,
    IndexedDb,
    Done,
    Cancelled,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Cookies => "COOKIES",
            Self::LocalStorage => "LOCALSTORAGE",
            Self::IndexedDb => "INDEXEDDB",
            Self::Done => "DONE",
            Self::Cancelled => "CANCELLED",
        }
    }

    pub fn is_busy(self) -> bool {
        matches!(self, Self::Cookies | Self::LocalStorage | Self::IndexedDb)
    }
}

#[derive(Debug, Clone)]
pub struct PipelineSnapshot {
    pub stage: Stage,
    pub elapsed_sec: f64,
    pub cookies_done: u64,
    pub cookies_total: u64,
    pub ls_origins_done: u64,
    pub ls_origins_total: u64,
    pub ls_keys_done: u64,
    pub idb_origins_done: u64,
    pub idb_origins_total: u64,
    pub idb_dbs_done: u64,
    pub idb_records_done: u64,
    pub idb_unclonable: u64,
    pub idb_failed: u64,
    pub idb_blobs_copied: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub current_origin: String,
    pub current_db: String,
    pub current_ff_hex: Vec<u8>,
    pub current_v8_hex: Vec<u8>,
    pub type_counts: TypeCounts,
    pub logs: Vec<String>,
}

impl Default for PipelineSnapshot {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            elapsed_sec: 0.0,
            cookies_done: 0,
            cookies_total: 0,
            ls_origins_done: 0,
            ls_origins_total: 0,
            ls_keys_done: 0,
            idb_origins_done: 0,
            idb_origins_total: 0,
            idb_dbs_done: 0,
            idb_records_done: 0,
            idb_unclonable: 0,
            idb_failed: 0,
            idb_blobs_copied: 0,
            bytes_in: 0,
            bytes_out: 0,
            current_origin: String::new(),
            current_db: String::new(),
            current_ff_hex: Vec::new(),
            current_v8_hex: Vec::new(),
            type_counts: TypeCounts::default(),
            logs: Vec::new(),
        }
    }
}

impl PipelineSnapshot {
    pub fn push_log(&mut self, msg: String) {
        self.logs.push(msg);
        if self.logs.len() > 200 {
            self.logs.drain(0..50);
        }
    }
}
