//! Transport-agnostic bridge actions shared by the HTTP `--bridge` server and Native Messaging host.

use std::collections::HashSet;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::pipeline::site_filter::matches_site;
use crate::pipeline::universal::{
    BrowserEndpoint, EngineKind, UniversalOptions, discover_all_endpoints, find_endpoint, run_universal_migration,
};
use crate::storage::chromium_cookies_read::extract_chromium_cookies;
use crate::storage::cookie_record::{CookieRecord, extract_firefox_cookies};

use super::detect::find_extension;

#[derive(Default)]
pub struct BridgeState {
    pub buffered_cookies: Vec<CookieRecord>,
    pub source_label: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushCookiesReq {
    #[serde(default)]
    pub source_browser: String,
    #[serde(default)]
    pub append: bool,
    pub cookies: Vec<CookieRecord>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullCookiesReq {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub domains: String,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateReq {
    pub from_id: String,
    pub to_id: String,
    #[serde(default = "default_true")]
    pub cookies: bool,
    #[serde(default = "default_true")]
    pub localstorage: bool,
    #[serde(default = "default_true")]
    pub indexeddb: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub use_buffered_cookies: bool,
    #[serde(default)]
    pub domains: String,
}

fn default_true() -> bool {
    true
}

/// Lists all detected Gecko & Chromium profiles alongside current cookie buffer stats.
pub fn action_browsers(state: &Mutex<BridgeState>) -> Value {
    let browsers: Vec<Value> = discover_all_endpoints(None).iter().map(describe_browser).collect();
    let st = state.lock().unwrap();
    json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "bufferedCookies": st.buffered_cookies.len(),
        "bufferedSource": st.source_label,
        "browsers": browsers
    })
}

fn describe_browser(endpoint: &BrowserEndpoint) -> Value {
    let mut described = json!(endpoint);
    described["open"] = json!(endpoint.is_open());
    described["hasExtension"] = json!(!find_extension(endpoint).is_empty());
    described
}

/// Stores or appends cookies received from the WebExtension into the in-memory Rust buffer.
pub fn action_push_cookies(req: PushCookiesReq, state: &Mutex<BridgeState>) -> Value {
    let label = if req.source_browser.is_empty() {
        "Extension".to_string()
    } else {
        req.source_browser
    };
    let (total, domains) = {
        let mut st = state.lock().unwrap();
        if req.append {
            st.buffered_cookies.extend(req.cookies);
        } else {
            st.buffered_cookies = req.cookies;
        }
        st.source_label = label;
        let unique: HashSet<&str> = st.buffered_cookies.iter().map(|c| c.domain.as_str()).collect();
        (st.buffered_cookies.len(), unique.len())
    };
    json!({
        "ok": true,
        "received": total,
        "domains": domains
    })
}

/// Returns cookies from the Rust buffer or a local profile, with optional pagination for Native Messaging's 1 MB limit.
pub fn action_pull_cookies(req: &PullCookiesReq, state: &Mutex<BridgeState>) -> (u16, Value) {
    let filter = parse_domain_filter(&req.domains);
    let filter_opt = (!filter.is_empty()).then_some(&filter);

    let all: Vec<CookieRecord> = match req.source.as_str() {
        "" | "buffer" => {
            let st = state.lock().unwrap();
            st.buffered_cookies
                .iter()
                .filter(|c| match filter_opt {
                    Some(f) => matches_site(&c.domain, f),
                    None => true,
                })
                .cloned()
                .collect()
        }
        src_id => {
            let endpoints = discover_all_endpoints(None);
            let Some(ep) = find_endpoint(&endpoints, src_id) else {
                return (404, json!({ "ok": false, "error": format!("Unknown source: {src_id}") }));
            };
            let extracted = match ep.engine {
                EngineKind::Gecko => extract_firefox_cookies(&ep.profile_dir, filter_opt).map(|r| r.0),
                EngineKind::Chromium => {
                    extract_chromium_cookies(&ep.browser, &ep.user_data_dir, &ep.profile_dir, filter_opt)
                        .map(|r| r.0)
                }
            };
            match extracted {
                Ok(c) => c,
                Err(e) => return (500, json!({ "ok": false, "error": e.to_string() })),
            }
        }
    };

    let total = all.len();
    let start = req.offset.min(total);
    let end = match req.limit {
        Some(lim) if lim > 0 => (start + lim).min(total),
        _ => total,
    };
    let page = &all[start..end];
    let has_more = end < total;

    (
        200,
        json!({
            "ok": true,
            "total": total,
            "offset": start,
            "count": page.len(),
            "hasMore": has_more,
            "cookies": page
        }),
    )
}

/// Executes a universal binary migration (`fromId` -> `toId`), optionally using buffered extension cookies.
pub fn action_migrate(req: MigrateReq, state: &Mutex<BridgeState>) -> (u16, Value) {
    let endpoints = discover_all_endpoints(None);
    let (Some(from), Some(to)) = (
        find_endpoint(&endpoints, &req.from_id),
        find_endpoint(&endpoints, &req.to_id),
    ) else {
        return (404, json!({ "ok": false, "error": "Source or target profile not found" }));
    };

    if !req.dry_run && to.is_open() {
        let error = format!("{} is running: close it first", to.browser);
        return (409, json!({ "ok": false, "code": "targetOpen", "error": error }));
    }

    let buffered = if req.use_buffered_cookies {
        let st = state.lock().unwrap();
        (!st.buffered_cookies.is_empty()).then(|| st.buffered_cookies.clone())
    } else {
        None
    };

    let opts = UniversalOptions {
        cookies: req.cookies,
        localstorage: req.localstorage,
        indexeddb: req.indexeddb,
        dry_run: req.dry_run,
        domain_filter: parse_domain_filter(&req.domains),
    };

    match run_universal_migration(&from, &to, &opts, buffered.as_deref()) {
        Ok(report) => (200, json!({ "ok": true, "report": report })),
        Err(e) => (500, json!({ "ok": false, "error": e.to_string() })),
    }
}

pub fn parse_domain_filter(raw: &str) -> HashSet<String> {
    raw.split([',', ';'])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}
