//! Dessin de l'interface : cadre commun (en-tête, étapes, raccourcis) et pièces réutilisables.

mod choose;
mod done;
mod explore;
mod overlay;
mod review;
mod running;
#[cfg(test)]
mod tests;

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::app::{Action, App, Button, Overlay, Screen, View};
use super::run::{Outcome, Part, PartState, Run};
use super::text;
use super::theme::*;

const MIN_WIDTH: u16 = 62;
const MIN_HEIGHT: u16 = 17;
/// À partir de cette hauteur, on laisse une marge en haut et en bas.
const MARGIN_HEIGHT: u16 = 22;
/// À partir de cette hauteur, on aère toute la mise en page.
const ROOMY_HEIGHT: u16 = 27;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn draw(f: &mut Frame, app: &App) -> View {
    let mut view = View::default();
    let screen = f.area();
    f.render_widget(Block::new().style(Style::new().bg(GROUND).fg(TEXT)), screen);

    if screen.width < MIN_WIDTH || screen.height < MIN_HEIGHT {
        let message = format!("Agrandis un peu la fenêtre\n(au moins {MIN_WIDTH} × {MIN_HEIGHT})");
        let area = Rect {
            y: screen.height.saturating_sub(2) / 2,
            height: screen.height.min(2),
            ..screen
        };
        f.render_widget(
            Paragraph::new(message).alignment(Alignment::Center),
            area.intersection(screen),
        );
        return view;
    }

    let max_width = if app.screen == Screen::Explore {
        156
    } else {
        72
    };
    let width = (screen.width - 4).min(max_width);
    let roomy = screen.height >= ROOMY_HEIGHT;
    let margin = u16::from(screen.height >= MARGIN_HEIGHT);
    let page = Rect {
        x: (screen.width - width) / 2,
        y: margin,
        width,
        height: screen.height - 2 * margin,
    };
    let mut flow = Flow {
        area: Rect {
            height: page.height - 2 + margin,
            ..page
        },
        roomy,
    };

    header(f, flow.take(1), app);
    flow.take(margin);
    match app.screen {
        Screen::Explore => {}
        _ => {
            stepper(f, flow.take(1), app);
            flow.gap(1, 2);
        }
    }
    match (app.screen, &app.run) {
        (Screen::Choose, _) => choose::draw(f, flow, app, &mut view),
        (Screen::Review, _) => review::draw(f, flow, app, &mut view),
        (Screen::Running, Some(run)) => running::draw(f, flow, app, run, &mut view),
        (Screen::Done, Some(run)) => done::draw(f, flow, app, run, &mut view),
        (Screen::Explore, _) => explore::draw(f, flow.area, app, &mut view),
        (Screen::Running | Screen::Done, None) => {}
    }

    let footer = Rect {
        y: page.bottom() - 1,
        height: 1,
        ..page
    };
    hints(f, footer, &screen_hints(app), &mut view);
    if let Some(kind) = app.overlay {
        overlay::draw(f, kind, app, &mut view);
    }
    view
}

/// Empile des blocs de haut en bas, avec plus ou moins d'air selon la place.
struct Flow {
    area: Rect,
    roomy: bool,
}

impl Flow {
    fn take(&mut self, height: u16) -> Rect {
        let height = height.min(self.area.height);
        let taken = Rect {
            height,
            ..self.area
        };
        self.area.y += height;
        self.area.height -= height;
        taken
    }

    fn gap(&mut self, tight: u16, roomy: u16) {
        self.take(if self.roomy { roomy } else { tight });
    }

    fn button_height(&self) -> u16 {
        if self.roomy { 3 } else { 1 }
    }

    /// Met de côté la place des boutons : un texte long est coupé, jamais les boutons.
    fn hold_buttons(&mut self) {
        self.area.height -= self.button_height().min(self.area.height);
    }

    /// Rend la place mise de côté et la réserve aux boutons.
    fn take_buttons(&mut self) -> Rect {
        let height = self.button_height();
        self.area.height += height;
        self.take(height)
    }
}

fn header(f: &mut Frame, area: Rect, app: &App) {
    let brand = vec![
        Span::styled("gecko", bold(ORIGIN)),
        Span::styled("2", fg(MUTED)),
        Span::styled("blink", bold(DEST)),
    ];
    let right = match (app.screen, app.source(), app.target()) {
        (Screen::Choose | Screen::Explore, ..) => Vec::new(),
        (_, Some(source), Some(target)) => vec![
            Span::styled(source.browser.clone(), fg(ORIGIN)),
            Span::styled(" vers ", fg(MUTED)),
            Span::styled(text::target_name(target).to_string(), fg(DEST)),
        ],
        _ => Vec::new(),
    };
    f.render_widget(split_line(brand, right, area.width), area);
}

/// Les quatre étapes ; le trait se colore au fil du trajet.
fn stepper(f: &mut Frame, area: Rect, app: &App) {
    const STEPS: [&str; 4] = ["Choisir", "Vérifier", "Transférer", "Terminé"];
    // Un test fait partie de la vérification : l'étape ne change qu'avec un vrai transfert.
    let testing = app.run.as_ref().is_some_and(|r| r.plan.dry_run);
    let current = match app.screen {
        Screen::Choose | Screen::Explore => 0,
        Screen::Running | Screen::Done if testing => 1,
        Screen::Review => 1,
        Screen::Running => 2,
        // Un transfert raté ou annulé n'est pas arrivé au bout du trajet.
        Screen::Done => match app.run.as_ref().map(Run::outcome) {
            Some(Outcome::Success | Outcome::Partial) => 3,
            _ => 2,
        },
    };
    let labels: usize = STEPS.iter().map(|s| text::width(s)).sum();
    let track = (area.width as usize).saturating_sub(labels + 6);
    let total = area.width.max(1) as f64;

    let mut spans = Vec::new();
    let mut x = 0;
    for (i, step) in STEPS.iter().enumerate() {
        let style = match i.cmp(&current) {
            std::cmp::Ordering::Less => fg(MUTED),
            std::cmp::Ordering::Equal => bold(dawn(i as f64 / 3.0)),
            std::cmp::Ordering::Greater => fg(FAINT),
        };
        spans.push(Span::styled(*step, style));
        x += text::width(step);
        if i == STEPS.len() - 1 {
            break;
        }
        // Les restes de la division vont aux premiers traits, pour finir pile au bord droit.
        let len = track / 3 + usize::from(i < track % 3);
        spans.push(Span::raw(" "));
        for k in 0..len {
            let color = if i < current {
                dawn((x + 1 + k) as f64 / total)
            } else {
                LINE
            };
            spans.push(Span::styled(if i < current { "━" } else { "─" }, fg(color)));
        }
        spans.push(Span::raw(" "));
        x += len + 2;
    }
    f.render_widget(Line::from(spans), area);
}

type Hint = (&'static str, &'static str, Option<Action>);

fn screen_hints(app: &App) -> Vec<Hint> {
    const HELP: Hint = ("?", "aide", Some(Action::Open(Overlay::Help)));
    const BACK: Hint = ("Échap", "retour", Some(Action::Back));
    const QUIT: Hint = ("Q", "quitter", Some(Action::Quit));
    const JOURNAL: Hint = ("J", "journal", Some(Action::Open(Overlay::Journal)));
    const EXPLORE: Hint = ("E", "mes données", Some(Action::OpenExplore));

    if app.overlay.is_some() {
        return Vec::new();
    }
    if app.is_typing() {
        return vec![("Entrée", "valider", None), ("Échap", "annuler", None)];
    }
    match app.screen {
        Screen::Choose if app.source().is_none() || app.target().is_none() => {
            vec![
                ("R", "chercher à nouveau", Some(Action::Refresh)),
                HELP,
                QUIT,
            ]
        }
        Screen::Choose => vec![
            ("↑↓", "se déplacer", None),
            ("Entrée", "valider", None),
            EXPLORE,
            HELP,
            QUIT,
        ],
        Screen::Review => vec![
            ("←→", "choisir", None),
            ("Entrée", "valider", None),
            BACK,
            HELP,
            QUIT,
        ],
        Screen::Running => vec![("Échap", "annuler", Some(Action::Cancel)), JOURNAL],
        Screen::Done => vec![
            ("←→", "choisir", None),
            ("Entrée", "valider", None),
            EXPLORE,
            JOURNAL,
            QUIT,
        ],
        Screen::Explore => vec![
            ("↑↓←→", "se déplacer", None),
            ("/", "chercher", Some(Action::Search)),
            (
                "T",
                if app.explore.show_bytes {
                    "vue simple"
                } else {
                    "vue technique"
                },
                Some(Action::ToggleBytes),
            ),
            BACK,
            HELP,
        ],
    }
}

fn hints(f: &mut Frame, area: Rect, mut hints: &[Hint], view: &mut View) {
    // Si tout ne tient pas, on retire d'abord les flèches, que tout le monde devine.
    let width = |hints: &[Hint]| -> usize {
        hints
            .iter()
            .map(|(key, label, _)| text::width(key) + text::width(label) + 4)
            .sum()
    };
    while width(hints) > area.width as usize + 3 {
        hints = &hints[1..];
    }
    let mut x = area.x;
    for (key, label, action) in hints {
        let line = Line::from(vec![
            Span::styled(*key, bold(TEXT)),
            Span::styled(format!(" {label}"), fg(MUTED)),
        ]);
        let zone = Rect {
            x,
            width: line.width() as u16,
            ..area
        };
        x += zone.width + 3;
        f.render_widget(line, zone);
        if let Some(action) = action {
            view.zone(zone, *action);
        }
    }
}

/// Une ligne avec du texte à gauche et à droite.
fn split_line(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: u16) -> Line<'static> {
    let used: usize = left.iter().chain(&right).map(Span::width).sum();
    let mut spans = left;
    spans.push(Span::raw(" ".repeat((width as usize).saturating_sub(used))));
    spans.extend(right);
    Line::from(spans)
}

/// Boutons côte à côte, à la place gardée par [`Flow::hold_buttons`]. `disabled` grise celui qu'on ne peut pas encore utiliser.
fn buttons(f: &mut Frame, flow: &mut Flow, app: &App, disabled: Option<Button>, view: &mut View) {
    let area = flow.take_buttons();
    let mut x = area.x;
    for (i, button) in app.buttons().iter().enumerate() {
        let selected = app.button == i;
        x += draw_button(
            f,
            Rect { x, ..area },
            button.label(),
            selected,
            disabled == Some(*button),
            || Action::Press(*button),
            view,
        ) + 2;
    }
}

/// Dessine un bouton au début de `area` et renvoie sa largeur.
fn draw_button(
    f: &mut Frame,
    area: Rect,
    label: &str,
    selected: bool,
    disabled: bool,
    action: impl Fn() -> Action,
    view: &mut View,
) -> u16 {
    let width = text::width(label) as u16 + 6;
    let area = Rect { width, ..area }.intersection(f.area());
    let (back, style) = match (selected, disabled) {
        (true, false) => (ORIGIN, bold(GROUND)),
        (true, true) => (RAISED, fg(MUTED)),
        (false, false) => (SURFACE, fg(TEXT)),
        (false, true) => (SURFACE, fg(FAINT)),
    };
    let middle = Rect {
        y: area.y + area.height / 2,
        height: area.height.min(1),
        ..area
    };
    if area.height == 3 {
        // Demi-blocs en haut et en bas : le bouton paraît haut de deux lignes et centré.
        let edge = |c: &str| Span::styled(c.repeat(area.width as usize), fg(back));
        f.render_widget(edge("▄"), Rect { height: 1, ..area });
        f.render_widget(
            edge("▀"),
            Rect {
                y: area.y + 2,
                height: 1,
                ..area
            },
        );
    }
    f.render_widget(
        Line::styled(format!("   {label}   "), style.bg(back)),
        middle,
    );
    view.zone(area, action());
    width
}

/// L'avancement ou le bilan de chaque partie du transfert.
fn part_rows(f: &mut Frame, flow: &mut Flow, app: &App, run: &Run) {
    for part in run.plan.chosen() {
        let state = run.state(part);
        let amount = text::count(run.copied(part), part.unit());
        let (icon, color, value) = match &state {
            PartState::Waiting => ("·", FAINT, "en attente".to_string()),
            PartState::Working => (SPINNER[app.tick % SPINNER.len()], DEST, amount),
            PartState::Done => ("✓", GOOD, amount),
            PartState::Stopped => ("–", WARN, "interrompu".to_string()),
            PartState::Failed(_) => ("✕", BAD, "échec".to_string()),
        };
        let label_color = if state == PartState::Waiting {
            FAINT
        } else {
            TEXT
        };
        let value_color = if matches!(state, PartState::Done | PartState::Working) {
            TEXT
        } else {
            color
        };
        let row = flow.take(1);
        let left = vec![
            Span::styled(format!("{icon}  "), bold(color)),
            Span::styled(part.label(), fg(label_color)),
        ];
        f.render_widget(
            split_line(left, vec![Span::styled(value, fg(value_color))], row.width),
            row,
        );
        if let PartState::Failed(reason) = state {
            paragraph(f, flow, &reason, fg(BAD), 3);
        } else if part == Part::Cookies && run.expired > 0 {
            let s = if run.expired > 1 { "s" } else { "" };
            let note = format!("{} périmé{s}, laissé{s} de côté", text::number(run.expired));
            paragraph(f, flow, &note, fg(MUTED), 3);
        }
        flow.gap(0, u16::from(part != Part::Offline));
    }
}

/// Un texte replié à la largeur disponible.
fn paragraph(f: &mut Frame, flow: &mut Flow, content: &str, style: Style, indent: u16) {
    let width = flow.area.width.saturating_sub(indent);
    for line in text::wrap(content, width as usize) {
        let row = flow.take(1);
        f.render_widget(
            Line::styled(line, style),
            Rect {
                x: row.x + indent,
                width,
                ..row
            },
        );
    }
}

/// Un message précédé d'un symbole ; les lignes suivantes s'alignent sur le texte.
fn notice(
    f: &mut Frame,
    flow: &mut Flow,
    (icon, color): (&'static str, Color),
    content: &str,
    style: Style,
) {
    let first = Rect {
        width: 1,
        height: flow.area.height.min(1),
        ..flow.area
    };
    f.render_widget(Span::styled(icon, bold(color)), first);
    paragraph(f, flow, content, style, 3);
}

/// Repère de défilement au bord droit, seulement s'il y a quelque chose à faire défiler.
fn scrollbar(f: &mut Frame, area: Rect, scroll: u16, max: u16, color: Color) {
    if max == 0 || area.is_empty() {
        return;
    }
    let page = area.height as u32;
    let size = (page * page / (page + u32::from(max))).max(1) as u16;
    let top = (u32::from(area.height - size) * u32::from(scroll.min(max)) / u32::from(max)) as u16;
    for i in 0..area.height {
        let thumb = (top..top + size).contains(&i);
        let cell = Rect {
            x: area.right() - 1,
            y: area.y + i,
            width: 1,
            height: 1,
        };
        f.render_widget(
            Span::styled(
                if thumb { "┃" } else { "│" },
                fg(if thumb { color } else { LINE }),
            ),
            cell,
        );
    }
}
