//! Lets a caller follow a migration site by site and stop it between two sites.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Clone, Copy, Default)]
pub struct Watch<'a> {
    pub cancel: Option<&'a AtomicBool>,
    /// Called with the number of sites done and the total, possibly from several threads.
    pub on_progress: Option<&'a (dyn Fn(u64, u64) + Sync)>,
}

impl<'a> Watch<'a> {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }

    pub fn sites(&self, total: usize) -> SiteCounter<'a> {
        SiteCounter { watch: *self, total: total as u64, done: AtomicU64::new(0) }
    }
}

pub struct SiteCounter<'a> {
    watch: Watch<'a>,
    total: u64,
    done: AtomicU64,
}

impl SiteCounter<'_> {
    /// Runs `work` for one site, or skips it once the migration is cancelled.
    pub fn run<T>(&self, work: impl FnOnce() -> T) -> Option<T> {
        if self.watch.is_cancelled() {
            return None;
        }
        let result = work();
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(report) = self.watch.on_progress {
            report(done, self.total);
        }
        Some(result)
    }
}
