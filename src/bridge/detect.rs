//! Finds the WebFerry extension inside installed browsers and links it, so nobody has to copy an ID by hand.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde_json::Value;

use crate::CHROME_WEB_STORE_ID;
use crate::pipeline::universal::{BrowserEndpoint, EngineKind};

use super::install::{FIREFOX_EXTENSION_ID, install_native_host, installed_manifests};

/// What is currently registered with the browsers on this computer.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Link {
    /// Executable the browsers will start.
    pub exe: Option<PathBuf>,
    pub extension_ids: BTreeSet<String>,
}

impl Link {
    pub fn is_usable(&self) -> bool {
        self.exe.as_deref().is_some_and(Path::is_file)
    }
}

pub fn current_link() -> Link {
    let mut link = Link::default();
    for manifest in installed_manifests() {
        let Some(json) = read_json(&manifest) else { continue };
        if let Some(path) = json["path"].as_str() {
            link.exe = Some(PathBuf::from(path));
        }
        let origins = json["allowed_origins"].as_array().into_iter().flatten();
        link.extension_ids
            .extend(origins.filter_map(Value::as_str).filter_map(parse_extension_id));
    }
    link
}

/// IDs under which the WebFerry extension is installed in `endpoint` (at most one in practice).
pub fn find_extension(endpoint: &BrowserEndpoint) -> Vec<String> {
    match endpoint.engine {
        EngineKind::Gecko => {
            let addons = read_json(&endpoint.profile_dir.join("extensions.json"));
            let installed = addons
                .as_ref()
                .and_then(|json| json["addons"].as_array())
                .is_some_and(|list| list.iter().any(|a| a["id"] == FIREFOX_EXTENSION_ID));
            if installed { vec![FIREFOX_EXTENSION_ID.to_string()] } else { Vec::new() }
        }
        EngineKind::Chromium => find_in_chromium(&endpoint.profile_dir),
    }
}

fn find_in_chromium(profile_dir: &Path) -> Vec<String> {
    let mut found = BTreeSet::new();
    for file in ["Secure Preferences", "Preferences"] {
        let Some(json) = read_json(&profile_dir.join(file)) else { continue };
        let Some(settings) = json["extensions"]["settings"].as_object() else { continue };
        for (id, entry) in settings {
            let Some(path) = entry["path"].as_str().filter(|p| !p.is_empty()) else { continue };
            // Store extensions use a path relative to `Extensions/`, unpacked ones an absolute path.
            let folder = profile_dir.join("Extensions").join(path);
            if Some(id.as_str()) == CHROME_WEB_STORE_ID || is_webferry(&folder) {
                found.insert(id.clone());
            }
        }
    }
    found.into_iter().collect()
}

fn is_webferry(extension_dir: &Path) -> bool {
    read_json(&extension_dir.join("manifest.json"))
        .is_some_and(|m| m["browser_specific_settings"]["gecko"]["id"] == FIREFOX_EXTENSION_ID)
}

/// Links this executable with every WebFerry extension found, plus `manual_id` when given.
/// Extensions linked earlier stay linked.
pub fn link_extensions(endpoints: &[BrowserEndpoint], manual_id: Option<&str>) -> Result<Link> {
    let mut ids = current_link().extension_ids;
    if let Some(raw) = manual_id {
        let Some(id) = parse_extension_id(raw) else {
            bail!("invalid extension ID: {raw}");
        };
        ids.insert(id);
    }
    ids.extend(CHROME_WEB_STORE_ID.map(str::to_string));
    let chromium = endpoints.iter().filter(|e| e.engine == EngineKind::Chromium);
    ids.extend(chromium.flat_map(find_extension));
    install_native_host(&ids.into_iter().collect::<Vec<_>>())?;
    Ok(current_link())
}

/// Chromium extension IDs are 32 letters from `a` to `p`.
pub fn parse_extension_id(raw: &str) -> Option<String> {
    let id = raw.trim().trim_start_matches("chrome-extension://").trim_end_matches('/');
    (id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))).then(|| id.to_string())
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "abcdefghijklmnopabcdefghijklmnop";
    const OTHER: &str = "ponmlkjihgfedcbaponmlkjihgfedcba";

    fn write(path: &Path, value: Value) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value.to_string()).unwrap();
    }

    #[test]
    fn finds_unpacked_and_store_extensions_by_their_manifest() {
        let dir = std::env::temp_dir().join(format!("webferry-detect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let ours = json!({ "browser_specific_settings": { "gecko": { "id": FIREFOX_EXTENSION_ID } } });
        let unpacked = dir.join("dev").join("extension");
        write(&unpacked.join("manifest.json"), ours.clone());
        let profile = dir.join("Default");
        write(&profile.join("Extensions").join(OTHER).join("1.0_0").join("manifest.json"), ours);
        write(&profile.join("Extensions").join("other").join("manifest.json"), json!({ "name": "Other" }));
        write(
            &profile.join("Secure Preferences"),
            json!({ "extensions": { "settings": {
                (ID): { "path": unpacked },
                "ghost": { "path": "other" },
                "no-path": {},
            } } }),
        );
        write(
            &profile.join("Preferences"),
            json!({ "extensions": { "settings": { (OTHER): { "path": format!("{OTHER}/1.0_0") } } } }),
        );
        assert_eq!(find_in_chromium(&profile), [ID, OTHER]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn extension_ids_are_validated() {
        assert_eq!(parse_extension_id(&format!(" chrome-extension://{ID}/ ")).as_deref(), Some(ID));
        assert_eq!(parse_extension_id("abc"), None);
        assert_eq!(parse_extension_id(&"z".repeat(32)), None);
    }
}
