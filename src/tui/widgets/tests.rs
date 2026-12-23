//! Dessine chaque écran dans un faux terminal et parcourt l'interface comme un utilisateur.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

use super::draw;
use crate::pipeline::state::{PipelineSnapshot, Stage};
use crate::tui::app::{App, Button, Field, Overlay, Screen};
use crate::tui::explore::{self, Column};
use crate::tui::run::Part;
use crate::tui::run::tests::{frozen, plan, snapshot, source, target};

fn app() -> App {
    App::with_profiles(vec![source()], vec![target(true), target(false)])
}

fn render(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| app.view = draw(f, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn rows(buffer: &Buffer) -> Vec<String> {
    let width = buffer.area.width as usize;
    buffer
        .content
        .chunks(width)
        .map(|row| {
            row.iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

fn screen_text(app: &mut App) -> String {
    rows(&render(app, 120, 30)).join("\n")
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, s: &str) {
    s.chars().for_each(|c| press(app, KeyCode::Char(c)));
}

/// Clique au milieu du premier endroit où `label` est écrit.
fn click(app: &mut App, label: &str) {
    let lines = rows(&render(app, 120, 30));
    let (row, line) = lines
        .iter()
        .enumerate()
        .find(|(_, l)| l.contains(label))
        .expect(label);
    let column = line[..line.find(label).unwrap()].chars().count() + label.chars().count() / 2;
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: column as u16,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    });
}

fn working() -> PipelineSnapshot {
    let mut snap = snapshot(
        Stage::IndexedDb,
        &["✓ Cookies : 1198", "✓ localStorage : 912 clés"],
    );
    (
        snap.cookies_done,
        snap.ls_origins_done,
        snap.idb_origins_done,
    ) = (1198, 81, 13);
    snap.current_origin = "https://notes.exemple.fr".into();
    snap
}

fn finished(logs: &[&str]) -> PipelineSnapshot {
    let mut snap = snapshot(Stage::Done, logs);
    (
        snap.cookies_done,
        snap.ls_origins_done,
        snap.idb_origins_done,
    ) = (1198, 81, 34);
    (
        snap.ls_keys_done,
        snap.idb_records_done,
        snap.idb_unclonable,
    ) = (912, 12_430, 3);
    (snap.bytes_in, snap.bytes_out, snap.elapsed_sec) = (41_000_000, 44_040_192, 3.2);
    snap
}

/// Tous les écrans et leurs variantes, avec un nom pour les reconnaître.
fn gallery() -> Vec<(&'static str, App)> {
    let on = |screen: Screen, setup: &dyn Fn(&mut App)| {
        let mut a = app();
        a.screen = screen;
        setup(&mut a);
        a
    };
    let ended = |dry: bool, snap: PipelineSnapshot| {
        on(Screen::Done, &move |a| {
            a.run = Some(frozen(plan(dry), snap.clone()))
        })
    };
    let mut failed = finished(&[
        "✖ Cookies erreur : database is locked",
        "✓ localStorage",
        "✓ IndexedDB",
    ]);
    failed.cookies_done = 0;
    let mut unreadable = finished(&[
        "✓ Cookies : 1198 transcodés (42 expirés ignorés)",
        "✓ localStorage",
        "✓ IndexedDB",
    ]);
    unreadable.idb_failed = 18;
    let mut cancelled = working();
    cancelled.stage = Stage::Cancelled;
    let ok = ["✓ Cookies", "✓ localStorage", "✓ IndexedDB"];
    let mut nothing = snapshot(Stage::Done, &ok);
    nothing.idb_origins_total = 0;

    vec![
        ("choisir", app()),
        (
            "choisir-sites",
            on(Screen::Choose, &|a| {
                a.field = Field::Sites;
                a.parts[1] = false;
                a.editing_sites = true;
                a.sites_text = "notes.exemple.fr, agen".into();
            }),
        ),
        (
            "choisir-continuer",
            on(Screen::Choose, &|a| a.field = Field::Continue),
        ),
        ("choisir-vide", App::with_profiles(vec![], vec![])),
        (
            "liste",
            on(Screen::Choose, &|a| {
                a.overlay = Some(Overlay::PickTarget);
                a.picked = 1;
            }),
        ),
        (
            "aide",
            on(Screen::Choose, &|a| a.overlay = Some(Overlay::Help)),
        ),
        ("verifier", on(Screen::Review, &|_| {})),
        (
            "verifier-ouvert",
            on(Screen::Review, &|a| {
                a.target_open = true;
                a.source_open = true;
                a.sites_text = "notes.exemple.fr".into();
            }),
        ),
        ("verifier-test", on(Screen::Review, &|a| a.target_idx = 0)),
        (
            "transfert",
            on(Screen::Running, &|a| {
                a.run = Some(frozen(plan(false), working()))
            }),
        ),
        ("test-ok", ended(true, finished(&ok))),
        ("test-illisibles", ended(true, unreadable)),
        ("reussi", ended(false, finished(&ok))),
        ("partiel", ended(false, failed)),
        ("annule", ended(false, cancelled)),
        ("rien", ended(false, nothing)),
        (
            "journal",
            on(Screen::Done, &|a| {
                let mut snap = finished(&[
                    "▶ Firefox v146",
                    "✓ Cookies : 1198",
                    "✖ localStorage erreur : boum",
                ]);
                snap.current_ff_hex = vec![3; 48];
                snap.current_v8_hex = vec![255; 48];
                a.run = Some(frozen(plan(false), snap));
                a.overlay = Some(Overlay::Journal);
            }),
        ),
        (
            "explorer",
            on(Screen::Explore, &|a| {
                a.explore = explore::tests::sample();
                a.explore.column = Column::Items;
            }),
        ),
        (
            "explorer-technique",
            on(Screen::Explore, &|a| {
                a.explore = explore::tests::sample();
                a.explore.column = Column::Content;
                a.explore.show_bytes = true;
            }),
        ),
    ]
}

#[test]
fn every_screen_draws_at_every_size() {
    for (name, mut app) in gallery() {
        for (w, h) in [(1, 1), (40, 10), (62, 17), (80, 24), (120, 30), (250, 70)] {
            let text = rows(&render(&mut app, w, h)).join("\n");
            let too_small = w < super::MIN_WIDTH || h < super::MIN_HEIGHT;
            assert_eq!(
                text.contains("Agrandis"),
                too_small && w >= 40,
                "{name} en {w}×{h}"
            );
        }
    }
}

#[test]
fn main_buttons_stay_visible_in_small_windows() {
    for (name, mut app) in gallery() {
        let labels: Vec<&str> = match app.screen {
            _ if app.overlay.is_some() => vec![],
            Screen::Choose => vec!["Continuer"],
            Screen::Running => vec!["Annuler"],
            _ => app.buttons().iter().map(|b| b.label()).collect(),
        };
        for height in super::MIN_HEIGHT..=32 {
            let text = rows(&render(&mut app, super::MIN_WIDTH, height)).join("\n");
            for label in &labels {
                assert!(
                    text.contains(label),
                    "« {label} » absent de {name} :\n{text}"
                );
            }
        }
    }
}

#[test]
fn no_technical_word_outside_the_technical_views() {
    const BANNED: [&str; 14] = [
        "leveldb",
        "sqlite",
        "rayon",
        "sandbox",
        "indexeddb",
        "localstorage",
        "blob",
        "dry-run",
        "spidermonkey",
        "v8",
        "hex",
        "transcod",
        "record",
        "octets bruts",
    ];
    for (name, mut app) in gallery() {
        if ["aide", "journal", "explorer-technique"].contains(&name) {
            continue;
        }
        let text = screen_text(&mut app).to_lowercase();
        for word in BANNED {
            assert!(!text.contains(word), "« {word} » dans {name} :\n{text}");
        }
    }
}

#[test]
fn a_real_browser_is_proposed_first_and_tested_before_writing() {
    let mut a = app();
    assert_eq!(a.target().unwrap().browser, "Helium");
    a.perform(crate::tui::app::Action::Use(Field::Continue));
    assert_eq!(a.screen, Screen::Review);
    assert_eq!(
        a.buttons()[a.button],
        Button::Test,
        "Entrée deux fois ne doit rien écrire"
    );

    // Après un test réussi, « Transférer » ramène à la vérification au lieu d'écrire.
    a.run = Some(frozen(
        plan(true),
        finished(&["✓ Cookies", "✓ localStorage", "✓ IndexedDB"]),
    ));
    a.screen = Screen::Done;
    a.button = 0;
    press(&mut a, KeyCode::Enter);
    assert_eq!(
        (a.screen, a.buttons()[a.button]),
        (Screen::Review, Button::Transfer)
    );
}

#[test]
fn a_few_unreadable_items_do_not_block_the_transfer() {
    let mut a = gallery()
        .into_iter()
        .find(|(name, _)| *name == "test-illisibles")
        .unwrap()
        .1;
    assert_eq!(a.buttons()[0], Button::Transfer);
    let text = screen_text(&mut a);
    assert!(
        text.contains("18 éléments illisibles") && text.contains("42 périmés"),
        "{text}"
    );
}

#[test]
fn keyboard_reaches_every_field() {
    let mut a = app();
    press(&mut a, KeyCode::Right);
    assert_eq!(a.field, Field::Target);
    press(&mut a, KeyCode::Down);
    assert_eq!(a.field, Field::Part(Part::Cookies));
    press(&mut a, KeyCode::Char(' '));
    assert_eq!(a.parts, [false, true, true]);
    for _ in 0..9 {
        press(&mut a, KeyCode::Down);
    }
    assert_eq!(a.field, Field::Continue);
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.field, Field::Source);
    press(&mut a, KeyCode::BackTab);
    assert_eq!(a.field, Field::Continue);
}

#[test]
fn typing_sites_does_not_trigger_shortcuts() {
    let mut a = app();
    a.field = Field::Sites;
    press(&mut a, KeyCode::Enter);
    type_text(&mut a, "https://www.Quel.fr/page, q");
    assert!(!a.should_quit);
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.sites_text, "quel.fr, q");

    press(&mut a, KeyCode::Enter);
    type_text(&mut a, "zzz");
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.sites_text, "quel.fr, q", "Échap annule la saisie");
}

#[test]
fn nothing_chosen_blocks_and_says_why() {
    let mut a = app();
    a.parts = [false; 3];
    a.field = Field::Continue;
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.screen, Screen::Choose);
    assert!(screen_text(&mut a).contains("Coche au moins une chose"));
}

#[test]
fn everything_works_with_the_mouse() {
    let mut a = app();
    click(&mut a, "Préférences des sites");
    assert_eq!(a.parts, [true, false, true]);
    click(&mut a, "Vers");
    assert_eq!(a.overlay, Some(Overlay::PickTarget));
    click(&mut a, "Dossier de test");
    assert_eq!((a.overlay, a.target_idx), (None, 0));
    click(&mut a, "Continuer");
    assert_eq!(a.screen, Screen::Review);
    click(&mut a, "retour");
    assert_eq!(a.screen, Screen::Choose);
    click(&mut a, "quitter");
    assert!(a.should_quit);
}

#[test]
fn searching_from_any_column_shows_what_is_typed() {
    let mut a = app();
    a.screen = Screen::Explore;
    a.explore = explore::tests::sample();
    a.explore.column = Column::Content;
    press(&mut a, KeyCode::Char('/'));
    type_text(&mut a, "photo");
    let text = rows(&render(&mut a, 80, 24)).join("\n");
    assert!(
        text.contains("/ photo") && text.contains("photos.exemple.fr"),
        "{text}"
    );
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.explore.matches.len(), 3, "Échap efface la recherche");
}

#[test]
fn help_opens_and_closes() {
    let mut a = app();
    press(&mut a, KeyCode::Char('?'));
    assert!(screen_text(&mut a).contains("IndexedDB"));
    press(&mut a, KeyCode::Esc);
    assert_eq!((a.overlay, a.screen), (None, Screen::Choose));
}
