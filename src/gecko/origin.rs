//! Converts Firefox `storage/default/<folder>` names into canonical origin URLs.

/// Converts `https+++example.com` or `http+++localhost+3123` to an origin URL.
/// Skips partitioned/container folders containing `^` and non-HTTP(S) schemes.
pub fn folder_to_origin(folder_name: &str) -> Option<String> {
    if folder_name.contains('^') {
        return None;
    }
    let (scheme, rest) = folder_name.split_once("+++")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    if rest.is_empty() {
        return None;
    }
    if let Some((host, port)) = rest.rsplit_once('+') {
        if !host.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            return Some(format!("{scheme}://{host}:{port}"));
        }
    }
    if rest.contains('+') {
        return None;
    }
    Some(format!("{scheme}://{rest}"))
}
