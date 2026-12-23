//! Localhost HTTP/1.1 fallback service (`127.0.0.1:<port>`) for the companion WebExtension.

use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::Result;
use rand::Rng;
use serde_json::json;

use super::actions::{
    BridgeState, MigrateReq, PullCookiesReq, PushCookiesReq, action_browsers, action_migrate,
    action_pull_cookies, action_push_cookies,
};
use super::http::{HttpRequest, read_http_request, write_json_response};

pub struct BridgeConfig {
    pub port: u16,
    pub token: Option<String>,
}

/// Starts the blocking localhost HTTP bridge service until interrupted (Ctrl+C).
pub fn run_bridge_server(cfg: BridgeConfig) -> Result<()> {
    let token = cfg.token.unwrap_or_else(generate_pairing_token);
    let addr = format!("127.0.0.1:{}", cfg.port);
    let listener = TcpListener::bind(&addr)?;
    let state = Arc::new(Mutex::new(BridgeState::default()));

    println!("============================================================");
    println!("  WebFerry Bridge Service v{}", env!("CARGO_PKG_VERSION"));
    println!("  URL   : http://{addr}");
    println!("  Token : {token}");
    println!("============================================================");
    println!("Astuce : utilise `webferry --install-native-host` pour connecter");
    println!("l'extension automatiquement sans terminal ni token. (Ctrl+C pour quitter)\n");

    for incoming in listener.incoming() {
        let Ok(stream) = incoming else { continue };
        let st = Arc::clone(&state);
        let tok = token.clone();
        thread::spawn(move || {
            let _ = handle_client(stream, &tok, &st);
        });
    }
    Ok(())
}

fn handle_client(mut stream: TcpStream, token: &str, state: &Arc<Mutex<BridgeState>>) -> Result<()> {
    let req = read_http_request(&mut stream)?;
    let origin = req.headers.get("origin").cloned();
    let orig_ref = origin.as_deref();

    if req.method == "OPTIONS" {
        return write_json_response(&mut stream, 200, "OK", orig_ref, "{}");
    }

    if req.method == "GET" && req.path == "/api/health" {
        let body = json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "requiresToken": true
        })
        .to_string();
        return write_json_response(&mut stream, 200, "OK", orig_ref, &body);
    }

    let provided = req.headers.get("x-webferry-token").map(String::as_str).unwrap_or("");
    if provided != token {
        let body = json!({ "ok": false, "error": "Invalid or missing X-WebFerry-Token" }).to_string();
        return write_json_response(&mut stream, 401, "Unauthorized", orig_ref, &body);
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/browsers") => {
            let body = action_browsers(state).to_string();
            write_json_response(&mut stream, 200, "OK", orig_ref, &body)
        }
        ("POST", "/api/cookies/push") => handle_push_http(&mut stream, orig_ref, &req, state),
        ("GET", "/api/cookies/pull") => handle_pull_http(&mut stream, orig_ref, &req, state),
        ("POST", "/api/migrate") => handle_migrate_http(&mut stream, orig_ref, &req, state),
        _ => {
            let body = json!({ "ok": false, "error": "Not found" }).to_string();
            write_json_response(&mut stream, 404, "Not Found", orig_ref, &body)
        }
    }
}

fn handle_push_http(
    stream: &mut TcpStream,
    origin: Option<&str>,
    req: &HttpRequest,
    state: &Mutex<BridgeState>,
) -> Result<()> {
    let parsed: PushCookiesReq = match serde_json::from_slice(&req.body) {
        Ok(p) => p,
        Err(e) => {
            let b = json!({ "ok": false, "error": format!("Invalid JSON: {e}") }).to_string();
            return write_json_response(stream, 400, "Bad Request", origin, &b);
        }
    };
    let val = action_push_cookies(parsed, state);
    println!(
        "[Bridge] + {} cookies en buffer ({} domaines)",
        val["received"], val["domains"]
    );
    write_json_response(stream, 200, "OK", origin, &val.to_string())
}

fn handle_pull_http(
    stream: &mut TcpStream,
    origin: Option<&str>,
    req: &HttpRequest,
    state: &Mutex<BridgeState>,
) -> Result<()> {
    let pull = PullCookiesReq {
        source: req.query.get("source").cloned().unwrap_or_default(),
        domains: req.query.get("domains").cloned().unwrap_or_default(),
        offset: req.query.get("offset").and_then(|s| s.parse().ok()).unwrap_or(0),
        limit: req.query.get("limit").and_then(|s| s.parse().ok()),
    };
    let (code, val) = action_pull_cookies(&pull, state);
    let reason = status_reason(code);
    write_json_response(stream, code, reason, origin, &val.to_string())
}

fn handle_migrate_http(
    stream: &mut TcpStream,
    origin: Option<&str>,
    req: &HttpRequest,
    state: &Mutex<BridgeState>,
) -> Result<()> {
    let parsed: MigrateReq = match serde_json::from_slice(&req.body) {
        Ok(p) => p,
        Err(e) => {
            let b = json!({ "ok": false, "error": format!("Invalid JSON: {e}") }).to_string();
            return write_json_response(stream, 400, "Bad Request", origin, &b);
        }
    };
    let (code, val) = action_migrate(parsed, state);
    let reason = status_reason(code);
    write_json_response(stream, code, reason, origin, &val.to_string())
}

fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Internal Server Error",
    }
}

fn generate_pairing_token() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    (0..8)
        .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
        .collect()
}
