//! Étape 4 : bilan, y compris ce qui n'a pas marché.

use ratatui::Frame;

use super::{Flow, buttons, notice, paragraph, part_rows};
use crate::tui::app::{App, View};
use crate::tui::run::{Outcome, Run};
use crate::tui::text;
use crate::tui::theme::*;

pub fn draw(f: &mut Frame, mut flow: Flow, app: &App, run: &Run, view: &mut View) {
    let outcome = run.outcome();
    let target = &run.plan.target;
    let name = text::target_name(target);
    let test = run.plan.dry_run;

    let incomplete = run.snap.idb_failed > 0;
    let (icon, color, title) = match outcome {
        Outcome::TestPassed if incomplete => (
            "!",
            WARN,
            "Le test est bon, sauf quelques éléments illisibles",
        ),
        Outcome::Success if incomplete => (
            "!",
            WARN,
            "Transfert terminé, sauf quelques éléments illisibles",
        ),
        Outcome::TestPassed => ("✓", GOOD, "Le test est bon, rien n’a été modifié"),
        Outcome::Success => ("✓", GOOD, "Transfert terminé"),
        Outcome::Partial if test => ("!", WARN, "Test terminé, une partie ne passera pas"),
        Outcome::Partial => ("!", WARN, "Transfert terminé, mais pas en entier"),
        Outcome::Failed if test => ("✕", BAD, "Le test a échoué"),
        Outcome::Failed => ("✕", BAD, "Le transfert a échoué"),
        Outcome::Cancelled if test => ("–", WARN, "Test annulé, rien n’a été modifié"),
        Outcome::Cancelled => ("–", WARN, "Transfert annulé"),
        Outcome::Empty => ("!", WARN, "Rien à copier"),
        Outcome::Crashed => ("✕", BAD, "Le transfert s’est arrêté tout seul"),
    };
    flow.hold_buttons();
    notice(f, &mut flow, (icon, color), title, bold(color));

    let advice = match outcome {
        Outcome::TestPassed => format!("Tu peux lancer le transfert vers {name}."),
        Outcome::Success | Outcome::Partial if !test && target.is_sandbox => {
            let path = target.user_data_dir.display().to_string();
            format!(
                "Le résultat est dans {}",
                text::clip_start(&path, flow.area.width.saturating_sub(25) as usize)
            )
        }
        Outcome::Success => format!("Ouvre {name}, tes données t’attendent."),
        Outcome::Cancelled if !test => "Ce qui était déjà copié reste en place.".to_string(),
        Outcome::Empty if !run.plan.sites.is_empty() => {
            format!("Aucune donnée trouvée pour {}.", run.plan.sites.join(", "))
        }
        Outcome::Empty => format!("{} n’a rien à transférer.", run.plan.source.browser),
        Outcome::Crashed => {
            "Une erreur inattendue s’est produite. Appuie sur J pour voir le détail.".to_string()
        }
        _ => String::new(),
    };
    if !advice.is_empty() {
        paragraph(f, &mut flow, &advice, fg(MUTED), 3);
    }
    flow.gap(1, 2);

    if outcome != Outcome::Empty {
        part_rows(f, &mut flow, app, run);
        let skipped = [
            (
                run.snap.idb_failed,
                "élément illisible, ignoré",
                "éléments illisibles, ignorés",
            ),
            (
                run.snap.idb_unclonable,
                "élément propre à Firefox, impossible à copier",
                "éléments propres à Firefox, impossibles à copier",
            ),
        ];
        for (n, one, many) in skipped {
            if n > 0 {
                let line = format!("{} {}", text::number(n), if n == 1 { one } else { many });
                paragraph(f, &mut flow, &line, fg(MUTED), 3);
            }
        }
        if run.snap.bytes_out > 0 {
            flow.gap(0, 1);
            let verb = if test { "analysés" } else { "écrits" };
            let (size, time) = (
                text::size(run.snap.bytes_out),
                text::duration(run.snap.elapsed_sec),
            );
            paragraph(
                f,
                &mut flow,
                &format!("{size} {verb} en {time}"),
                fg(FAINT),
                0,
            );
        }
        flow.gap(1, 1);
    }
    buttons(f, &mut flow, app, None, view);
}
