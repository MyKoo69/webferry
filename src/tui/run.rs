//! Un transfert (ou un test) en cours : lancement en arrière-plan, avancement et bilan.

#[cfg(windows)]
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::pipeline::profiles::{SourceProfile, TargetProfile};
use crate::pipeline::runner::run_pipeline;
use crate::pipeline::state::{PipelineOptions, PipelineSnapshot, Stage};

use super::text;

/// Durée minimale d'affichage de l'écran d'avancement, pour qu'un transfert éclair ne clignote pas.
const MIN_VISIBLE: Duration = Duration::from_millis(600);

/// Ce qu'on peut transférer, dans l'ordre où le moteur le traite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Cookies,
    Prefs,
    Offline,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::Cookies, Part::Prefs, Part::Offline];

    pub fn label(self) -> &'static str {
        match self {
            Part::Cookies => "Connexions aux sites",
            Part::Prefs => "Préférences des sites",
            Part::Offline => "Données hors ligne",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Part::Cookies => "cookie",
            Part::Prefs | Part::Offline => "site",
        }
    }

    /// Quantité présente dans le navigateur de départ.
    pub fn available(self, source: &SourceProfile) -> u64 {
        match self {
            Part::Cookies => source.cookie_count,
            Part::Prefs => source.ls_origins,
            Part::Offline => source.idb_origins,
        }
    }

    /// Part du temps total que prend cette étape, à la louche.
    fn weight(self) -> f64 {
        match self {
            Part::Cookies | Part::Prefs => 1.0,
            Part::Offline => 6.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartState {
    Waiting,
    Working,
    Done,
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    TestPassed,
    Success,
    /// Terminé, mais une partie entière n'a pas pu être copiée.
    Partial,
    Failed,
    Cancelled,
    /// Aucun site ne correspond, ou rien à copier.
    Empty,
    Crashed,
}

/// Tout ce que l'utilisateur a choisi avant de lancer.
#[derive(Debug, Clone)]
pub struct Plan {
    pub source: SourceProfile,
    pub target: TargetProfile,
    pub parts: [bool; 3],
    pub sites: Vec<String>,
    pub dry_run: bool,
}

impl Plan {
    pub fn includes(&self, part: Part) -> bool {
        self.parts[part as usize]
    }

    pub fn chosen(&self) -> impl Iterator<Item = Part> + '_ {
        Part::ALL.into_iter().filter(|p| self.includes(*p))
    }
}

pub struct Run {
    pub plan: Plan,
    pub snap: PipelineSnapshot,
    /// Avancement affiché, qui rejoint l'avancement réel en douceur.
    pub shown: f64,
    pub cancelling: bool,
    pub ended: bool,
    started: Instant,
    crashed: bool,
    failures: [Option<String>; 3],
    completed: [bool; 3],
    /// Cookies périmés laissés de côté.
    pub expired: u64,
    shared: Arc<Mutex<PipelineSnapshot>>,
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Run {
    pub fn start(plan: Plan) -> Self {
        let options = PipelineOptions {
            migrate_cookies: plan.includes(Part::Cookies),
            migrate_localstorage: plan.includes(Part::Prefs),
            migrate_indexeddb: plan.includes(Part::Offline),
            dry_run: plan.dry_run,
            domain_filter: plan.sites.iter().cloned().collect(),
        };
        let mut run = Self::idle(plan);
        let (source, target) = (run.plan.source.clone(), run.plan.target.clone());
        let (cancel, shared) = (Arc::clone(&run.cancel), Arc::clone(&run.shared));
        run.worker = Some(thread::spawn(move || {
            run_pipeline(&source, &target, &options, &cancel, &shared);
        }));
        run
    }

    fn idle(plan: Plan) -> Self {
        Self {
            plan,
            snap: PipelineSnapshot::default(),
            shown: 0.0,
            cancelling: false,
            ended: false,
            started: Instant::now(),
            crashed: false,
            failures: [None, None, None],
            completed: [false; 3],
            expired: 0,
            shared: Arc::new(Mutex::new(PipelineSnapshot::default())),
            cancel: Arc::new(AtomicBool::new(false)),
            worker: None,
        }
    }

    pub fn cancel(&mut self) {
        self.cancelling = true;
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Attend la fin du travail en cours, pour ne jamais couper une écriture au milieu.
    pub fn wait(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    pub fn is_working(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    /// Relit l'état du moteur. À appeler régulièrement tant que `ended` est faux.
    pub fn poll(&mut self) {
        // Vérifié avant de lire l'état : une fois le moteur arrêté, l'état lu est le bon.
        let stopped = !self.is_working();
        self.snap = self
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        self.read_logs();

        self.shown += (self.progress() - self.shown).max(0.0) * 0.4;
        if stopped && self.started.elapsed() >= MIN_VISIBLE {
            let panicked = self.worker.take().is_some_and(|w| w.join().is_err());
            self.crashed = panicked || self.snap.stage.is_busy();
            self.ended = true;
        }
    }

    /// Le moteur ne signale la réussite ou l'échec de chaque partie que dans son journal.
    fn read_logs(&mut self) {
        const NAMES: [(Part, &str); 3] = [
            (Part::Cookies, "Cookies"),
            (Part::Prefs, "localStorage"),
            (Part::Offline, "IndexedDB"),
        ];
        for line in &self.snap.logs {
            for (part, name) in NAMES {
                if let Some(rest) = line.strip_prefix("✖ ").and_then(|l| l.strip_prefix(name)) {
                    let reason = rest.trim_start_matches(" erreur : ");
                    self.failures[part as usize] = Some(reason.to_string());
                } else if line.strip_prefix("✓ ").is_some_and(|l| l.starts_with(name)) {
                    self.completed[part as usize] = true;
                    if part == Part::Cookies {
                        // « ✓ Cookies : 1198 transcodés (42 expirés ignorés) »
                        let expired = line
                            .split_once('(')
                            .and_then(|(_, end)| end.split(' ').next());
                        self.expired = expired.and_then(|n| n.parse().ok()).unwrap_or(0);
                    }
                }
            }
        }
    }

    pub fn copied(&self, part: Part) -> u64 {
        match part {
            Part::Cookies => self.snap.cookies_done,
            Part::Prefs => self.snap.ls_origins_done,
            Part::Offline => self.snap.idb_origins_done,
        }
    }

    fn total(&self, part: Part) -> u64 {
        match part {
            Part::Cookies => self.snap.cookies_total,
            Part::Prefs => self.snap.ls_origins_total,
            Part::Offline => self.snap.idb_origins_total,
        }
    }

    pub fn state(&self, part: Part) -> PartState {
        let i = part as usize;
        if let Some(raw) = &self.failures[i] {
            return PartState::Failed(text::explain_error(
                raw,
                text::target_name(&self.plan.target),
            ));
        }
        let cancelled = self.snap.stage == Stage::Cancelled;
        let cut_short = cancelled && part == Part::Offline && self.copied(part) < self.total(part);
        if self.completed[i] && !cut_short {
            return PartState::Done;
        }
        if cancelled || self.crashed {
            return PartState::Stopped;
        }
        let current = match self.snap.stage {
            Stage::Cookies => 0,
            Stage::LocalStorage => 1,
            Stage::IndexedDb => 2,
            Stage::Done => 3,
            Stage::Idle | Stage::Cancelled => return PartState::Waiting,
        };
        match i.cmp(&current) {
            std::cmp::Ordering::Less => PartState::Done,
            std::cmp::Ordering::Equal => PartState::Working,
            std::cmp::Ordering::Greater => PartState::Waiting,
        }
    }

    /// Avancement réel, entre 0 et 1.
    pub fn progress(&self) -> f64 {
        let (mut done, mut all) = (0.0, 0.0);
        for part in self.plan.chosen() {
            all += part.weight();
            done += part.weight()
                * match self.state(part) {
                    PartState::Done | PartState::Failed(_) => 1.0,
                    PartState::Waiting => 0.0,
                    PartState::Working | PartState::Stopped => {
                        self.copied(part) as f64 / self.total(part).max(1) as f64
                    }
                };
        }
        if all == 0.0 {
            0.0
        } else {
            (done / all).clamp(0.0, 1.0)
        }
    }

    pub fn outcome(&self) -> Outcome {
        let failed = |p: Part| self.failures[p as usize].is_some();
        let copied = self.snap.cookies_done + self.snap.ls_keys_done + self.snap.idb_records_done;
        if self.crashed {
            Outcome::Crashed
        } else if self.snap.stage == Stage::Cancelled {
            Outcome::Cancelled
        } else if self.plan.chosen().all(failed) {
            Outcome::Failed
        } else if self.plan.chosen().any(failed) {
            Outcome::Partial
        } else if copied == 0 {
            Outcome::Empty
        } else if self.plan.dry_run {
            Outcome::TestPassed
        } else {
            Outcome::Success
        }
    }
}

/// Un navigateur ouvert garde un fichier verrouillé dans son dossier.
#[cfg(windows)]
fn is_held(lock_file: &Path, write: bool) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    OpenOptions::new()
        .read(!write)
        .write(write)
        .open(lock_file)
        .is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION))
}

#[cfg(unix)]
fn unix_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    if Path::new(&format!("/proc/{pid}")).exists() {
        return true;
    }
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(unix)]
fn unix_symlink_lock_alive(link: &Path, sep: &str) -> bool {
    let Ok(target) = std::fs::read_link(link) else {
        return false;
    };
    let s = target.to_string_lossy();
    s.rsplit_once(sep)
        .and_then(|(_, pid_str)| pid_str.parse::<u32>().ok())
        .is_some_and(unix_pid_alive)
}

pub fn target_is_open(target: &TargetProfile) -> bool {
    if target.is_sandbox {
        return false;
    }
    #[cfg(windows)]
    {
        is_held(&target.user_data_dir.join("lockfile"), true)
    }
    #[cfg(unix)]
    {
        unix_symlink_lock_alive(&target.user_data_dir.join("SingletonLock"), "-")
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

pub fn source_is_open(source: &SourceProfile) -> bool {
    #[cfg(windows)]
    {
        is_held(&source.path.join("parent.lock"), false)
    }
    #[cfg(unix)]
    {
        unix_symlink_lock_alive(&source.path.join("lock"), ":+")
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    pub fn source() -> SourceProfile {
        SourceProfile {
            browser: "Firefox".into(),
            name: "ab12cd34.default-release".into(),
            path: PathBuf::from("Z:/introuvable/firefox"),
            version: "146.0".into(),
            cookie_count: 1240,
            ls_origins: 86,
            idb_origins: 34,
        }
    }

    pub fn target(sandbox: bool) -> TargetProfile {
        TargetProfile {
            browser: if sandbox {
                "Sandbox (Helium Test)"
            } else {
                "Helium"
            }
            .into(),
            profile_name: "Default".into(),
            user_data_dir: PathBuf::from("Z:/introuvable/helium"),
            is_sandbox: sandbox,
        }
    }

    pub fn plan(dry_run: bool) -> Plan {
        Plan {
            source: source(),
            target: target(false),
            parts: [true; 3],
            sites: Vec::new(),
            dry_run,
        }
    }

    /// Un transfert figé dans l'état voulu, sans moteur derrière.
    pub fn frozen(plan: Plan, snap: PipelineSnapshot) -> Run {
        let mut run = Run::idle(plan);
        run.snap = snap;
        run.read_logs();
        run.shown = run.progress();
        run
    }

    pub fn snapshot(stage: Stage, logs: &[&str]) -> PipelineSnapshot {
        PipelineSnapshot {
            stage,
            cookies_total: 1240,
            ls_origins_total: 86,
            idb_origins_total: 34,
            logs: logs.iter().map(|l| l.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_failed_part_is_never_reported_as_success() {
        let mut snap = snapshot(
            Stage::Done,
            &[
                "✖ Cookies erreur : database is locked",
                "✓ localStorage : 9 clés",
                "✓ IndexedDB : 3 bases",
            ],
        );
        snap.ls_keys_done = 9;
        let run = frozen(plan(false), snap);
        assert_eq!(run.outcome(), Outcome::Partial);
        assert_eq!(
            run.state(Part::Cookies),
            PartState::Failed("Helium est ouvert. Ferme-le, puis réessaie.".into())
        );
        assert_eq!(run.state(Part::Prefs), PartState::Done);
    }

    #[test]
    fn outcomes_cover_the_other_endings() {
        let mut snap = snapshot(Stage::Done, &[]);
        assert_eq!(frozen(plan(false), snap.clone()).outcome(), Outcome::Empty);
        snap.cookies_done = 10;
        assert_eq!(
            frozen(plan(false), snap.clone()).outcome(),
            Outcome::Success
        );
        assert_eq!(
            frozen(plan(true), snap.clone()).outcome(),
            Outcome::TestPassed
        );
        snap.stage = Stage::Cancelled;
        assert_eq!(frozen(plan(false), snap).outcome(), Outcome::Cancelled);

        let mut only_cookies = plan(false);
        only_cookies.parts = [true, false, false];
        let snap = snapshot(Stage::Done, &["✖ Cookies erreur : boum"]);
        assert_eq!(frozen(only_cookies, snap).outcome(), Outcome::Failed);
    }

    #[test]
    fn cancelling_midway_marks_unfinished_parts_as_stopped() {
        let mut snap = snapshot(
            Stage::Cancelled,
            &[
                "✓ Cookies : 1 200",
                "✓ localStorage : 9 clés",
                "✓ IndexedDB : 3 bases",
            ],
        );
        snap.idb_origins_done = 5;
        let run = frozen(plan(false), snap);
        assert_eq!(run.state(Part::Cookies), PartState::Done);
        assert_eq!(run.state(Part::Offline), PartState::Stopped);
    }

    #[test]
    fn expired_cookies_are_counted() {
        let snap = snapshot(
            Stage::Done,
            &["✓ Cookies : 1198 transcodés (42 expirés ignorés)"],
        );
        assert_eq!(frozen(plan(false), snap).expired, 42);
    }

    #[test]
    fn progress_ignores_parts_that_were_not_chosen() {
        let mut p = plan(false);
        p.parts = [false, false, true];
        let mut snap = snapshot(Stage::IndexedDb, &[]);
        snap.idb_origins_done = 17;
        assert!((frozen(p, snap).progress() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_locked_file_means_the_browser_is_open() {
        let dir = std::env::temp_dir().join(format!("g2b-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = target(false);
        t.user_data_dir = dir.clone();
        assert!(!target_is_open(&t), "pas de fichier : fermé");

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .share_mode(1)
                .open(dir.join("lockfile"))
                .unwrap();
            assert!(target_is_open(&t), "fichier tenu : ouvert");
            drop(lock);
            assert!(
                !target_is_open(&t),
                "fichier oublié après un plantage : fermé"
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("SingletonLock");
            symlink(format!("localhost-{}", std::process::id()), &link).unwrap();
            assert!(target_is_open(&t), "SingletonLock vivant : ouvert");
            std::fs::remove_file(&link).unwrap();
            symlink("localhost-999999999", &link).unwrap();
            assert!(!target_is_open(&t), "SingletonLock orphelin : fermé");
        }

        std::fs::remove_dir_all(dir).unwrap();
    }
}
