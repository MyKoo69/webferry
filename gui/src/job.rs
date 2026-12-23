//! One transfer (or dry run), part by part, so that a failing part never hides the others.

use std::collections::HashSet;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};
use webferry::pipeline::site_filter::matches_site;
use webferry::pipeline::universal::{
    BrowserEndpoint, EngineKind, UniversalOptions, UniversalReport, run_watched_migration,
};
use webferry::pipeline::watch::Watch;
use webferry::storage::cookie_record::CookieRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Cookies,
    Prefs,
    Offline,
}

pub enum Source {
    Browser(BrowserEndpoint),
    /// Cookies read from a file exported by another tool.
    File(Vec<CookieRecord>),
}

pub struct Job {
    pub source: Source,
    pub target: BrowserEndpoint,
    pub parts: Vec<Part>,
    /// Empty means every site.
    pub sites: HashSet<String>,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    TargetOpen,
    SourceOpen,
    DiskFull,
    Denied,
    UnknownFormat,
    Unexpected,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PartState {
    Working { done: u64, total: u64 },
    Done { count: u64, failed: u64, locked: u64 },
    Failed { problem: Problem, detail: String },
    Stopped,
}

impl Job {
    /// Runs every part in order. Returns `false` when it was cancelled before the end.
    pub fn run(&self, cancel: &AtomicBool, report: &(dyn Fn(Part, PartState) + Sync)) -> bool {
        let watch = Watch { cancel: Some(cancel), on_progress: None };
        for &part in &self.parts {
            if watch.is_cancelled() {
                report(part, PartState::Stopped);
                continue;
            }
            report(part, PartState::Working { done: 0, total: 0 });
            let progress = |done, total| report(part, PartState::Working { done, total });
            let watch = Watch { cancel: Some(cancel), on_progress: Some(&progress) };
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| self.run_part(part, &watch)));
            report(part, match outcome {
                Ok(Ok(_)) if part == Part::Offline && watch.is_cancelled() => PartState::Stopped,
                Ok(Ok(done)) => done,
                Ok(Err((problem, detail))) => PartState::Failed { problem, detail },
                Err(_) => PartState::Failed { problem: Problem::Unexpected, detail: "panic".into() },
            });
        }
        !watch.is_cancelled()
    }

    fn run_part(&self, part: Part, watch: &Watch) -> Result<PartState, (Problem, String)> {
        // The browser may have been started since the previous part.
        if !self.dry_run && self.target.is_open() {
            return Err((Problem::TargetOpen, String::new()));
        }
        let options = UniversalOptions {
            cookies: part == Part::Cookies,
            localstorage: part == Part::Prefs,
            indexeddb: part == Part::Offline,
            dry_run: self.dry_run,
            domain_filter: self.sites.clone(),
        };
        let result = match &self.source {
            Source::Browser(from) => run_watched_migration(from, &self.target, &options, None, watch),
            Source::File(cookies) => {
                let chosen: Vec<CookieRecord> = cookies
                    .iter()
                    .filter(|c| self.sites.is_empty() || matches_site(&c.domain, &self.sites))
                    .cloned()
                    .collect();
                run_watched_migration(&self.file_endpoint(), &self.target, &options, Some(&chosen), watch)
            }
        };
        result
            .map(|report| summarize(part, &report))
            .map_err(|error| (self.explain(&error), format!("{error:#}")))
    }

    /// The engine expects a browser on the other side; with a file, only its engine kind matters.
    fn file_endpoint(&self) -> BrowserEndpoint {
        let engine = match self.target.engine {
            EngineKind::Gecko => EngineKind::Chromium,
            EngineKind::Chromium => EngineKind::Gecko,
        };
        BrowserEndpoint { engine, ..self.target.clone() }
    }

    fn explain(&self, error: &anyhow::Error) -> Problem {
        if !self.dry_run && self.target.is_open() {
            return Problem::TargetOpen;
        }
        if matches!(&self.source, Source::Browser(from) if from.is_open()) {
            return Problem::SourceOpen;
        }
        let text = format!("{error:#}").to_lowercase();
        let has = |needles: &[&str]| needles.iter().any(|n| text.contains(n));
        if has(&["os error 112", "os error 28", "disk is full", "disk full"]) {
            Problem::DiskFull
        } else if has(&["os error 5)", "os error 13", "denied", "readonly", "read-only"]) {
            Problem::Denied
        } else if has(&["no column", "no such table", "malformed", "not a database"]) {
            Problem::UnknownFormat
        } else {
            Problem::Unexpected
        }
    }
}

fn summarize(part: Part, report: &UniversalReport) -> PartState {
    let (count, failed, locked) = match part {
        Part::Cookies => (report.cookies_written, 0, report.cookies_skipped_v20),
        Part::Prefs => (report.ls_origins, report.ls_failed, 0),
        Part::Offline => (report.idb_origins, report.idb_failed, 0),
    };
    PartState::Done { count, failed, locked }
}
