//! « Explorer mes données » : sites, éléments, contenu, de gauche à droite.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::{scrollbar, split_line};
use crate::tui::app::{Action, App, View};
use crate::tui::explore::{Column, ITEM_LIMIT};
use crate::tui::text;
use crate::tui::theme::*;
use crate::tui::value_fmt::{byte_lines, content_lines, item_label};

/// Largeur à partir de laquelle les trois colonnes tiennent ensemble.
const THREE_COLUMNS: u16 = 104;
const GUTTER: u16 = 3;

pub fn draw(f: &mut Frame, area: Rect, app: &App, view: &mut View) {
    let x = &app.explore;
    let title = Line::from(vec![
        Span::styled("Données hors ligne", bold(TEXT)),
        Span::styled("  ce que chaque site garde sur ton PC", fg(MUTED)),
    ]);
    f.render_widget(title, Rect { height: 1, ..area });
    let body = Rect {
        y: area.y + 2,
        height: area.height.saturating_sub(3),
        ..area
    };

    if x.sites.is_empty() {
        let message = "Aucun site n’a enregistré de données hors ligne dans ce navigateur.";
        f.render_widget(Line::styled(message, fg(MUTED)), Rect { height: 1, ..body });
        return;
    }

    if body.width >= THREE_COLUMNS {
        let side = (body.width / 4).min(36);
        let sites = Rect {
            width: side,
            ..body
        };
        let items = Rect {
            x: sites.right() + GUTTER,
            width: side,
            ..body
        };
        let left = side * 2 + GUTTER * 2;
        let content = Rect {
            x: body.x + left,
            width: body.width - left,
            ..body
        };
        draw_sites(f, sites, app, view);
        draw_items(f, items, app, view);
        draw_content(f, content, app, view);
    } else {
        // Deux colonnes à la fois : celle qu'on parcourt et sa voisine.
        let side = body.width * 2 / 5;
        let left = Rect {
            width: side,
            ..body
        };
        let right = Rect {
            x: left.right() + GUTTER,
            width: body.width - side - GUTTER,
            ..body
        };
        if x.column == Column::Sites {
            draw_sites(f, left, app, view);
            draw_items(f, right, app, view);
        } else {
            draw_items(f, left, app, view);
            draw_content(f, right, app, view);
        }
    }
}

/// Titre souligné d'une colonne ; renvoie la place qui reste dessous.
fn heading(f: &mut Frame, area: Rect, title: &str, note: String, focused: bool) -> Rect {
    let title = text::clip(
        title,
        (area.width as usize).saturating_sub(text::width(&note) + 1),
    );
    let left = vec![Span::styled(
        title,
        if focused { bold(TEXT) } else { fg(MUTED) },
    )];
    f.render_widget(
        split_line(left, vec![Span::styled(note, fg(FAINT))], area.width),
        Rect { height: 1, ..area },
    );
    let rule = if focused {
        ("━", ORIGIN)
    } else {
        ("─", LINE)
    };
    f.render_widget(
        Span::styled(rule.0.repeat(area.width as usize), fg(rule.1)),
        Rect {
            y: area.y + 1,
            height: 1,
            ..area
        },
    );
    Rect {
        y: area.y + 2,
        height: area.height.saturating_sub(2),
        ..area
    }
}

struct Selection {
    len: usize,
    selected: usize,
    focused: bool,
}

/// Liste dont la sélection reste visible. Chaque ligne a un texte et une note optionnelle.
fn list(
    f: &mut Frame,
    area: Rect,
    Selection {
        len,
        selected,
        focused,
    }: Selection,
    row: impl Fn(usize) -> (String, String),
    action: impl Fn(usize) -> Action,
    view: &mut View,
) {
    let height = area.height as usize;
    let first = selected
        .saturating_sub(height / 2)
        .min(len.saturating_sub(height));
    for (line, i) in (first..len.min(first + height)).enumerate() {
        let zone = Rect {
            y: area.y + line as u16,
            height: 1,
            ..area
        };
        let (label, note) = row(i);
        let is_selected = i == selected;
        if is_selected {
            f.render_widget(
                Block::new().style(Style::new().bg(if focused { RAISED } else { SURFACE })),
                zone,
            );
        }
        let room = (area.width as usize).saturating_sub(4);
        let note = text::clip(&note, room / 3);
        let label = text::clip(&label, room.saturating_sub(text::width(&note)));
        let left = vec![
            Span::styled(if is_selected && focused { "┃ " } else { "  " }, fg(ORIGIN)),
            Span::styled(label, fg(if is_selected { TEXT } else { MUTED })),
        ];
        let width = area.width.saturating_sub(1);
        f.render_widget(
            split_line(left, vec![Span::styled(note, fg(FAINT))], width),
            zone,
        );
        view.zone(zone, action(i));
    }
    let max = len.saturating_sub(height) as u16;
    scrollbar(
        f,
        area,
        first as u16,
        max,
        if focused { ORIGIN } else { FAINT },
    );
}

fn draw_sites(f: &mut Frame, area: Rect, app: &App, view: &mut View) {
    let x = &app.explore;
    let focused = x.column == Column::Sites;
    view.zone(area, Action::FocusColumn(Column::Sites));
    let mut below = heading(
        f,
        area,
        "Sites",
        text::number(x.matches.len() as u64),
        focused,
    );

    if x.searching || !x.query.is_empty() {
        let field = Rect { height: 1, ..below };
        let shown = text::clip_start(&x.query, field.width.saturating_sub(4) as usize);
        f.render_widget(Block::new().style(Style::new().bg(SURFACE)), field);
        let line = Line::from(vec![
            Span::styled("/ ", bold(ORIGIN)),
            Span::styled(shown.clone(), fg(TEXT)),
        ]);
        f.render_widget(line, field);
        if x.searching {
            f.set_cursor_position(Position::new(
                field.x + 2 + text::width(&shown) as u16,
                field.y,
            ));
        }
        view.zone(field, Action::Search);
        below = Rect {
            y: below.y + 1,
            height: below.height.saturating_sub(1),
            ..below
        };
    }
    if x.matches.is_empty() {
        f.render_widget(
            Line::styled("Aucun site trouvé", fg(MUTED)),
            Rect { height: 1, ..below },
        );
        return;
    }
    let row = |i: usize| {
        let site = &x.sites[x.matches[i]];
        let bases = if x.show_bytes {
            text::count(site.db_count as u64, "base")
        } else {
            String::new()
        };
        (text::site_name(&site.origin).to_string(), bases)
    };
    let selection = Selection {
        len: x.matches.len(),
        selected: x.site,
        focused,
    };
    list(f, below, selection, row, Action::SelectSite, view);
}

fn draw_items(f: &mut Frame, area: Rect, app: &App, view: &mut View) {
    let x = &app.explore;
    let focused = x.column == Column::Items;
    view.zone(area, Action::FocusColumn(Column::Items));
    let note = match x.items.len() {
        0 => String::new(),
        n if n >= ITEM_LIMIT => format!("{ITEM_LIMIT} et plus"),
        n => n.to_string(),
    };
    let title = if x.column == Column::Sites {
        "Éléments".to_string()
    } else {
        x.title()
    };
    let below = heading(f, area, &title, note, focused);
    if x.items.is_empty() {
        let message = if x.loading {
            "Lecture…"
        } else if x.current_site().is_some() {
            "Ce site n’a rien enregistré"
        } else {
            ""
        };
        f.render_widget(
            Line::styled(message, fg(MUTED)),
            Rect { height: 1, ..below },
        );
        return;
    }
    let row = |i: usize| {
        (
            item_label(&x.items[i]),
            text::printable(&x.items[i].store_name),
        )
    };
    let selection = Selection {
        len: x.items.len(),
        selected: x.item,
        focused,
    };
    list(f, below, selection, row, Action::SelectItem, view);
}

fn draw_content(f: &mut Frame, area: Rect, app: &App, view: &mut View) {
    let x = &app.explore;
    let focused = x.column == Column::Content;
    view.zone(area, Action::FocusColumn(Column::Content));
    let title = if x.show_bytes {
        "Vue technique"
    } else {
        "Contenu"
    };
    let below = heading(f, area, title, String::new(), focused);
    let Some(record) = x.current_item() else {
        return;
    };

    let width = below.width.saturating_sub(2) as usize;
    let lines = if x.show_bytes {
        byte_lines(record, width)
    } else {
        content_lines(record, width)
    };
    view.max_scroll = (lines.len() as u16).saturating_sub(below.height);
    let scroll = x.scroll.min(view.max_scroll);
    f.render_widget(
        Paragraph::new(lines).scroll((scroll, 0)),
        Rect {
            width: width as u16,
            ..below
        },
    );
    scrollbar(
        f,
        below,
        scroll,
        view.max_scroll,
        if focused { ORIGIN } else { FAINT },
    );
}
