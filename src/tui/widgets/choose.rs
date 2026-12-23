//! Étape 1 : d'où, vers où, et quoi.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Block;

use super::{Flow, draw_button, paragraph, split_line};
use crate::tui::app::{Action, App, Field, View};
use crate::tui::run::Part;
use crate::tui::text;
use crate::tui::theme::*;

/// Largeur du trait qui relie les deux navigateurs.
const LINK: u16 = 8;

pub fn draw(f: &mut Frame, mut flow: Flow, app: &App, view: &mut View) {
    cards(f, flow.take(if flow.roomy { 5 } else { 3 }), app, view);
    flow.gap(1, 2);
    // Une ligne vide entre les cases, quand la fenêtre est assez haute.
    let spacing = u16::from(flow.area.height >= if flow.roomy { 14 } else { 12 });
    for part in Part::ALL {
        part_row(f, flow.take(1), app, part, view);
        flow.take(spacing);
    }
    flow.gap(0, u16::from(spacing == 0));
    sites_row(f, flow.take(1), app, view);
    flow.gap(1, 1);

    let area = flow.take(if flow.roomy { 3 } else { 1 });
    let blocked = app.missing().is_some();
    let selected = app.field == Field::Continue;
    draw_button(
        f,
        area,
        "Continuer",
        selected,
        blocked,
        || Action::Use(Field::Continue),
        view,
    );
    flow.take(u16::from(flow.area.height > 2));

    let (hint, color) = match app.missing() {
        Some(problem) => (problem, WARN),
        None => (describe(app), MUTED),
    };
    paragraph(f, &mut flow, hint, fg(color), 0);
}

/// Une phrase sur l'élément sélectionné, pour ne pas tout expliquer en permanence.
fn describe(app: &App) -> &'static str {
    match app.field {
        Field::Source => "Le navigateur que tu quittes. Il est seulement lu, jamais modifié.",
        Field::Target if app.target().is_some_and(|t| t.is_sandbox) => {
            "Un dossier à part, pour essayer sans toucher à tes navigateurs."
        }
        Field::Target => "Le navigateur qui va recevoir tes données.",
        Field::Part(Part::Cookies) => "Pour rester connecté à la plupart de tes comptes.",
        Field::Part(Part::Prefs) => {
            "Thème sombre, langue, panier : les réglages que chaque site retient."
        }
        Field::Part(Part::Offline) => {
            "Brouillons, historiques, fichiers : ce que les sites gardent sur ton PC."
        }
        Field::Sites if app.editing_sites => {
            "Sépare les sites par une virgule. Laisse vide pour tous les prendre."
        }
        Field::Sites => "Tous les sites, ou seulement ceux que tu choisis.",
        Field::Continue => "Tu pourras tout vérifier avant de lancer le transfert.",
    }
}

fn cards(f: &mut Frame, area: Rect, app: &App, view: &mut View) {
    let width = (area.width - LINK) / 2;
    let left = Rect { width, ..area };
    let right = Rect {
        x: area.right() - width,
        width,
        ..area
    };

    let source = app.source().map_or_else(
        || {
            (
                "Aucun trouvé".to_string(),
                "appuie sur R pour chercher".to_string(),
            )
        },
        |s| (s.browser.clone(), text::source_profile(s)),
    );
    let target = app.target().map_or_else(
        || {
            (
                "Aucun trouvé".to_string(),
                "appuie sur R pour chercher".to_string(),
            )
        },
        |t| (text::target_name(t).to_string(), text::target_profile(t)),
    );
    let known = |found: bool, accent: Color| if found { accent } else { MUTED };
    let (from, to) = (
        known(app.source().is_some(), ORIGIN),
        known(app.target().is_some(), DEST),
    );
    card(f, left, "Depuis", source, from, app.field == Field::Source);
    card(f, right, "Vers", target, to, app.field == Field::Target);
    view.zone(left, Action::Use(Field::Source));
    view.zone(right, Action::Use(Field::Target));

    let track = LINK + (area.width - LINK) % 2 - 2;
    let link: Vec<Span> = (0..track)
        .map(|i| {
            let end = i == track - 1;
            Span::styled(
                if end { "▶" } else { "━" },
                fg(dawn(f64::from(i) / f64::from(track - 1))),
            )
        })
        .collect();
    let row = Rect {
        x: left.right() + 1,
        y: area.y + area.height / 2,
        width: track,
        height: 1,
    };
    f.render_widget(Line::from(link), row);
}

fn card(
    f: &mut Frame,
    area: Rect,
    title: &'static str,
    (name, detail): (String, String),
    accent: Color,
    focused: bool,
) {
    let back = if focused { RAISED } else { SURFACE };
    f.render_widget(Block::new().style(Style::new().bg(back)), area);
    for y in area.top()..area.bottom() {
        let bar = if focused { "┃" } else { " " };
        f.render_widget(
            Span::styled(bar, fg(accent)),
            Rect {
                x: area.x,
                y,
                width: 1,
                height: 1,
            },
        );
    }
    let inner = Rect {
        x: area.x + 3,
        y: area.y + (area.height - 3) / 2,
        width: area.width.saturating_sub(5),
        height: 1,
    };
    let room = inner.width as usize;
    let chevron = Span::styled("▾", fg(if focused { TEXT } else { FAINT }));
    f.render_widget(
        split_line(
            vec![Span::styled(title, fg(MUTED))],
            vec![chevron],
            inner.width,
        ),
        inner,
    );
    f.render_widget(
        Line::styled(text::clip(&name, room), bold(accent)),
        Rect {
            y: inner.y + 1,
            ..inner
        },
    );
    f.render_widget(
        Line::styled(text::clip(&detail, room), fg(MUTED)),
        Rect {
            y: inner.y + 2,
            ..inner
        },
    );
}

/// Fond et marge d'une ligne sélectionnable ; renvoie la zone de texte.
fn selectable(f: &mut Frame, row: Rect, focused: bool) -> Rect {
    if focused {
        f.render_widget(Block::new().style(Style::new().bg(RAISED)), row);
        f.render_widget(Span::styled("┃", fg(ORIGIN)), Rect { width: 1, ..row });
    }
    Rect {
        x: row.x + 3,
        width: row.width.saturating_sub(5),
        ..row
    }
}

fn part_row(f: &mut Frame, row: Rect, app: &App, part: Part, view: &mut View) {
    let focused = app.field == Field::Part(part);
    let checked = app.parts[part as usize];
    let inner = selectable(f, row, focused);

    let tick = if checked {
        Span::styled(" ✓ ", bold(ORIGIN).bg(LINE))
    } else {
        Span::styled("   ", Style::new().bg(if focused { LINE } else { SURFACE }))
    };
    let label = Span::styled(
        format!("  {}", part.label()),
        if focused {
            bold(TEXT)
        } else {
            fg(if checked { TEXT } else { FAINT })
        },
    );
    let amount = app
        .source()
        .map(|s| text::count(part.available(s), part.unit()))
        .unwrap_or_default();
    let right = vec![Span::styled(
        amount,
        fg(if checked { MUTED } else { FAINT }),
    )];
    f.render_widget(split_line(vec![tick, label], right, inner.width), inner);
    view.zone(row, Action::Use(Field::Part(part)));
}

fn sites_row(f: &mut Frame, row: Rect, app: &App, view: &mut View) {
    let focused = app.field == Field::Sites;
    let inner = selectable(f, row, focused);
    let label = Span::styled("Sites", if focused { bold(TEXT) } else { fg(TEXT) });
    f.render_widget(label, inner);

    let mut field = Rect {
        x: inner.x + 9,
        width: inner.width.saturating_sub(9),
        ..inner
    };
    if app.editing_sites {
        field.width = row.right() - field.x;
        // Une case de marge de chaque côté, et une pour le curseur.
        let shown = text::clip_start(&app.sites_text, field.width.saturating_sub(3) as usize);
        let cursor = field.x + 1 + text::width(&shown) as u16;
        f.render_widget(Block::new().style(Style::new().bg(WELL)), field);
        let line = if app.sites_text.is_empty() {
            Line::styled(" exemple.fr, autre-site.com", fg(FAINT))
        } else {
            Line::styled(format!(" {shown}"), fg(TEXT))
        };
        f.render_widget(line, field);
        f.set_cursor_position(Position::new(cursor, field.y));
    } else {
        let value = if app.sites_text.is_empty() {
            "tous"
        } else {
            &app.sites_text
        };
        let value = text::clip(value, field.width as usize);
        f.render_widget(
            split_line(
                Vec::new(),
                vec![Span::styled(value, fg(MUTED))],
                field.width,
            ),
            field,
        );
    }
    view.zone(row, Action::Use(Field::Sites));
}
