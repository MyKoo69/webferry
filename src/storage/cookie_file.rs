//! Imports cookies from standard JSON (Cookie-Editor / chrome.cookies) or Netscape `cookies.txt` files.

use std::fs;
use std::path::Path;

use anyhow::{Result, bail};
use serde_json::Value;

use super::cookie_record::CookieRecord;

/// Reads cookies from a JSON or Netscape `cookies.txt` file into engine-neutral `CookieRecord`s.
pub fn load_cookies_from_file(path: &Path) -> Result<Vec<CookieRecord>> {
    let raw = fs::read_to_string(path)?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        parse_json_cookies(trimmed)
    } else {
        Ok(parse_netscape_cookies(trimmed))
    }
}

/// Parses JSON cookie arrays (supports `CookieRecord`, `chrome.cookies`, Cookie-Editor, or `{ "cookies": [...] }`).
pub fn parse_json_cookies(text: &str) -> Result<Vec<CookieRecord>> {
    let root: Value = serde_json::from_str(text)?;
    let items = if let Some(arr) = root.as_array() {
        arr
    } else if let Some(arr) = root.get("cookies").and_then(Value::as_array) {
        arr
    } else {
        bail!("format JSON non reconnu : tableau de cookies attendu");
    };

    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(obj) = item.as_object() else { continue };
        let name = str_field(obj, &["name"]).unwrap_or_default();
        let domain = str_field(obj, &["domain", "host"]).unwrap_or_default();
        if name.is_empty() || domain.is_empty() {
            continue;
        }
        let value = str_field(obj, &["value"]).unwrap_or_default();
        let path = str_field(obj, &["path"]).unwrap_or_else(|| "/".to_string());
        let expires_sec = obj
            .get("expiresSec")
            .or_else(|| obj.get("expirationDate"))
            .or_else(|| obj.get("expiry"))
            .and_then(Value::as_f64)
            .filter(|&v| v > 0.0);
        let secure = bool_field(obj, &["secure", "isSecure"]);
        let http_only = bool_field(obj, &["httpOnly", "isHttpOnly"]);
        let host_only = obj
            .get("hostOnly")
            .and_then(Value::as_bool)
            .unwrap_or(!domain.starts_with('.'));
        let same_site = normalize_same_site(str_field(obj, &["sameSite"]).as_deref(), secure);

        out.push(CookieRecord {
            name,
            value,
            domain,
            path: if path.starts_with('/') { path } else { "/".to_string() },
            expires_sec,
            secure,
            http_only,
            same_site,
            host_only,
        });
    }
    Ok(out)
}

/// Parses Netscape `cookies.txt` (including `#HttpOnly_` prefixed rows).
pub fn parse_netscape_cookies(text: &str) -> Vec<CookieRecord> {
    let mut out = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let (http_only, data) = if let Some(rest) = line.strip_prefix("#HttpOnly_") {
            (true, rest)
        } else if line.starts_with('#') {
            continue;
        } else {
            (false, line)
        };

        let cols: Vec<&str> = data.split('\t').collect();
        if cols.len() < 7 {
            continue;
        }
        let domain = cols[0].trim();
        let include_subdomains = cols[1].eq_ignore_ascii_case("TRUE");
        let path = cols[2].trim();
        let secure = cols[3].eq_ignore_ascii_case("TRUE");
        let exp: f64 = cols[4].trim().parse().unwrap_or(0.0);
        let name = cols[5];
        let value = cols[6];
        if domain.is_empty() || name.is_empty() {
            continue;
        }

        out.push(CookieRecord {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain.to_string(),
            path: if path.starts_with('/') { path.to_string() } else { "/".to_string() },
            expires_sec: (exp > 0.0).then_some(exp),
            secure,
            http_only,
            same_site: "lax".to_string(),
            host_only: !include_subdomains && !domain.starts_with('.'),
        });
    }
    out
}

fn str_field(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_str).map(ToString::to_string))
}

fn bool_field(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> bool {
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_bool))
        .unwrap_or(false)
}

fn normalize_same_site(raw: Option<&str>, secure: bool) -> String {
    match raw.unwrap_or("lax").to_lowercase().as_str() {
        "none" | "no_restriction" if secure => "no_restriction".to_string(),
        "strict" => "strict".to_string(),
        _ => "lax".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cookie_editor_json_and_wrapped_format() {
        let js = r#"[
            {"name":"sid","value":"abc","domain":".example.com","path":"/","expirationDate":1900000000,"secure":true,"httpOnly":true,"sameSite":"no_restriction","hostOnly":false},
            {"name":"theme","value":"dark","domain":"app.local","path":"/","sameSite":"strict"}
        ]"#;
        let recs = parse_json_cookies(js).unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].same_site, "no_restriction");
        assert!(recs[0].http_only && !recs[0].host_only);
        assert_eq!(recs[1].same_site, "strict");
        assert!(recs[1].host_only);
    }

    #[test]
    fn parses_netscape_cookies_txt_with_httponly() {
        let txt = "# Netscape HTTP Cookie File\n\
                   #HttpOnly_.github.com\tTRUE\t/\tTRUE\t1900000000\tuser_session\ts3cr3t\n\
                   example.org\tFALSE\t/app\tFALSE\t0\tprefs\t1\n";
        let recs = parse_netscape_cookies(txt);
        assert_eq!(recs.len(), 2);
        assert!(recs[0].http_only && recs[0].secure && !recs[0].host_only);
        assert_eq!(recs[0].domain, ".github.com");
        assert_eq!(recs[1].expires_sec, None);
        assert!(recs[1].host_only);
    }
}
