//! Entry point for `webferry` — Universal Rust binary session transcoder + Native Messaging / HTTP bridge.

mod ast;
mod blink;
mod bridge;
mod cli;
mod gecko;
mod pipeline;
mod storage;
mod tui;

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;

/// Set this to the permanent 32-character Chrome Web Store extension ID once published.
/// When set, `--install-native-host` and `--open-store` work without passing `--extension-id`.
pub const CHROME_WEB_STORE_ID: Option<&str> = None;

#[derive(Parser, Debug)]
#[command(
    name = "webferry",
    version,
    about = "WebFerry — Universal local binary browser transcoder (Firefox <-> Chrome/Brave/Edge/Opera/Helium) + Native Messaging host"
)]
struct Args {
    /// Run as Chrome/Firefox Native Messaging stdio host (auto-detected when launched by a browser)
    #[arg(long)]
    native_host: bool,

    /// Register the Native Messaging host for Chrome, Edge, Brave, Opera, Vivaldi, Helium & Firefox (no admin)
    #[arg(long)]
    install_native_host: bool,

    /// Remove all Native Messaging host & external extension registrations for the current user
    #[arg(long)]
    uninstall_native_host: bool,

    /// Chromium WebExtension ID(s) to authorize for `--install-native-host` (comma-separated)
    #[arg(long)]
    extension_id: Option<String>,

    /// Register Chrome Web Store external extension (IDM-style HKCU auto-prompt) for a published Store ID
    #[arg(long)]
    register_store_extension: Option<String>,

    /// Launch a specific browser (chrome, edge, brave, opera, vivaldi, helium, firefox) directly on the Store or URL
    #[arg(long)]
    open_browser: Option<String>,

    /// Target URL for `--open-browser` (defaults to Chrome Web Store listing when `CHROME_WEB_STORE_ID` is set)
    #[arg(long)]
    url: Option<String>,

    /// Start the fallback local HTTP bridge service (127.0.0.1) for the WebFerry Companion extension
    #[arg(long)]
    bridge: bool,

    /// Port for `--bridge` (default: 17892)
    #[arg(long, default_value_t = 17892)]
    port: u16,

    /// Optional fixed pairing token for `--bridge` (random 8-char token by default)
    #[arg(long)]
    token: Option<String>,

    /// Run in headless CLI mode instead of the TUI
    #[arg(long)]
    cli: bool,

    /// List all auto-detected Gecko & Chromium browser profiles
    #[arg(long)]
    list: bool,

    /// Source profile ID or browser name (e.g. firefox, helium, brave, chrome)
    #[arg(long)]
    from: Option<String>,

    /// Target profile ID or browser name (e.g. firefox, helium, brave)
    #[arg(long)]
    to: Option<String>,

    /// Target engine when using `--output` (`chromium` or `gecko`)
    #[arg(long)]
    to_engine: Option<String>,

    /// Import cookies from a JSON (Cookie-Editor / chrome.cookies) or Netscape `cookies.txt` file
    #[arg(long)]
    cookies_file: Option<PathBuf>,

    /// Simulate transcoding without writing output files
    #[arg(long)]
    dry_run: bool,

    /// Target the isolated sandbox profile (CLI mode)
    #[arg(long)]
    sandbox: bool,

    /// Custom output directory (CLI mode)
    #[arg(long)]
    output: Option<PathBuf>,

    /// Comma-separated domain filter (e.g. chatgpt.com,claude.ai)
    #[arg(long)]
    domains: Option<String>,

    #[arg(long)]
    no_cookies: bool,

    #[arg(long)]
    no_ls: bool,

    #[arg(long)]
    no_idb: bool,
}

fn main() -> Result<()> {
    // Chrome/Firefox pass extension origins or manifest paths as positional args when spawning a Native Messaging host.
    let raw_args: Vec<String> = std::env::args().collect();
    if bridge::is_native_host_invocation(&raw_args) {
        return bridge::run_native_host();
    }

    let args = Args::parse();
    if args.native_host {
        return bridge::run_native_host();
    }
    if args.install_native_host {
        let mut ids: Vec<String> = args.extension_id.into_iter().collect();
        if ids.is_empty() {
            if let Some(default_id) = CHROME_WEB_STORE_ID {
                ids.push(default_id.to_string());
            }
        }
        let installed = bridge::install_native_host(&ids)?;
        println!("✓ WebFerry Native Messaging enregistré ({} cibles) :", installed.len());
        for entry in &installed {
            println!("  • {entry}");
        }
        if ids.is_empty() {
            println!(
                "ℹ Firefox est déjà prêt. Pour Chrome/Edge/Brave/Opera, relance avec `--extension-id <ID>` (affiché dans l'extension WebFerry)."
            );
        }
        return Ok(());
    }
    if let Some(store_id) = args.register_store_extension {
        let installed = bridge::register_external_extension(&store_id)?;
        println!("✓ Extension WebFerry Store enregistrée ({} cibles) :", installed.len());
        for entry in &installed {
            println!("  • {entry}");
        }
        return Ok(());
    }
    if args.uninstall_native_host {
        let n = bridge::uninstall_native_host()?;
        println!("✓ WebFerry Native Messaging désinstallé ({n} entrées supprimées).");
        return Ok(());
    }
    if let Some(browser) = args.open_browser {
        let target_url = args
            .url
            .or_else(|| {
                CHROME_WEB_STORE_ID
                    .map(|id| format!("https://chromewebstore.google.com/detail/webferry/{id}"))
            })
            .unwrap_or_else(|| "https://chromewebstore.google.com/".to_string());
        bridge::open_url_in_browser(&browser, &target_url)?;
        println!("✓ Ouverture de {browser} sur {target_url}");
        return Ok(());
    }
    if args.bridge {
        return bridge::run_bridge_server(bridge::BridgeConfig {
            port: args.port,
            token: args.token,
        });
    }

    let headless = args.cli
        || args.list
        || args.from.is_some()
        || args.to.is_some()
        || args.output.is_some()
        || args.cookies_file.is_some()
        || args.dry_run
        || args.sandbox;
    if headless {
        return cli::run_cli(cli::CliArgs {
            list: args.list,
            from: args.from,
            to: args.to,
            to_engine: args.to_engine,
            cookies_file: args.cookies_file,
            dry_run: args.dry_run,
            sandbox: args.sandbox,
            output: args.output,
            domains: args.domains,
            no_cookies: args.no_cookies,
            no_ls: args.no_ls,
            no_idb: args.no_idb,
        });
    }
    tui::run_tui()
}
