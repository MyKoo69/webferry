//! Palette « aube » : l'abricot est ce qu'on quitte, le bleu ciel est là où on va.
//!
//! Le vert, le jaune et le rouge sont réservés aux états (réussi, attention, erreur) et ne servent
//! jamais de décoration.

use ratatui::style::{Color, Modifier, Style};

/// Fond général, bleu ardoise.
pub const GROUND: Color = Color::Rgb(27, 36, 48);
/// Surface posée sur le fond (cartes, fenêtres, champs).
pub const SURFACE: Color = Color::Rgb(37, 49, 65);
/// Surface de l'élément sélectionné.
pub const RAISED: Color = Color::Rgb(52, 69, 91);
/// Creux d'un champ en cours de saisie.
pub const WELL: Color = Color::Rgb(18, 25, 34);
/// Traits et parties vides des barres.
pub const LINE: Color = Color::Rgb(63, 80, 102);

pub const TEXT: Color = Color::Rgb(241, 233, 219);
pub const MUTED: Color = Color::Rgb(163, 176, 191);
pub const FAINT: Color = Color::Rgb(117, 134, 155);

/// Abricot : le navigateur de départ, et tout ce qui est sélectionné.
pub const ORIGIN: Color = Color::Rgb(255, 174, 112);
/// Bleu ciel : le navigateur d'arrivée.
pub const DEST: Color = Color::Rgb(124, 192, 240);

pub const GOOD: Color = Color::Rgb(143, 211, 160);
pub const WARN: Color = Color::Rgb(242, 209, 107);
pub const BAD: Color = Color::Rgb(246, 118, 132);

const DAWN: [(f64, f64, f64); 3] = [
    (255.0, 174.0, 112.0),
    (246.0, 226.0, 198.0),
    (124.0, 192.0, 240.0),
];

/// Couleur du trajet à la position `t` (0 = départ, 1 = arrivée).
pub fn dawn(t: f64) -> Color {
    let t = t.clamp(0.0, 1.0) * 2.0;
    let (a, b, k) = if t < 1.0 {
        (DAWN[0], DAWN[1], t)
    } else {
        (DAWN[1], DAWN[2], t - 1.0)
    };
    let mix = |x: f64, y: f64| (x + (y - x) * k).round() as u8;
    Color::Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// Rapproche une couleur du fond, pour ce qui passe derrière une fenêtre.
pub fn faded(color: Color) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(gr, gg, gb)) = (color, GROUND) else {
        return color;
    };
    let mix = |c: u8, ground: u8| ((u16::from(c) + 3 * u16::from(ground)) / 4) as u8;
    Color::Rgb(mix(r, gr), mix(g, gg), mix(b, gb))
}

pub fn fg(color: Color) -> Style {
    Style::default().fg(color)
}

pub fn bold(color: Color) -> Style {
    fg(color).add_modifier(Modifier::BOLD)
}
