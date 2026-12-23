//! Étape 2 : résumé, mise en garde, puis test ou transfert.

use ratatui::Frame;
use ratatui::text::Span;

use super::{Flow, buttons, notice, paragraph, split_line};
use crate::tui::app::{App, Button, View};
use crate::tui::run::Part;
use crate::tui::text;
use crate::tui::theme::*;

pub fn draw(f: &mut Frame, mut flow: Flow, app: &App, view: &mut View) {
    let (Some(source), Some(target)) = (app.source(), app.target()) else {
        return;
    };
    let name = text::target_name(target);

    flow.hold_buttons();
    paragraph(f, &mut flow, "Voici ce qui va être copié", bold(TEXT), 0);
    flow.gap(0, 1);
    for part in Part::ALL.into_iter().filter(|p| app.parts[*p as usize]) {
        let mut amount = text::count(part.available(source), part.unit());
        if !app.sites_text.is_empty() && part.available(source) > 0 {
            // Le nombre exact pour les sites choisis n'est connu qu'après un test.
            amount.insert_str(0, "jusqu’à ");
        }
        let row = flow.take(1);
        let left = vec![Span::styled(part.label(), fg(TEXT))];
        f.render_widget(
            split_line(left, vec![Span::styled(amount, fg(MUTED))], row.width),
            row,
        );
    }
    if !app.sites_text.is_empty() {
        let row = flow.take(1);
        let sites = text::clip(&app.sites_text, row.width.saturating_sub(20) as usize);
        let left = vec![Span::styled("Seulement ces sites", fg(TEXT))];
        f.render_widget(
            split_line(left, vec![Span::styled(sites, fg(DEST))], row.width),
            row,
        );
    }
    flow.gap(1, 2);

    if target.is_sandbox {
        notice(
            f,
            &mut flow,
            ("✓", GOOD),
            "Tes navigateurs ne seront pas touchés.",
            fg(TEXT),
        );
        let path = target.user_data_dir.display().to_string();
        let path = text::clip_start(&path, flow.area.width.saturating_sub(3) as usize);
        paragraph(f, &mut flow, &path, fg(FAINT), 3);
    } else if app.target_open {
        let message = format!("{name} est ouvert. Ferme-le pour pouvoir transférer.");
        notice(f, &mut flow, ("!", WARN), &message, bold(WARN));
        paragraph(
            f,
            &mut flow,
            "Regarde aussi près de l’horloge, en bas à droite.",
            fg(MUTED),
            3,
        );
    } else {
        notice(
            f,
            &mut flow,
            ("✓", GOOD),
            &format!("{name} est fermé, tu peux transférer."),
            fg(TEXT),
        );
        let message =
            format!("Si {name} a déjà des données pour ces sites, elles seront remplacées.");
        notice(f, &mut flow, ("!", WARN), &message, fg(TEXT));
        paragraph(f, &mut flow, "Aucune sauvegarde n’est faite.", fg(MUTED), 3);
    }
    if app.source_open {
        let message = format!(
            "{} est ouvert. Ferme-le aussi pour tout copier.",
            source.browser
        );
        notice(f, &mut flow, ("!", WARN), &message, fg(TEXT));
    }
    flow.gap(1, 1);
    buttons(
        f,
        &mut flow,
        app,
        app.target_open.then_some(Button::Transfer),
        view,
    );
}
