//! Decides whether a cookie domain or storage origin belongs to the sites picked by the user.

use std::collections::HashSet;

/// `chatgpt.com` matches `chatgpt.com`, `.chatgpt.com` and `https://auth.chatgpt.com:8443`, but not `notchatgpt.com`.
/// An entry without a dot (`google`) is a loose search and matches anywhere in the host name.
/// Entries of `filter` must be lower-case.
pub fn matches_site(domain_or_origin: &str, filter: &HashSet<String>) -> bool {
    let host = host_of(domain_or_origin);
    filter.iter().any(|wanted| {
        let wanted = trim_to_host(wanted);
        if wanted.contains('.') {
            host.strip_suffix(wanted)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        } else {
            host.contains(wanted)
        }
    })
}

/// Lower-case host name of a cookie domain (`.example.com`) or an origin (`https://example.com:8443`).
pub fn host_of(domain_or_origin: &str) -> String {
    trim_to_host(domain_or_origin).to_lowercase()
}

fn trim_to_host(domain_or_origin: &str) -> &str {
    let rest = domain_or_origin
        .split_once("://")
        .map_or(domain_or_origin, |(_, rest)| rest);
    let end = if rest.starts_with('[') {
        rest.find(']').map_or(rest.len(), |i| i + 1)
    } else {
        rest.find([':', '/', '^']).unwrap_or(rest.len())
    };
    rest[..end].trim_matches('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(domain: &str, filter: &str) -> bool {
        matches_site(domain, &HashSet::from([filter.to_string()]))
    }

    #[test]
    fn a_site_covers_its_subdomains_and_nothing_else() {
        assert!(matches("x.com", "x.com"));
        assert!(matches(".x.com", "x.com"));
        assert!(matches("https://api.X.com:8443", "x.com"));
        assert!(!matches(".netflix.com", "x.com"), "netflix.com ends with x.com");
        assert!(!matches("https://x.com.evil.test", "x.com"));
    }

    #[test]
    fn partial_words_still_work_from_the_command_line() {
        assert!(matches("accounts.google.fr", "google"));
        assert!(!matches("https://example.com", "http"), "the scheme is not part of the name");
    }

    #[test]
    fn hosts_are_read_from_every_storage_format() {
        assert_eq!(host_of("https://localhost:3000"), "localhost");
        assert_eq!(host_of("https://a.com/^0https://b.com"), "a.com");
        assert_eq!(host_of("http://[::1]:80"), "[::1]");
    }
}
