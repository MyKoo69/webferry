//! Headless CLI runner supporting Gecko <-> Chromium and Chromium <-> Chromium migrations.

use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::pipeline::universal::{
    BrowserEndpoint, EngineKind, UniversalOptions, discover_all_endpoints, find_endpoint,
    run_universal_migration,
};
use crate::storage::cookie_file::load_cookies_from_file;

pub struct CliArgs {
    pub list: bool,
    pub from: Option<String>,
    pub to: Option<String>,
    pub to_engine: Option<String>,
    pub cookies_file: Option<PathBuf>,
    pub dry_run: bool,
    pub sandbox: bool,
    pub output: Option<PathBuf>,
    pub domains: Option<String>,
    pub no_cookies: bool,
    pub no_ls: bool,
    pub no_idb: bool,
}

pub fn run_cli(args: CliArgs) -> Result<()> {
    let endpoints = discover_all_endpoints(args.output.clone());
    if args.list {
        println!("Profils détectés ({}):", endpoints.len());
        for ep in &endpoints {
            println!(
                "  {:<28} [{:?}] {} ({}) -> {}",
                ep.id,
                ep.engine,
                ep.browser,
                if ep.profile_name.is_empty() { "Root" } else { &ep.profile_name },
                ep.profile_dir.display()
            );
        }
        return Ok(());
    }

    let from = match &args.from {
        Some(q) => find_endpoint(&endpoints, q)
            .ok_or_else(|| anyhow::anyhow!("Profil source introuvable : {q}"))?,
        None => endpoints
            .iter()
            .find(|e| e.engine == EngineKind::Gecko)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Aucun profil Gecko détecté (précise --from)"))?,
    };

    let to = resolve_target(&endpoints, &args)?;
    let domain_filter: HashSet<String> = args
        .domains
        .unwrap_or_default()
        .split([',', ';'])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let opts = UniversalOptions {
        cookies: !args.no_cookies,
        localstorage: !args.no_ls,
        indexeddb: !args.no_idb,
        dry_run: args.dry_run,
        domain_filter,
    };

    let override_cookies = match &args.cookies_file {
        Some(path) => {
            let loaded = load_cookies_from_file(path)?;
            println!("▶ {} cookies chargés depuis {}", loaded.len(), path.display());
            Some(loaded)
        }
        None => None,
    };

    let rep = run_universal_migration(&from, &to, &opts, override_cookies.as_deref())?;
    println!("▶ {}", rep.direction);
    let idb_summary = if rep.idb_dbs == 0 && rep.idb_origins > 0 {
        format!("{} origines copiées", rep.idb_origins)
    } else {
        format!(
            "{} bases/{} recs/{} blobs ({} err)",
            rep.idb_dbs, rep.idb_records, rep.idb_blobs, rep.idb_failed
        )
    };
    println!(
        "✓ Terminé en {:.3}s | cookies={} (v20 ignorés={}) | LS={} clés/{} orig | IDB={} | {:.2} Mo",
        rep.elapsed_sec,
        rep.cookies_written,
        rep.cookies_skipped_v20,
        rep.ls_keys,
        rep.ls_origins,
        idb_summary,
        rep.bytes_out as f64 / (1024.0 * 1024.0),
    );
    if rep.cookies_skipped_v20 > 0 {
        println!(
            "ℹ {} cookies v20 (App-Bound Encryption) ignorés : utilise l'extension WebFerry (`webferry --install-native-host`) ou `--cookies-file` pour les transférer proprement.",
            rep.cookies_skipped_v20
        );
    }
    Ok(())
}

fn resolve_target(endpoints: &[BrowserEndpoint], args: &CliArgs) -> Result<BrowserEndpoint> {
    if let Some(out_dir) = &args.output {
        let engine = match args.to_engine.as_deref().map(str::to_lowercase).as_deref() {
            Some("gecko" | "firefox" | "zen") => EngineKind::Gecko,
            _ => EngineKind::Chromium,
        };
        let profile_dir = match engine {
            EngineKind::Gecko => out_dir.clone(),
            EngineKind::Chromium => out_dir.join("Default"),
        };
        return Ok(BrowserEndpoint {
            id: "custom:output".to_string(),
            engine,
            browser: if engine == EngineKind::Gecko {
                "Firefox (Custom)".to_string()
            } else {
                "Sandbox (Custom)".to_string()
            },
            profile_name: if engine == EngineKind::Gecko {
                String::new()
            } else {
                "Default".to_string()
            },
            user_data_dir: out_dir.clone(),
            profile_dir,
            is_sandbox: true,
        });
    }

    if let Some(q) = &args.to {
        return find_endpoint(endpoints, q)
            .ok_or_else(|| anyhow::anyhow!("Profil cible introuvable : {q}"));
    }

    if args.sandbox {
        if let Some(sb) = endpoints.iter().find(|e| e.is_sandbox) {
            return Ok(sb.clone());
        }
    }

    endpoints
        .iter()
        .find(|e| e.engine == EngineKind::Chromium && !e.is_sandbox)
        .or_else(|| endpoints.iter().find(|e| e.engine == EngineKind::Chromium))
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Aucun profil cible détecté"))
        .or_else(|e| bail!("{e}"))
}
