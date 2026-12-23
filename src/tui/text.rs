//! Mots et nombres affichés à l'écran : tout ce qui transforme une donnée brute en français lisible.

use ratatui::text::Span;

use crate::ast::IdbKey;
use crate::pipeline::profiles::{SourceProfile, TargetProfile};

/// Largeur d'un texte en cases de terminal.
pub fn width(s: &str) -> usize {
    Span::raw(s).width()
}

/// Coupe `s` à `max` cases en ajoutant « … » si besoin.
pub fn clip(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = width(c.encode_utf8(&mut [0; 4]));
        if used + w > max - 1 {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// Comme [`clip`], mais garde la fin du texte (chemins de dossier, saisie en cours).
pub fn clip_start(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let reversed: String = s.chars().rev().collect();
    clip(&reversed, max).chars().rev().collect()
}

/// Découpe un texte en lignes d'au plus `max` cases, de préférence entre deux mots.
pub fn wrap(s: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut lines = Vec::new();
    for paragraph in s.split('\n') {
        let mut line = String::new();
        let mut used = 0;
        for word in paragraph.split_inclusive(' ') {
            let w = width(word);
            if used + width(word.trim_end()) > max && used > 0 {
                lines.push(std::mem::take(&mut line).trim_end().to_string());
                used = 0;
            }
            if w <= max {
                line.push_str(word);
                used += w;
                continue;
            }
            for c in word.chars() {
                let cw = width(c.encode_utf8(&mut [0; 4]));
                if used + cw > max {
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push(c);
                used += cw;
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines
}

/// Remplace les caractères de contrôle, qu'un site peut avoir enregistrés, par des espaces.
pub fn printable(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// `12430` devient `12 430`.
pub fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// `count(1, "site")` donne « 1 site », `count(3, "site")` donne « 3 sites ».
pub fn count(n: u64, noun: &str) -> String {
    match n {
        0 => format!("aucun {noun}"),
        1 => format!("1 {noun}"),
        _ => format!("{} {noun}s", number(n)),
    }
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["octets", "Ko", "Mo", "Go"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        return format!(
            "{} {}",
            number(bytes),
            if bytes < 2 { "octet" } else { UNITS[0] }
        );
    }
    let shown = if value < 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    format!("{} {}", shown.replace('.', ","), UNITS[unit])
}

pub fn duration(sec: f64) -> String {
    if sec < 1.0 {
        "moins d’une seconde".to_string()
    } else if sec < 60.0 {
        format!("{} s", sec.round() as u64)
    } else {
        let s = sec.round() as u64;
        format!("{} min {:02} s", s / 60, s % 60)
    }
}

/// Date lisible à partir de millisecondes depuis 1970.
pub fn date(ms: f64) -> String {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return "date invalide".to_string();
    }
    let secs = (ms / 1000.0).floor() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Calendrier grégorien à partir d'un nombre de jours (algorithme de Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{day:02}/{month:02}/{year} à {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Transforme la saisie « https://www.chatgpt.com/, claude.ai » en `["chatgpt.com", "claude.ai"]`.
pub fn parse_sites(input: &str) -> Vec<String> {
    let mut sites: Vec<String> = Vec::new();
    for raw in input.split([',', ';', ' ']) {
        let lower = raw.trim().to_lowercase();
        let host = lower
            .split_once("://")
            .map_or(lower.as_str(), |(_, rest)| rest);
        let host = host.split('/').next().unwrap_or("");
        let host = host.strip_prefix("www.").unwrap_or(host).trim_matches('.');
        if !host.is_empty() && !sites.iter().any(|s| s == host) {
            sites.push(host.to_string());
        }
    }
    sites
}

/// `https://chatgpt.com` devient `chatgpt.com`.
pub fn site_name(origin: &str) -> &str {
    origin.strip_prefix("https://").unwrap_or(origin)
}

/// Le nom de dossier d'un profil Firefox commence par un code aléatoire : on le retire.
pub fn source_profile(source: &SourceProfile) -> String {
    let name = source
        .name
        .split_once('.')
        .map_or(source.name.as_str(), |(_, rest)| rest);
    match name.to_lowercase().as_str() {
        "default-release" | "default (release)" => "profil principal".to_string(),
        _ => format!("profil {name}"),
    }
}

pub fn target_name(target: &TargetProfile) -> &str {
    if target.is_sandbox {
        "Dossier de test"
    } else {
        &target.browser
    }
}

pub fn target_profile(target: &TargetProfile) -> String {
    if target.is_sandbox {
        return "sans risque".to_string();
    }
    match target.profile_name.strip_prefix("Profile ") {
        Some(n) => format!("profil {n}"),
        None if target.profile_name == "Default" || target.profile_name.is_empty() => {
            "profil principal".to_string()
        }
        None => target.profile_name.clone(),
    }
}

/// Nom d'un élément enregistré par un site.
pub fn key_label(key: &IdbKey) -> String {
    match key {
        IdbKey::String(s) if s.trim().is_empty() => "(sans nom)".to_string(),
        IdbKey::String(s) => printable(s),
        IdbKey::Date(ms) => date(*ms),
        IdbKey::Binary(_) => "(code binaire)".to_string(),
        IdbKey::Array(items) => items.iter().map(key_label).collect::<Vec<_>>().join(", "),
        IdbKey::Number(_) => key.short_display(),
    }
}

/// Explique une erreur du moteur en disant quoi faire.
pub fn explain_error(raw: &str, browser: &str) -> String {
    let low = raw.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| low.contains(n));
    if has(&["locked", "busy", "os error 32", "os error 33"]) {
        format!("{browser} est ouvert. Ferme-le, puis réessaie.")
    } else if has(&["os error 112", "disk is full", "disk full"]) {
        "Le disque est plein. Libère de la place, puis réessaie.".to_string()
    } else if has(&["os error 5", "denied", "readonly", "read-only"]) {
        "Windows refuse l’accès au dossier du navigateur.".to_string()
    } else if has(&["no column", "no such table", "malformed", "not a database"]) {
        format!("Cette version de {browser} range ses données autrement.")
    } else {
        "Erreur inattendue. Appuie sur J pour voir le détail.".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped_and_pluralised() {
        assert_eq!(number(7), "7");
        assert_eq!(number(12_430), "12 430");
        assert_eq!(number(1_000_000), "1 000 000");
        assert_eq!(count(0, "site"), "aucun site");
        assert_eq!(count(1, "site"), "1 site");
        assert_eq!(count(1240, "cookie"), "1 240 cookies");
    }

    #[test]
    fn sizes_and_durations_read_naturally() {
        assert_eq!(size(1), "1 octet");
        assert_eq!(size(900), "900 octets");
        assert_eq!(size(1536), "1,5 Ko");
        assert_eq!(size(44_040_192), "42 Mo");
        assert_eq!(duration(0.2), "moins d’une seconde");
        assert_eq!(duration(12.4), "12 s");
        assert_eq!(duration(65.0), "1 min 05 s");
    }

    #[test]
    fn dates_use_the_real_calendar() {
        assert_eq!(date(0.0), "01/01/1970 à 00:00 UTC");
        assert_eq!(date(951_782_400_000.0), "29/02/2000 à 00:00 UTC");
        assert_eq!(date(1_766_491_500_000.0), "23/12/2025 à 12:05 UTC");
        assert_eq!(date(-1000.0), "31/12/1969 à 23:59 UTC");
        assert_eq!(date(f64::NAN), "date invalide");
    }

    #[test]
    fn sites_accept_pasted_addresses() {
        assert_eq!(
            parse_sites("https://www.ChatGPT.com/c/123, claude.ai ;claude.ai  "),
            ["chatgpt.com", "claude.ai"]
        );
        assert!(parse_sites(" , ; ").is_empty());
    }

    #[test]
    fn clipping_and_wrapping_respect_the_width() {
        assert_eq!(clip("bonjour", 7), "bonjour");
        assert_eq!(clip("bonjour", 4), "bon…");
        assert_eq!(clip("bonjour", 0), "");
        assert_eq!(clip_start("C:/dossier/profil", 7), "…profil");
        assert_eq!(wrap("un deux trois", 7), ["un deux", "trois"]);
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrap("日本語", 4), ["日本", "語"]);
        assert_eq!(wrap("", 4), [""]);
    }

    #[test]
    fn known_errors_say_what_to_do() {
        assert_eq!(
            explain_error("database is locked", "Helium"),
            "Helium est ouvert. Ferme-le, puis réessaie."
        );
        assert!(explain_error("xyz", "Helium").contains("Appuie sur J"));
    }
}
