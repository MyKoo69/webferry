//! Étape 3 : avancement.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::{Flow, draw_button, part_rows, split_line};
use crate::tui::app::{Action, App, View};
use crate::tui::run::Run;
use crate::tui::text;
use crate::tui::theme::*;

pub fn draw(f: &mut Frame, mut flow: Flow, app: &App, run: &Run, view: &mut View) {
    flow.hold_buttons();
    let title = match (run.cancelling, run.plan.dry_run) {
        (true, _) => "Annulation en cours…".to_string(),
        (_, true) => "Test en cours, rien n’est modifié".to_string(),
        _ => format!("Transfert vers {}", text::target_name(&run.plan.target)),
    };
    let percent = format!("{} %", (run.shown * 100.0).round() as u64);
    let row = flow.take(1);
    let (left, right) = (
        vec![Span::styled(title, bold(TEXT))],
        vec![Span::styled(percent, bold(dawn(run.shown)))],
    );
    f.render_widget(split_line(left, right, row.width), row);
    flow.gap(0, 1);
    bar(f, flow.take(1), run.shown);
    flow.gap(1, 2);
    part_rows(f, &mut flow, app, run);
    flow.gap(1, 2);

    let row = flow.take(1);
    if !run.snap.current_origin.is_empty() {
        let site = text::site_name(&run.snap.current_origin).trim_start_matches('.');
        let site = text::clip(site, row.width.saturating_sub(16) as usize);
        let line = Line::from(vec![
            Span::styled("En ce moment  ", fg(FAINT)),
            Span::styled(site, fg(MUTED)),
        ]);
        f.render_widget(line, row);
    }
    flow.gap(1, 1);
    let area = flow.take_buttons();
    draw_button(
        f,
        area,
        "Annuler",
        false,
        run.cancelling,
        || Action::Cancel,
        view,
    );
}

/// Barre au huitième de case près, qui passe de l'abricot au bleu ciel.
fn bar(f: &mut Frame, area: Rect, ratio: f64) {
    const EIGHTHS: [&str; 8] = [" ", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let filled = (ratio.clamp(0.0, 1.0) * f64::from(area.width) * 8.0).round() as usize;
    let spans: Vec<Span> = (0..area.width as usize)
        .map(|i| {
            let color = dawn(i as f64 / f64::from(area.width.max(2) - 1));
            match filled.saturating_sub(i * 8) {
                n @ 0..=7 => Span::styled(EIGHTHS[n], Style::new().fg(color).bg(LINE)),
                // Un fond coloré plutôt qu'un bloc plein : aucune police n'y laisse de jour.
                _ => Span::styled(" ", Style::new().bg(color)),
            }
        })
        .collect();
    f.render_widget(Line::from(spans), area);
}
