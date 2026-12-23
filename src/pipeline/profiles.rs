//! Auto-discovery of installed Gecko and Chromium browser profiles across Windows, macOS, and Linux.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::storage::cookies::open_sqlite_ro;

use super::browser_paths::{chromium_target_roots, gecko_profile_roots};

#[derive(Debug, Clone)]
pub struct SourceProfile {
    pub browser: String,
    pub name: String,
    pub path: PathBuf,
    pub version: String,
    pub cookie_count: u64,
    pub ls_origins: u64,
    pub idb_origins: u64,
}

#[derive(Debug, Clone)]
pub struct TargetProfile {
    pub browser: String,
    pub profile_name: String,
    pub user_data_dir: PathBuf,
    pub is_sandbox: bool,
}

impl TargetProfile {
    /// Returns the directory containing `Local Storage`, `IndexedDB`, and `Cookies`.
    /// Flat profiles (Opera / Opera GX) leave `profile_name` empty and store directly at root.
    pub fn profile_dir(&self) -> PathBuf {
        if self.profile_name.is_empty() {
            self.user_data_dir.clone()
        } else {
            self.user_data_dir.join(&self.profile_name)
        }
    }
}

pub fn discover_gecko_profiles() -> Vec<SourceProfile> {
    let mut found = Vec::new();
    for root in gecko_profile_roots() {
        let Ok(entries) = fs::read_dir(&root.path) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || !path.join("cookies.sqlite").is_file() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("profile")
                .to_string();
            let (ls_origins, idb_origins) = count_storage_origins(&path);
            found.push(SourceProfile {
                browser: root.browser.to_string(),
                name,
                version: read_ff_version(&path),
                cookie_count: count_cookies(&path),
                ls_origins,
                idb_origins,
                path,
            });
        }
    }
    found.sort_by(|a, b| {
        (b.cookie_count + b.idb_origins * 5).cmp(&(a.cookie_count + a.idb_origins * 5))
    });
    found
}

pub fn discover_chromium_targets(custom_sandbox: Option<PathBuf>) -> Vec<TargetProfile> {
    let sandbox = custom_sandbox.unwrap_or_else(|| {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".webferry_sandbox")
    });

    let mut targets = vec![TargetProfile {
        browser: "Sandbox (Test)".to_string(),
        profile_name: "Default".to_string(),
        user_data_dir: sandbox,
        is_sandbox: true,
    }];

    for def in chromium_target_roots() {
        if !def.user_data_dir.is_dir() {
            continue;
        }
        if def.flat_profile {
            targets.push(TargetProfile {
                browser: def.browser.to_string(),
                profile_name: String::new(),
                user_data_dir: def.user_data_dir,
                is_sandbox: false,
            });
            continue;
        }

        let mut pnames = Vec::new();
        if let Ok(rd) = fs::read_dir(&def.user_data_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if let Some(n) = p.file_name().and_then(|x| x.to_str()) {
                        if n == "Default" || n.starts_with("Profile ") {
                            pnames.push(n.to_string());
                        }
                    }
                }
            }
        }
        pnames.sort();
        if pnames.is_empty() {
            pnames.push("Default".to_string());
        }
        for pname in pnames {
            targets.push(TargetProfile {
                browser: def.browser.to_string(),
                profile_name: pname,
                user_data_dir: def.user_data_dir.clone(),
                is_sandbox: false,
            });
        }
    }
    targets
}

fn read_ff_version(profile: &Path) -> String {
    let Ok(text) = fs::read_to_string(profile.join("compatibility.ini")) else {
        return "?".to_string();
    };
    for line in text.lines() {
        if let Some(val) = line.strip_prefix("LastVersion=") {
            return val.split('_').next().unwrap_or("?").to_string();
        }
    }
    "?".to_string()
}

fn count_cookies(profile: &Path) -> u64 {
    let Ok(conn) = open_sqlite_ro(&profile.join("cookies.sqlite")) else {
        return 0;
    };
    conn.query_row(
        "SELECT count(*) FROM moz_cookies WHERE originAttributes = ''",
        [],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
    .max(0) as u64
}

fn count_storage_origins(profile: &Path) -> (u64, u64) {
    let default_dir = profile.join("storage").join("default");
    let Ok(rd) = fs::read_dir(&default_dir) else {
        return (0, 0);
    };
    let (mut ls, mut idb) = (0u64, 0u64);
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        if name.contains('^') || !(name.starts_with("http+++") || name.starts_with("https+++")) {
            continue;
        }
        if p.join("ls").join("data.sqlite").is_file() {
            ls += 1;
        }
        let idb_dir = p.join("idb");
        if idb_dir.is_dir() {
            let has_sqlite = fs::read_dir(&idb_dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|f| f.path().extension().and_then(|e| e.to_str()) == Some("sqlite"));
            if has_sqlite {
                idb += 1;
            }
        }
    }
    (ls, idb)
}
