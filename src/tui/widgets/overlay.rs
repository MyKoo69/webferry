//! Fenêtres par-dessus l'écran : choix d'un navigateur, aide, journal.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

use super::{scrollbar, split_line};
use crate::tui::app::{Action, App, Overlay, View};
use crate::tui::run::Run;
use crate::tui::text;
use crate::tui::theme::*;
use crate::tui::value_fmt::hex;

pub fn draw(f: &mut Frame, kind: Overlay, app: &App, view: &mut View) {
    view.clear_zones();
    for cell in &mut f.buffer_mut().content {
        (cell.fg, cell.bg) = (faded(cell.fg), faded(cell.bg));
    }
    match kind {
        Overlay::PickSource => {
            let rows = app.sources.iter().map(|s| Choice {
                name: s.browser.clone(),
                profile: text::source_profile(s),
                note: text::count(s.cookie_count, "cookie"),
                path: s.path.display().to_string(),
            });
            picker(
                f,
                "Depuis quel navigateur ?",
                ORIGIN,
                rows.collect(),
                app.picked,
                view,
            );
        }
        Overlay::PickTarget => {
            let rows = app.targets.iter().map(|t| Choice {
                name: text::target_name(t).to_string(),
                profile: text::target_profile(t),
                note: if t.is_sandbox {
                    "pour essayer".to_string()
                } else {
                    String::new()
                },
                path: t.profile_dir().display().to_string(),
            });
            picker(
                f,
                "Vers quel navigateur ?",
                DEST,
                rows.collect(),
                app.picked,
                view,
            );
        }
        Overlay::Help => scrolling(f, "Aide", help(), 64, app.scroll, view),
        Overlay::Journal => {
            let width = 100.min(f.area().width - 4);
            // Marges de la fenêtre et place du repère de défilement.
            let lines = app
                .run
                .as_ref()
                .map(|run| journal(run, width as usize - 8))
                .unwrap_or_default();
            scrolling(f, "Journal technique", lines, width, app.scroll, view);
        }
    }
}

/// Ouvre une fenêtre centrée et renvoie la place disponible sous son titre.
fn window(
    f: &mut Frame,
    title: &'static str,
    width: u16,
    content_height: u16,
    hint: &'static str,
) -> Rect {
    let screen = f.area();
    let width = width.min(screen.width - 4);
    let height = (content_height + 6).min(screen.height - 2);
    let area = Rect {
        x: (screen.width - width) / 2,
        y: (screen.height - height) / 2,
        width,
        height,
    };
    f.render_widget(Clear, area);
    f.render_widget(Block::new().style(Style::new().bg(SURFACE).fg(TEXT)), area);
    let row = Rect {
        x: area.x + 3,
        y: area.y + 1,
        width: area.width - 6,
        height: 1,
    };
    f.render_widget(Line::styled(title, bold(TEXT)), row);
    f.render_widget(
        Line::styled(hint, fg(FAINT)),
        Rect {
            y: area.bottom() - 2,
            ..row
        },
    );
    Rect {
        y: area.y + 3,
        height: area.height - 6,
        ..row
    }
}

struct Choice {
    name: String,
    profile: String,
    note: String,
    path: String,
}

fn picker(
    f: &mut Frame,
    title: &'static str,
    accent: Color,
    rows: Vec<Choice>,
    picked: usize,
    view: &mut View,
) {
    let inner = window(
        f,
        title,
        64,
        rows.len() as u16 + 2,
        "Entrée choisir   Échap fermer",
    );
    let list = Rect {
        height: inner.height.saturating_sub(2),
        ..inner
    };
    let height = list.height as usize;
    let first = picked
        .saturating_sub(height / 2)
        .min(rows.len().saturating_sub(height));
    for (line, (i, row)) in rows.iter().enumerate().skip(first).take(height).enumerate() {
        // Le fond de sélection déborde un peu du texte, comme une vraie ligne de menu.
        let zone = Rect {
            x: list.x - 2,
            y: list.y + line as u16,
            width: list.width + 4,
            height: 1,
        };
        let selected = i == picked;
        if selected {
            f.render_widget(Block::new().style(Style::new().bg(RAISED)), zone);
            f.render_widget(Span::styled("┃", fg(accent)), Rect { width: 1, ..zone });
        }
        let left = vec![
            Span::styled(
                row.name.clone(),
                if selected { bold(accent) } else { fg(TEXT) },
            ),
            Span::styled(format!("  {}", row.profile), fg(MUTED)),
        ];
        let text_row = Rect {
            x: list.x,
            width: list.width,
            ..zone
        };
        f.render_widget(
            split_line(
                left,
                vec![Span::styled(row.note.clone(), fg(MUTED))],
                list.width,
            ),
            text_row,
        );
        view.zone(zone, Action::Pick(i));
    }
    if let Some(row) = rows.get(picked) {
        let path = text::clip_start(&row.path, inner.width as usize);
        let last = Rect {
            y: inner.bottom().saturating_sub(1),
            height: 1,
            ..inner
        };
        f.render_widget(Line::styled(path, fg(FAINT)), last);
    }
}

fn scrolling(
    f: &mut Frame,
    title: &'static str,
    lines: Vec<Line<'static>>,
    width: u16,
    scroll: u16,
    view: &mut View,
) {
    let overflows = lines.len() as u16 + 8 > f.area().height;
    let hint = if overflows {
        "↑↓ faire défiler   Échap fermer"
    } else {
        "Échap fermer"
    };
    let inner = window(f, title, width, lines.len() as u16, hint);
    view.max_scroll = (lines.len() as u16).saturating_sub(inner.height);
    let scroll = scroll.min(view.max_scroll);
    f.render_widget(
        Paragraph::new(lines).scroll((scroll, 0)),
        Rect {
            width: inner.width - 2,
            ..inner
        },
    );
    scrollbar(f, inner, scroll, view.max_scroll, ORIGIN);
}

fn help() -> Vec<Line<'static>> {
    let row = |key: &'static str, what: &'static str| {
        Line::from(vec![
            Span::styled(format!("{key:<12}"), bold(ORIGIN)),
            Span::styled(what, fg(TEXT)),
        ])
    };
    let name = |plain: &'static str, technical: &'static str| {
        Line::from(vec![
            Span::styled(format!("{plain:<24}"), fg(TEXT)),
            Span::styled(technical, fg(MUTED)),
        ])
    };
    vec![
        row("Flèches", "se déplacer"),
        row("Entrée", "valider, cocher ou ouvrir"),
        row("Échap", "revenir en arrière"),
        row("Souris", "tout est cliquable"),
        row("R", "chercher à nouveau les navigateurs"),
        row("E", "explorer mes données"),
        row("J", "journal du transfert"),
        row("Q", "quitter"),
        Line::from(""),
        Line::styled("Les noms techniques", bold(TEXT)),
        name("Connexions aux sites", "cookies"),
        name("Préférences des sites", "localStorage"),
        name("Données hors ligne", "IndexedDB"),
    ]
}

/// Le journal brut du moteur, plus quelques chiffres utiles pour signaler un problème.
fn journal(run: &Run, width: usize) -> Vec<Line<'static>> {
    let snap = &run.snap;
    let mut lines: Vec<Line> = snap
        .logs
        .iter()
        .flat_map(|log| {
            let color = match log.chars().next() {
                Some('✖') => BAD,
                Some('✓' | '★') => GOOD,
                _ => MUTED,
            };
            let clean = log.trim_start_matches(|c: char| !c.is_alphanumeric());
            text::wrap(&text::printable(clean), width)
                .into_iter()
                .map(move |l| Line::styled(l, fg(color)))
        })
        .collect();

    let mut fact = |name: &'static str, value: String| {
        for (i, part) in text::wrap(&value, width - 15).into_iter().enumerate() {
            let name = if i == 0 { name } else { "" };
            let label = Span::styled(format!("{name:<15}"), fg(FAINT));
            lines.push(Line::from(vec![label, Span::styled(part, fg(MUTED))]));
        }
    };
    let t = &snap.type_counts;
    fact("", String::new());
    fact("Étape", snap.stage.label().to_string());
    fact(
        "Lu / écrit",
        format!(
            "{} / {}",
            text::size(snap.bytes_in),
            text::size(snap.bytes_out)
        ),
    );
    fact(
        "Valeurs",
        format!(
            "{} textes, {} nombres, {} objets, {} listes, {} binaires, {} fichiers",
            text::number(t.strings),
            text::number(t.ints + t.doubles),
            text::number(t.objects),
            text::number(t.arrays),
            text::number(t.binaries),
            text::number(t.blobs),
        ),
    );
    if !snap.current_ff_hex.is_empty() {
        fact(
            "Dernière base",
            format!(
                "{} {}",
                snap.current_origin,
                text::printable(&snap.current_db)
            ),
        );
        fact("Avant", hex(&snap.current_ff_hex, 24));
        fact("Après", hex(&snap.current_v8_hex, 24));
    }
    lines
}
