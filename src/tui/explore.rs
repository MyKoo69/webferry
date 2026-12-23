//! État de l'écran « Explorer mes données » : sites, éléments, contenu.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crate::pipeline::xray::{XRayOrigin, XRayRecord, list_xray_origins, load_xray_records};

use super::text;

/// Nombre maximal d'éléments lus par site.
pub const ITEM_LIMIT: usize = 40;
/// Délai avant de lire un site, pour ne pas tout charger quand on fait défiler la liste.
const LOAD_DELAY: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Sites,
    Items,
    Content,
}

pub struct Explore {
    pub sites: Vec<XRayOrigin>,
    /// Positions dans `sites` des sites qui correspondent à la recherche.
    pub matches: Vec<usize>,
    pub query: String,
    pub searching: bool,
    pub site: usize,
    pub items: Vec<XRayRecord>,
    pub item: usize,
    pub scroll: u16,
    pub column: Column,
    pub show_bytes: bool,
    pub loading: bool,
    profile: Option<PathBuf>,
    load_at: Option<Instant>,
    incoming: Option<Receiver<Vec<XRayRecord>>>,
}

impl Explore {
    pub fn new() -> Self {
        Self {
            sites: Vec::new(),
            matches: Vec::new(),
            query: String::new(),
            searching: false,
            site: 0,
            items: Vec::new(),
            item: 0,
            scroll: 0,
            column: Column::Sites,
            show_bytes: false,
            loading: false,
            profile: None,
            load_at: None,
            incoming: None,
        }
    }

    /// Ouvre un profil ; ne relit rien si c'est déjà celui qui est affiché.
    pub fn open(&mut self, profile: Option<PathBuf>) {
        if self.profile == profile && profile.is_some() {
            return;
        }
        let sites = profile
            .as_deref()
            .map(list_xray_origins)
            .unwrap_or_default();
        *self = Self::new();
        self.profile = profile;
        self.show_sites(sites);
    }

    fn show_sites(&mut self, sites: Vec<XRayOrigin>) {
        self.sites = sites;
        self.filter();
    }

    pub fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.matches = (0..self.sites.len())
            .filter(|&i| self.sites[i].origin.to_lowercase().contains(&query))
            .collect();
        self.select_site(0);
    }

    pub fn current_site(&self) -> Option<&XRayOrigin> {
        self.matches.get(self.site).map(|&i| &self.sites[i])
    }

    pub fn current_item(&self) -> Option<&XRayRecord> {
        self.items.get(self.item)
    }

    pub fn select_site(&mut self, index: usize) {
        self.site = index.min(self.matches.len().saturating_sub(1));
        self.items.clear();
        self.select_item(0);
        self.incoming = None;
        self.loading = self.current_site().is_some();
        self.load_at = self.loading.then(|| Instant::now() + LOAD_DELAY);
    }

    pub fn select_item(&mut self, index: usize) {
        self.item = index.min(self.items.len().saturating_sub(1));
        self.scroll = 0;
    }

    pub fn move_by(&mut self, delta: isize) {
        let step = |index: usize, len: usize| {
            index
                .saturating_add_signed(delta)
                .min(len.saturating_sub(1))
        };
        match self.column {
            Column::Sites => {
                let next = step(self.site, self.matches.len());
                if next != self.site {
                    self.select_site(next);
                }
            }
            Column::Items => self.select_item(step(self.item, self.items.len())),
            Column::Content => {
                let delta = delta.clamp(-1000, 1000) as i16;
                self.scroll = self.scroll.saturating_add_signed(delta);
            }
        }
    }

    pub fn step_column(&mut self, forward: bool) {
        self.column = match (self.column, forward) {
            (Column::Sites, true) if !self.items.is_empty() => Column::Items,
            (Column::Items, true) => Column::Content,
            (Column::Content, false) => Column::Items,
            (Column::Items, false) => Column::Sites,
            (column, _) => column,
        };
    }

    /// Lit le site sélectionné en arrière-plan.
    pub fn tick(&mut self) {
        if self.load_at.is_some_and(|at| Instant::now() >= at) {
            self.load_at = None;
            if let Some(site) = self.current_site().cloned() {
                let (tx, rx) = mpsc::channel();
                self.incoming = Some(rx);
                thread::spawn(move || {
                    // L'envoi échoue si un autre site a été choisi entre-temps : c'est voulu.
                    let _ = tx.send(load_xray_records(&site.origin, &site.idb_dir, ITEM_LIMIT));
                });
            }
        }
        match self.incoming.as_ref().map(Receiver::try_recv) {
            Some(Ok(items)) => {
                self.items = items;
                self.loading = false;
                self.incoming = None;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.loading = false;
                self.incoming = None;
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    pub fn title(&self) -> String {
        match self.current_site() {
            Some(site) => text::site_name(&site.origin).to_string(),
            None => String::new(),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ast::{IdbKey, JsValue};

    pub fn sample() -> Explore {
        let site = |name: &str| XRayOrigin {
            origin: format!("https://{name}"),
            idb_dir: PathBuf::from("Z:/introuvable"),
            db_count: 1,
        };
        let item = |key: &str, value: Option<JsValue>, error: Option<&str>| XRayRecord {
            origin: "https://notes.exemple.fr".into(),
            db_name: "notes".into(),
            store_name: "brouillons".into(),
            ff_key_bytes: vec![0x30, 0x62],
            cr_key_bytes: vec![0x01, 0x01, 0x00, 0x61],
            decoded_key: Some(IdbKey::String(key.into())),
            ff_raw_bytes: (0..96).collect(),
            v8_bytes: (32..160).collect(),
            ast_value: value,
            error: error.map(str::to_string),
        };
        let value = JsValue::Object(vec![
            ("titre".into(), JsValue::String("Liste de courses pour samedi".into())),
            ("épinglé".into(), JsValue::Bool(true)),
            ("mots".into(), JsValue::Int32(248)),
            ("modifié".into(), JsValue::Date(1_766_491_500_000.0)),
            (
                "texte".into(),
                JsValue::String(
                    "Penser au pain, aux citrons et au café. Passer aussi prendre le colis avant midi, \
                     le point relais ferme tôt le samedi."
                        .into(),
                ),
            ),
            ("dossier".into(), JsValue::Null),
            ("image".into(), JsValue::ArrayBuffer(vec![0; 13_000])),
        ]);
        let mut explore = Explore::new();
        explore.profile = Some(PathBuf::from("Z:/introuvable"));
        explore.show_sites(vec![
            site("agenda.exemple.fr"),
            site("notes.exemple.fr"),
            site("photos.exemple.fr"),
        ]);
        explore.select_site(1);
        explore.load_at = None;
        explore.loading = false;
        explore.items = vec![
            item("note-0001", Some(value), None),
            item("note-0002", Some(JsValue::String("Bonjour".into())), None),
            item(
                "clé-privée",
                None,
                Some("Objet navigateur non portable (tag 0xffff8021)"),
            ),
        ];
        explore
    }

    #[test]
    fn searching_keeps_only_matching_sites() {
        let mut explore = sample();
        explore.query = "PHOTO".into();
        explore.filter();
        assert_eq!(explore.title(), "photos.exemple.fr");
        explore.query = "zzz".into();
        explore.filter();
        assert!(explore.current_site().is_none());
        assert!(!explore.loading, "rien à charger sans site");
    }

    #[test]
    fn moving_stops_at_the_ends_of_the_list() {
        let mut explore = sample();
        explore.column = Column::Items;
        explore.move_by(-1);
        assert_eq!(explore.item, 0);
        explore.move_by(50);
        assert_eq!(explore.item, 2);
    }
}
