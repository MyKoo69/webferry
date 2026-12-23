//! Affiche un élément enregistré par un site : contenu lisible, ou octets bruts sur demande.

use ratatui::style::{Color, Modifier};
use ratatui::text::{Line, Span};

use crate::ast::{IdbKey, JsValue};
use crate::pipeline::xray::XRayRecord;

use super::text;
use super::theme::*;

const MAX_LINES: usize = 400;
const MAX_DEPTH: usize = 8;
const MAX_CHILDREN: usize = 60;
const MAX_TEXT_LINES: usize = 12;
const MAX_BYTES: usize = 512;

/// Contenu lisible de l'élément.
pub fn content_lines(record: &XRayRecord, width: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    match (&record.ast_value, &record.error) {
        (Some(value), _) => node(&mut out, None, value, 0, width),
        (None, Some(error)) => {
            let message = if error.starts_with("Objet navigateur non portable") {
                "Cet élément est lié à Firefox, par exemple une clé de sécurité. Il ne peut pas être copié."
            } else {
                "Cet élément est illisible. Il sera ignoré pendant le transfert."
            };
            out.extend(
                text::wrap(message, width)
                    .into_iter()
                    .map(|l| Line::styled(l, fg(WARN))),
            );
        }
        (None, None) => out.push(Line::styled("Cet élément est vide.", fg(MUTED))),
    }
    out
}

fn node(
    out: &mut Vec<Line<'static>>,
    label: Option<&str>,
    value: &JsValue,
    depth: usize,
    width: usize,
) {
    if out.len() >= MAX_LINES {
        return;
    }
    let indent = "  ".repeat(depth);
    let label = label.map(|l| text::clip(&text::printable(l), width / 2));
    let head = |suffix: &str| {
        let shown = label
            .as_ref()
            .map(|l| format!("{l}{suffix}"))
            .unwrap_or_default();
        vec![Span::raw(indent.clone()), Span::styled(shown, fg(MUTED))]
    };

    let number = |s: String| (s, fg(DEST));
    let note = |s: String| (s, fg(FAINT).add_modifier(Modifier::ITALIC));
    let (shown, style) = match value {
        JsValue::String(s) => return long_text(out, head("  "), s, depth, width),
        JsValue::Object(fields) => {
            let children = fields.iter().map(|(k, v)| (k.clone(), v));
            return branch(
                out,
                head("  "),
                (fields.len(), "champ"),
                children,
                depth,
                width,
            );
        }
        JsValue::Array(list) => {
            let children = list
                .elements
                .iter()
                .map(|(i, v)| (format!("{}", u64::from(*i) + 1), v))
                .chain(list.props.iter().map(|(k, v)| (k.clone(), v)));
            return branch(
                out,
                head("  "),
                (list.length as usize, "élément"),
                children,
                depth,
                width,
            );
        }
        JsValue::Map(entries) => {
            let children = entries.iter().map(|(k, v)| (short(k), v));
            return branch(
                out,
                head("  "),
                (entries.len(), "entrée"),
                children,
                depth,
                width,
            );
        }
        JsValue::Set(items) => {
            let children = items
                .iter()
                .enumerate()
                .map(|(i, v)| (format!("{}", i + 1), v));
            return branch(
                out,
                head("  "),
                (items.len(), "élément"),
                children,
                depth,
                width,
            );
        }
        JsValue::Null | JsValue::Undefined => note("vide".into()),
        JsValue::Bool(b) => number(if *b { "oui" } else { "non" }.into()),
        JsValue::Int32(n) => number(n.to_string()),
        JsValue::Double(n) => number(n.to_string()),
        JsValue::Date(ms) => number(text::date(*ms)),
        JsValue::BigInt { negative, le_limbs } => number(big_int(*negative, le_limbs)),
        JsValue::RegExp { pattern, .. } => {
            note(format!("motif de recherche {}", text::printable(pattern)))
        }
        JsValue::ArrayBuffer(b) => {
            note(format!("données binaires, {}", text::size(b.len() as u64)))
        }
        JsValue::TypedArray(t) => note(format!("données binaires, {}", text::size(t.byte_length))),
        JsValue::Blob(b) => note(format!(
            "fichier {}, {}",
            text::printable(&b.mime_type),
            text::size(b.size)
        )),
        JsValue::File(f) => note(format!(
            "fichier {}, {}",
            text::printable(&f.name),
            text::size(f.size)
        )),
    };
    let mut spans = head("  ");
    let used: usize = spans.iter().map(Span::width).sum();
    spans.push(Span::styled(
        text::clip(&shown, width.saturating_sub(used)),
        style,
    ));
    out.push(Line::from(spans));
}

/// Un groupe de valeurs, précédé de son nom et de sa taille.
fn branch<'a>(
    out: &mut Vec<Line<'static>>,
    mut head: Vec<Span<'static>>,
    (len, noun): (usize, &str),
    children: impl Iterator<Item = (String, &'a JsValue)>,
    depth: usize,
    width: usize,
) {
    head.push(Span::styled(text::count(len as u64, noun), fg(FAINT)));
    out.push(Line::from(head));
    let note = |s: String| Line::styled(format!("{}{s}", "  ".repeat(depth + 1)), fg(FAINT));
    if depth >= MAX_DEPTH {
        out.push(note("…".into()));
        return;
    }
    let mut hidden = 0;
    for (i, (name, value)) in children.enumerate() {
        if i < MAX_CHILDREN {
            node(out, Some(&name), value, depth + 1, width);
        } else {
            hidden += 1;
        }
    }
    if hidden > 0 {
        out.push(note(format!("… et {} de plus", text::number(hidden))));
    }
}

/// Texte sur la ligne du nom s'il tient, sinon en dessous, replié à la largeur disponible.
fn long_text(
    out: &mut Vec<Line<'static>>,
    mut head: Vec<Span<'static>>,
    s: &str,
    depth: usize,
    width: usize,
) {
    if s.is_empty() {
        head.push(Span::styled(
            "vide",
            fg(FAINT).add_modifier(Modifier::ITALIC),
        ));
        out.push(Line::from(head));
        return;
    }
    let used: usize = head.iter().map(Span::width).sum();
    // Inutile de mesurer un texte de plusieurs mégaoctets pour n'en montrer que quelques lignes.
    let limit = width * MAX_TEXT_LINES;
    let start: String = s.chars().take(limit).collect();
    if !s.contains('\n') && used + text::width(&start) <= width {
        head.push(Span::styled(text::printable(s), fg(TEXT)));
        out.push(Line::from(head));
        return;
    }
    let mut indent = "  ".repeat(depth);
    if used > indent.len() {
        out.push(Line::from(head));
        indent.push_str("  ");
    }
    let lines = text::wrap(&start, width.saturating_sub(indent.len()));
    let cut = lines.len() > MAX_TEXT_LINES || s.chars().nth(limit).is_some();
    for line in lines.iter().take(MAX_TEXT_LINES) {
        out.push(Line::styled(
            format!("{indent}{}", text::printable(line)),
            fg(TEXT),
        ));
    }
    if cut {
        let total = text::count(s.chars().count() as u64, "caractère");
        out.push(Line::styled(
            format!("{indent}… {total} au total"),
            fg(FAINT),
        ));
    }
}

fn short(value: &JsValue) -> String {
    match value {
        JsValue::String(s) => s.clone(),
        JsValue::Int32(n) => n.to_string(),
        JsValue::Double(n) => n.to_string(),
        JsValue::Bool(b) => if *b { "oui" } else { "non" }.to_string(),
        JsValue::Date(ms) => text::date(*ms),
        _ => "(objet)".to_string(),
    }
}

fn big_int(negative: bool, le_bytes: &[u8]) -> String {
    let significant = le_bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    if significant > 16 {
        return "très grand nombre".to_string();
    }
    let value = le_bytes[..significant]
        .iter()
        .rev()
        .fold(0u128, |acc, &b| (acc << 8) | u128::from(b));
    format!("{}{value}", if negative && value > 0 { "-" } else { "" })
}

/// Vue technique : les octets avant et après conversion, côte à côte si la place le permet.
pub fn byte_lines(record: &XRayRecord, width: usize) -> Vec<Line<'static>> {
    const DUMP_WIDTH: usize = 39;
    let fact = |name: &str, value: &str| {
        let value = text::clip(&text::printable(value), width.saturating_sub(7));
        Line::from(vec![
            Span::styled(format!("{name:<7}"), fg(MUTED)),
            Span::styled(value, fg(TEXT)),
        ])
    };
    let mut out = vec![
        fact("Site", &record.origin),
        fact("Base", &record.db_name),
        fact("Table", &record.store_name),
        fact(
            "Type",
            record.ast_value.as_ref().map_or("illisible", type_name),
        ),
        Line::from(""),
    ];
    let before = dump(
        "Firefox",
        ORIGIN,
        &record.ff_key_bytes,
        &record.ff_raw_bytes,
    );
    let after = dump("Chromium", DEST, &record.cr_key_bytes, &record.v8_bytes);
    if width < DUMP_WIDTH * 2 + 3 {
        out.extend(before);
        out.push(Line::from(""));
        out.extend(after);
        return out;
    }
    for i in 0..before.len().max(after.len()) {
        let mut spans = before.get(i).map(|l| l.spans.clone()).unwrap_or_default();
        let used: usize = spans.iter().map(Span::width).sum();
        spans.push(Span::raw(" ".repeat(DUMP_WIDTH + 3 - used.min(DUMP_WIDTH))));
        spans.extend(after.get(i).map(|l| l.spans.clone()).unwrap_or_default());
        out.push(Line::from(spans));
    }
    out
}

fn type_name(value: &JsValue) -> &'static str {
    match value {
        JsValue::Null => "null",
        JsValue::Undefined => "undefined",
        JsValue::Bool(_) => "Boolean",
        JsValue::Int32(_) | JsValue::Double(_) => "Number",
        JsValue::BigInt { .. } => "BigInt",
        JsValue::String(_) => "String",
        JsValue::Date(_) => "Date",
        JsValue::RegExp { .. } => "RegExp",
        JsValue::ArrayBuffer(_) => "ArrayBuffer",
        JsValue::TypedArray(t) => t.kind.name(),
        JsValue::Array(_) => "Array",
        JsValue::Object(_) => "Object",
        JsValue::Map(_) => "Map",
        JsValue::Set(_) => "Set",
        JsValue::Blob(_) => "Blob",
        JsValue::File(_) => "File",
    }
}

fn dump(name: &'static str, accent: Color, key: &[u8], data: &[u8]) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(name, bold(accent)),
            Span::styled(format!("  {}", text::size(data.len() as u64)), fg(MUTED)),
        ]),
        Line::from(vec![
            Span::styled("clé   ", fg(FAINT)),
            Span::styled(hex(key, 10), fg(MUTED)),
        ]),
    ];
    for (i, row) in data[..data.len().min(MAX_BYTES)].chunks(8).enumerate() {
        let ascii: String = row
            .iter()
            .map(|&b| {
                if (32..127).contains(&b) {
                    b as char
                } else {
                    '.'
                }
            })
            .collect();
        lines.push(Line::from(vec![
            Span::styled(format!("{:04x}  ", i * 8), fg(FAINT)),
            Span::styled(format!("{:<25}", hex(row, 8)), fg(TEXT)),
            Span::styled(ascii, fg(MUTED)),
        ]));
    }
    if data.len() > MAX_BYTES {
        let rest = text::size((data.len() - MAX_BYTES) as u64);
        lines.push(Line::styled(format!("… encore {rest}"), fg(FAINT)));
    }
    lines
}

/// `[0x03, 0xff]` devient `03 ff`.
pub fn hex(bytes: &[u8], max: usize) -> String {
    let mut out: Vec<String> = bytes.iter().take(max).map(|b| format!("{b:02x}")).collect();
    if bytes.len() > max {
        out.push("…".into());
    }
    out.join(" ")
}

pub fn item_label(record: &XRayRecord) -> String {
    record.decoded_key.as_ref().map_or_else(
        || "(illisible)".to_string(),
        |k: &IdbKey| text::key_label(k),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::explore::tests::sample;

    fn plain(lines: &[Line]) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn content_is_readable_and_fits_the_width() {
        let explore = sample();
        for width in [20, 40, 90] {
            let lines = content_lines(&explore.items[0], width);
            assert!(
                lines.iter().all(|l| l.width() <= width),
                "déborde à {width}"
            );
        }
        let lines = plain(&content_lines(&explore.items[0], 90));
        assert_eq!(lines[0], "7 champs");
        assert!(lines.contains(&"  épinglé  oui".to_string()));
        assert!(lines.contains(&"  modifié  23/12/2025 à 12:05 UTC".to_string()));
        assert!(lines.contains(&"  image  données binaires, 13 Ko".to_string()));
    }

    #[test]
    fn huge_and_multiline_texts_are_cut() {
        let mut record = sample().items.remove(1);
        record.ast_value = Some(JsValue::String("a\u{1b}[31m\n".repeat(50_000)));
        let lines = plain(&content_lines(&record, 40));
        assert_eq!(lines.len(), MAX_TEXT_LINES + 1);
        assert_eq!(lines[MAX_TEXT_LINES], "… 350 000 caractères au total");
        assert!(lines.iter().all(|l| !l.contains('\u{1b}')));
    }

    #[test]
    fn unportable_items_explain_why() {
        let explore = sample();
        assert!(plain(&content_lines(&explore.items[2], 200))[0].contains("lié à Firefox"));
    }

    #[test]
    fn bytes_are_side_by_side_when_there_is_room() {
        let explore = sample();
        let wide = plain(&byte_lines(&explore.items[0], 90));
        assert!(wide[5].contains("Firefox") && wide[5].contains("Chromium"));
        let narrow = byte_lines(&explore.items[0], 40);
        assert!(narrow.len() > wide.len());
        assert!(narrow.iter().all(|l| l.width() <= 40));
    }

    #[test]
    fn big_numbers_are_decimal() {
        assert_eq!(big_int(true, &[0x00, 0x01, 0, 0]), "-256");
        assert_eq!(big_int(false, &[]), "0");
        assert_eq!(big_int(false, &[1; 20]), "très grand nombre");
    }
}
