//! État de l'interface et réactions au clavier et à la souris.
//!
//! Le clavier et la souris produisent les mêmes [`Action`]s : tout ce qui se fait avec l'un se
//! fait avec l'autre.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use crate::pipeline::profiles::{
    SourceProfile, TargetProfile, discover_chromium_targets, discover_gecko_profiles,
};

use super::explore::{Column, Explore};
use super::run::{Outcome, Part, Plan, Run, source_is_open, target_is_open};
use super::text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Choose,
    Review,
    Running,
    Done,
    Explore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    Help,
    Journal,
    PickSource,
    PickTarget,
}

/// Éléments sélectionnables du premier écran, de haut en bas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Source,
    Target,
    Part(Part),
    Sites,
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Test,
    Transfer,
    Review,
    Restart,
    Quit,
}

impl Button {
    pub fn label(self) -> &'static str {
        match self {
            Button::Test => "Tester sans rien modifier",
            Button::Transfer => "Transférer",
            Button::Review => "Réessayer",
            Button::Restart => "Revenir au début",
            Button::Quit => "Quitter",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Use(Field),
    Press(Button),
    Pick(usize),
    Cancel,
    Back,
    Refresh,
    OpenExplore,
    Search,
    SelectSite(usize),
    SelectItem(usize),
    FocusColumn(Column),
    ToggleBytes,
    Open(Overlay),
    Quit,
}

/// Ce que le dernier affichage apprend à l'app : les zones cliquables et la fin du défilement.
#[derive(Default)]
pub struct View {
    zones: Vec<(Rect, Action)>,
    pub max_scroll: u16,
}

impl View {
    pub fn zone(&mut self, area: Rect, action: Action) {
        self.zones.push((area, action));
    }

    /// Une fenêtre s'ouvre par-dessus : ce qui est dessous n'est plus cliquable.
    pub fn clear_zones(&mut self) {
        self.zones.clear();
    }

    fn at(&self, x: u16, y: u16) -> Option<Action> {
        let pos = Position::new(x, y);
        self.zones
            .iter()
            .rev()
            .find(|(area, _)| area.contains(pos))
            .map(|(_, action)| *action)
    }
}

pub struct App {
    pub should_quit: bool,
    pub screen: Screen,
    pub overlay: Option<Overlay>,
    pub tick: usize,
    pub view: View,

    pub sources: Vec<SourceProfile>,
    pub targets: Vec<TargetProfile>,
    pub source_idx: usize,
    pub target_idx: usize,
    pub parts: [bool; 3],
    pub sites_text: String,
    pub editing_sites: bool,
    sites_before: String,

    pub field: Field,
    pub button: usize,
    pub picked: usize,
    pub scroll: u16,

    pub source_open: bool,
    pub target_open: bool,
    next_probe: Instant,

    pub run: Option<Run>,
    pub explore: Explore,
    explore_from: Screen,
}

impl App {
    pub fn new() -> Self {
        Self::with_profiles(discover_gecko_profiles(), discover_chromium_targets(None))
    }

    pub fn with_profiles(sources: Vec<SourceProfile>, targets: Vec<TargetProfile>) -> Self {
        let target_idx = targets.iter().position(|t| !t.is_sandbox).unwrap_or(0);
        Self {
            should_quit: false,
            screen: Screen::Choose,
            overlay: None,
            tick: 0,
            view: View::default(),
            sources,
            targets,
            source_idx: 0,
            target_idx,
            parts: [true; 3],
            sites_text: String::new(),
            editing_sites: false,
            sites_before: String::new(),
            field: Field::Source,
            button: 0,
            picked: 0,
            scroll: 0,
            source_open: false,
            target_open: false,
            next_probe: Instant::now(),
            run: None,
            explore: Explore::new(),
            explore_from: Screen::Choose,
        }
    }

    pub fn source(&self) -> Option<&SourceProfile> {
        self.sources.get(self.source_idx)
    }

    pub fn target(&self) -> Option<&TargetProfile> {
        self.targets.get(self.target_idx)
    }

    /// Pourquoi on ne peut pas encore continuer, s'il manque quelque chose.
    pub fn missing(&self) -> Option<&'static str> {
        if self.source().is_none() {
            Some("Aucun navigateur de départ trouvé. Ouvre Firefox une fois, puis appuie sur R.")
        } else if self.target().is_none() {
            Some("Aucun navigateur d’arrivée trouvé. Installe-le, puis appuie sur R.")
        } else if self.parts == [false; 3] {
            Some("Coche au moins une chose à transférer.")
        } else {
            None
        }
    }

    /// Boutons de l'écran affiché, le premier étant celui qu'on propose.
    pub fn buttons(&self) -> &'static [Button] {
        match (self.screen, self.run.as_ref().map(Run::outcome)) {
            (Screen::Review, _) => &[Button::Test, Button::Transfer],
            (Screen::Done, Some(Outcome::TestPassed)) => &[Button::Transfer, Button::Restart],
            (Screen::Done, Some(Outcome::Success)) => &[Button::Quit, Button::Restart],
            (Screen::Done, Some(Outcome::Empty)) => &[Button::Restart, Button::Quit],
            (Screen::Done, Some(_)) => &[Button::Review, Button::Restart],
            _ => &[],
        }
    }

    /// Un écran est animé ou attend quelque chose : il faut le redessiner souvent.
    pub fn is_animated(&self) -> bool {
        self.screen == Screen::Running || (self.screen == Screen::Explore && self.explore.loading)
    }

    pub fn is_typing(&self) -> bool {
        self.editing_sites || (self.screen == Screen::Explore && self.explore.searching)
    }

    pub fn on_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        match self.screen {
            Screen::Running => {
                if let Some(run) = &mut self.run {
                    run.poll();
                    if run.ended {
                        self.go(Screen::Done);
                    }
                }
            }
            Screen::Review if Instant::now() >= self.next_probe => self.probe_browsers(),
            Screen::Explore => self.explore.tick(),
            _ => {}
        }
    }

    fn probe_browsers(&mut self) {
        self.source_open = self.source().is_some_and(source_is_open);
        self.target_open = self.target().is_some_and(target_is_open);
        self.next_probe = Instant::now() + Duration::from_millis(800);
    }

    fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.overlay = None;
        self.button = 0;
        self.scroll = 0;
        if screen == Screen::Review {
            self.probe_browsers();
        }
    }

    // ---------------------------------------------------------------- souris

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        let hit = self.view.at(mouse.column, mouse.row);
        let wheel = match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.finish_typing(true);
                match hit {
                    Some(action) => self.perform(action),
                    None if self.overlay.is_some() => self.overlay = None,
                    None => {}
                }
                return;
            }
            MouseEventKind::ScrollUp => -3,
            MouseEventKind::ScrollDown => 3,
            _ => return,
        };
        if self.screen == Screen::Explore && self.overlay.is_none() {
            match hit {
                Some(Action::FocusColumn(column)) => self.explore.column = column,
                Some(Action::SelectSite(_)) => self.explore.column = Column::Sites,
                Some(Action::SelectItem(_)) => self.explore.column = Column::Items,
                _ => {}
            }
        }
        self.move_vertically(wheel);
    }

    // --------------------------------------------------------------- clavier

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('c') {
            self.perform(Action::Quit);
        } else if self.is_typing() {
            self.type_key(key);
        } else if let Some(action) = self.shortcut(key.code) {
            self.perform(action);
        } else {
            self.navigate(key.code);
        }
    }

    fn type_key(&mut self, key: KeyEvent) {
        let input = if self.editing_sites {
            &mut self.sites_text
        } else {
            &mut self.explore.query
        };
        match key.code {
            KeyCode::Enter | KeyCode::Down | KeyCode::Tab => return self.finish_typing(true),
            KeyCode::Esc => return self.finish_typing(false),
            KeyCode::Backspace => {
                input.pop();
            }
            // Ctrl+Alt correspond à AltGr sur un clavier français : ces caractères comptent.
            KeyCode::Char(c) if key.modifiers != KeyModifiers::CONTROL => input.push(c),
            _ => return,
        }
        if !self.editing_sites {
            self.explore.filter();
        }
    }

    fn finish_typing(&mut self, keep: bool) {
        if self.editing_sites {
            self.editing_sites = false;
            if keep {
                self.sites_text = text::parse_sites(&self.sites_text).join(", ");
            } else {
                self.sites_text = std::mem::take(&mut self.sites_before);
            }
        }
        if self.explore.searching {
            self.explore.searching = false;
            if !keep {
                self.explore.query.clear();
                self.explore.filter();
            }
        }
    }

    fn shortcut(&self, code: KeyCode) -> Option<Action> {
        let letter = match code {
            KeyCode::Esc => return Some(Action::Back),
            KeyCode::F(1) => return Some(Action::Open(Overlay::Help)),
            KeyCode::Char(c) => c.to_ascii_lowercase(),
            _ => return None,
        };
        match (letter, self.screen) {
            ('?', _) => Some(Action::Open(Overlay::Help)),
            ('q', Screen::Running) => Some(Action::Cancel),
            ('q', _) => Some(Action::Quit),
            ('j', Screen::Running | Screen::Done) => Some(Action::Open(Overlay::Journal)),
            ('e', Screen::Choose | Screen::Done) => Some(Action::OpenExplore),
            ('r', Screen::Choose) => Some(Action::Refresh),
            ('t', Screen::Explore) => Some(Action::ToggleBytes),
            ('/', Screen::Explore) => Some(Action::Search),
            _ => None,
        }
    }

    fn navigate(&mut self, code: KeyCode) {
        let page = 10;
        match code {
            KeyCode::Up => self.move_vertically(-1),
            KeyCode::Down => self.move_vertically(1),
            KeyCode::PageUp => self.move_vertically(-page),
            KeyCode::PageDown => self.move_vertically(page),
            KeyCode::Left | KeyCode::BackTab => self.move_sideways(false, code == KeyCode::BackTab),
            KeyCode::Right | KeyCode::Tab => self.move_sideways(true, code == KeyCode::Tab),
            KeyCode::Enter | KeyCode::Char(' ') => self.activate(),
            _ => {}
        }
    }

    fn move_vertically(&mut self, delta: isize) {
        let scrolled = self
            .scroll
            .saturating_add_signed(delta as i16)
            .min(self.view.max_scroll);
        match self.overlay {
            Some(Overlay::PickSource) => {
                self.picked = shift(self.picked, delta, self.sources.len())
            }
            Some(Overlay::PickTarget) => {
                self.picked = shift(self.picked, delta, self.targets.len())
            }
            Some(Overlay::Help | Overlay::Journal) => self.scroll = scrolled,
            None => match self.screen {
                Screen::Choose => self.move_field(delta.signum()),
                Screen::Explore => {
                    self.explore.move_by(delta);
                    self.explore.scroll = self.explore.scroll.min(self.view.max_scroll);
                }
                Screen::Review | Screen::Done => self.move_button(delta.signum()),
                Screen::Running => {}
            },
        }
    }

    fn move_sideways(&mut self, forward: bool, by_tab: bool) {
        let delta = if forward { 1 } else { -1 };
        match self.screen {
            _ if self.overlay.is_some() => {}
            Screen::Choose if by_tab => {
                let order = Self::fields();
                let at = order.iter().position(|f| *f == self.field).unwrap_or(0);
                self.field = order[(at + order.len()).wrapping_add_signed(delta) % order.len()];
            }
            Screen::Choose => match (self.field, forward) {
                (Field::Source, true) => self.field = Field::Target,
                (Field::Target, false) => self.field = Field::Source,
                _ => {}
            },
            Screen::Explore => self.explore.step_column(forward),
            Screen::Review | Screen::Done => self.move_button(delta),
            Screen::Running => {}
        }
    }

    fn fields() -> [Field; 7] {
        [
            Field::Source,
            Field::Target,
            Field::Part(Part::Cookies),
            Field::Part(Part::Prefs),
            Field::Part(Part::Offline),
            Field::Sites,
            Field::Continue,
        ]
    }

    /// Les deux cartes sont côte à côte : monter ou descendre passe de l'une à la ligne suivante.
    fn move_field(&mut self, delta: isize) {
        let order = Self::fields();
        let at = order.iter().position(|f| *f == self.field).unwrap_or(0);
        self.field = match (self.field, delta) {
            (Field::Source | Field::Target, 1) => order[2],
            (Field::Source | Field::Target, _) => self.field,
            _ if at == 2 && delta < 0 => Field::Source,
            _ => order[shift(at, delta, order.len())],
        };
    }

    fn move_button(&mut self, delta: isize) {
        self.button = shift(self.button, delta, self.buttons().len());
    }

    fn activate(&mut self) {
        match self.overlay {
            Some(Overlay::PickSource | Overlay::PickTarget) => {
                self.perform(Action::Pick(self.picked))
            }
            Some(_) => self.overlay = None,
            None => match self.screen {
                Screen::Choose => self.perform(Action::Use(self.field)),
                Screen::Running => self.perform(Action::Cancel),
                Screen::Explore => self.explore.step_column(true),
                Screen::Review | Screen::Done => {
                    if let Some(button) = self.buttons().get(self.button) {
                        self.perform(Action::Press(*button));
                    }
                }
            },
        }
    }

    // --------------------------------------------------------------- actions

    pub fn perform(&mut self, action: Action) {
        match action {
            Action::Use(field) => self.use_field(field),
            Action::Press(button) => self.press(button),
            Action::Pick(index) => self.pick(index),
            Action::Cancel => {
                if let Some(run) = &mut self.run {
                    run.cancel();
                }
            }
            Action::Back => self.back(),
            Action::Refresh => {
                let fresh = Self::new();
                self.explore = Explore::new();
                (self.sources, self.targets) = (fresh.sources, fresh.targets);
                (self.source_idx, self.target_idx) = (0, fresh.target_idx);
            }
            Action::OpenExplore => {
                self.explore_from = self.screen;
                self.explore.open(self.source().map(|s| s.path.clone()));
                self.go(Screen::Explore);
            }
            Action::Search => {
                // La recherche s'écrit dans la colonne des sites : il faut qu'elle soit visible.
                self.explore.column = Column::Sites;
                self.explore.searching = true;
            }
            Action::SelectSite(index) => {
                self.explore.column = Column::Sites;
                self.explore.select_site(index);
            }
            Action::SelectItem(index) => {
                self.explore.column = Column::Items;
                self.explore.select_item(index);
            }
            Action::FocusColumn(column) => self.explore.column = column,
            Action::ToggleBytes => {
                self.explore.show_bytes = !self.explore.show_bytes;
                self.explore.scroll = 0;
            }
            Action::Open(overlay) => {
                self.scroll = 0;
                self.overlay = Some(overlay);
            }
            Action::Quit => {
                if let Some(run) = &mut self.run {
                    run.cancel();
                }
                self.should_quit = true;
            }
        }
    }

    fn use_field(&mut self, field: Field) {
        self.field = field;
        match field {
            Field::Source => {
                self.picked = self.source_idx;
                self.overlay = (!self.sources.is_empty()).then_some(Overlay::PickSource);
            }
            Field::Target => {
                self.picked = self.target_idx;
                self.overlay = (!self.targets.is_empty()).then_some(Overlay::PickTarget);
            }
            Field::Part(part) => self.parts[part as usize] = !self.parts[part as usize],
            Field::Sites => {
                self.sites_before = self.sites_text.clone();
                self.editing_sites = true;
            }
            Field::Continue if self.missing().is_none() => {
                self.go(Screen::Review);
                // Le dossier de test ne risque rien : on propose directement le transfert.
                self.button = usize::from(self.target().is_some_and(|t| t.is_sandbox));
            }
            Field::Continue => {}
        }
    }

    fn pick(&mut self, index: usize) {
        match self.overlay {
            Some(Overlay::PickSource) if index < self.sources.len() => self.source_idx = index,
            Some(Overlay::PickTarget) if index < self.targets.len() => self.target_idx = index,
            _ => return,
        }
        self.overlay = None;
    }

    fn press(&mut self, button: Button) {
        match (button, self.screen) {
            (Button::Test, _) => self.launch(true),
            (Button::Transfer, Screen::Review) => {
                self.probe_browsers();
                if self.target_open {
                    self.button = 1;
                } else {
                    self.launch(false);
                }
            }
            // Après un test réussi, on repasse par la vérification avant d'écrire quoi que ce soit.
            (Button::Transfer, _) => {
                self.go(Screen::Review);
                self.button = 1;
            }
            (Button::Review, _) => {
                let was_real = self.run.as_ref().is_some_and(|r| !r.plan.dry_run);
                self.go(Screen::Review);
                self.button = usize::from(was_real);
            }
            (Button::Restart, _) => {
                self.go(Screen::Choose);
                self.field = Field::Source;
            }
            (Button::Quit, _) => self.perform(Action::Quit),
        }
    }

    fn launch(&mut self, dry_run: bool) {
        let (Some(source), Some(target)) = (self.source().cloned(), self.target().cloned()) else {
            return;
        };
        let sites = text::parse_sites(&self.sites_text);
        self.run = Some(Run::start(Plan {
            source,
            target,
            parts: self.parts,
            sites,
            dry_run,
        }));
        self.go(Screen::Running);
    }

    fn back(&mut self) {
        if self.overlay.take().is_some() {
            return;
        }
        match self.screen {
            Screen::Choose => {}
            Screen::Running => self.perform(Action::Cancel),
            Screen::Review => {
                self.go(Screen::Choose);
                self.field = Field::Continue;
            }
            Screen::Done => self.go(Screen::Choose),
            Screen::Explore if self.explore.column != Column::Sites => {
                self.explore.step_column(false)
            }
            Screen::Explore => self.go(self.explore_from),
        }
    }
}

fn shift(index: usize, delta: isize, len: usize) -> usize {
    index
        .saturating_add_signed(delta)
        .min(len.saturating_sub(1))
}
