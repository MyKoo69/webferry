//! What a browser holds, site by site: this is what the user picks from before a transfer.

use std::collections::{BTreeMap, HashSet};
use std::fs;

use serde::Serialize;
use webferry::blink::chromium_idb_dir_to_origin;
use webferry::gecko::folder_to_origin;
use webferry::pipeline::site_filter::host_of;
use webferry::pipeline::universal::{BrowserEndpoint, EngineKind};
use webferry::storage::chromium_cookies_read::extract_chromium_cookies;
use webferry::storage::cookie_record::{CookieRecord, extract_firefox_cookies};
use webferry::storage::leveldb_read::read_leveldb_entries;

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub sites: Vec<Site>,
    /// Cookies that only the browser itself can read (App-Bound Encryption).
    pub locked: u64,
    /// The cookie store could not be read, usually because the browser is running.
    pub cookies_unreadable: bool,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Site {
    pub name: String,
    pub cookies: u32,
    /// Number of addresses of this site with saved preferences (`localStorage`).
    pub prefs: u32,
    /// Number of addresses of this site with offline data (`IndexedDB`).
    pub offline: u32,
}

#[derive(Default)]
struct Sites(BTreeMap<String, Site>);

impl Sites {
    fn entry(&mut self, domain_or_origin: &str) -> &mut Site {
        let name = site_name(domain_or_origin);
        self.0.entry(name.clone()).or_insert_with(|| Site { name, ..Site::default() })
    }

    fn into_vec(self) -> Vec<Site> {
        self.0.into_values().collect()
    }
}

pub fn of_browser(browser: &BrowserEndpoint) -> Inventory {
    let mut sites = Sites::default();
    let mut inventory = Inventory::default();

    let cookies = match browser.engine {
        EngineKind::Gecko => extract_firefox_cookies(&browser.profile_dir, None).map(|(c, _)| (c, 0)),
        EngineKind::Chromium => extract_chromium_cookies(
            &browser.browser,
            &browser.user_data_dir,
            &browser.profile_dir,
            None,
        )
        .map(|(c, stats)| (c, stats.skipped_v20)),
    };
    match cookies {
        Ok((cookies, locked)) => {
            inventory.locked = locked;
            for cookie in cookies {
                sites.entry(&cookie.domain).cookies += 1;
            }
        }
        Err(_) => inventory.cookies_unreadable = true,
    }

    let (prefs, offline) = match browser.engine {
        EngineKind::Gecko => gecko_origins(browser),
        EngineKind::Chromium => chromium_origins(browser),
    };
    for origin in prefs {
        sites.entry(&origin).prefs += 1;
    }
    for origin in offline {
        sites.entry(&origin).offline += 1;
    }
    inventory.sites = sites.into_vec();
    inventory
}

pub fn of_cookies(cookies: &[CookieRecord]) -> Inventory {
    let mut sites = Sites::default();
    for cookie in cookies {
        sites.entry(&cookie.domain).cookies += 1;
    }
    Inventory { sites: sites.into_vec(), ..Inventory::default() }
}

/// `https://auth.example.co.uk` belongs to `example.co.uk`.
fn site_name(domain_or_origin: &str) -> String {
    let host = host_of(domain_or_origin);
    match psl::domain_str(&host) {
        Some(domain) if !is_ip(&host) => domain.to_string(),
        _ => host,
    }
}

fn is_ip(host: &str) -> bool {
    host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok()
}

fn gecko_origins(browser: &BrowserEndpoint) -> (Vec<String>, Vec<String>) {
    let (mut prefs, mut offline) = (Vec::new(), Vec::new());
    let folders = fs::read_dir(browser.profile_dir.join("storage").join("default"));
    for folder in folders.into_iter().flatten().flatten() {
        let Some(origin) = folder.file_name().to_str().and_then(folder_to_origin) else { continue };
        let path = folder.path();
        if path.join("ls").join("data.sqlite").is_file() {
            prefs.push(origin.clone());
        }
        let databases = fs::read_dir(path.join("idb")).into_iter().flatten().flatten();
        if databases.map(|f| f.path()).any(|f| f.extension().is_some_and(|e| e == "sqlite")) {
            offline.push(origin);
        }
    }
    (prefs, offline)
}

fn chromium_origins(browser: &BrowserEndpoint) -> (Vec<String>, Vec<String>) {
    let entries = read_leveldb_entries(&browser.profile_dir.join("Local Storage").join("leveldb"));
    // Keys look like `_https://example.com\0name`.
    let prefs: HashSet<String> = entries
        .keys()
        .filter_map(|key| key.strip_prefix(b"_")?.split(|&b| b == 0).next())
        .filter_map(|origin| std::str::from_utf8(origin).ok())
        .filter(|origin| origin.starts_with("http"))
        .map(str::to_string)
        .collect();
    let folders = fs::read_dir(browser.profile_dir.join("IndexedDB"));
    let offline = folders
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| chromium_idb_dir_to_origin(f.file_name().to_str()?))
        .collect();
    (prefs.into_iter().collect(), offline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_grouped_by_site() {
        assert_eq!(site_name(".accounts.google.com"), "google.com");
        assert_eq!(site_name("https://www.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(site_name("https://someone.github.io"), "someone.github.io");
        assert_eq!(site_name("http://localhost:3000"), "localhost");
        assert_eq!(site_name("http://192.168.1.20:8080"), "192.168.1.20");
    }

    #[test]
    fn a_cookie_file_is_listed_like_a_browser() {
        let cookie = |domain: &str| CookieRecord {
            name: "sid".into(),
            value: "1".into(),
            domain: domain.into(),
            path: "/".into(),
            expires_sec: None,
            secure: true,
            http_only: true,
            same_site: "lax".into(),
            host_only: false,
        };
        let found = of_cookies(&[cookie(".github.com"), cookie("api.github.com"), cookie("claude.ai")]);
        let names: Vec<_> = found.sites.iter().map(|s| (s.name.as_str(), s.cookies)).collect();
        assert_eq!(names, [("claude.ai", 1), ("github.com", 2)]);
    }
}
