//! Minimal zero-dependency HTTP/1.1 parser and CORS-hardened JSON responder for 127.0.0.1.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;

use anyhow::{Result, bail};

const MAX_BODY_BYTES: usize = 32 * 1024 * 1024; // 32 MB max JSON cookie payload

pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

/// Parses one HTTP/1.1 request from `stream`.
pub fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line)? == 0 {
        bail!("empty request");
    }
    let parts: Vec<&str> = req_line.trim().split_whitespace().collect();
    if parts.len() < 2 {
        bail!("malformed request line");
    }
    let method = parts[0].to_uppercase();
    let (path, query) = split_path_query(parts[1]);

    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        bail!("payload exceeds 32 MB limit");
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body)?;
    }

    Ok(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    })
}

/// Sends an HTTP/1.1 JSON response with CORS restricted strictly to browser extension origins.
pub fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    origin: Option<&str>,
    body_json: &str,
) -> Result<()> {
    let mut resp = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n",
        body_json.len()
    );
    if let Some(orig) = origin {
        if is_allowed_extension_origin(orig) {
            resp.push_str(&format!(
                "Access-Control-Allow-Origin: {orig}\r\n\
                 Access-Control-Allow-Headers: Content-Type, X-WebFerry-Token\r\n\
                 Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n"
            ));
        }
    }
    resp.push_str("\r\n");
    stream.write_all(resp.as_bytes())?;
    stream.write_all(body_json.as_bytes())?;
    stream.flush()?;
    Ok(())
}

/// Only browser extensions (Chrome/Chromium/Firefox) may call the localhost bridge via CORS.
pub fn is_allowed_extension_origin(origin: &str) -> bool {
    origin.starts_with("chrome-extension://") || origin.starts_with("moz-extension://")
}

fn split_path_query(raw: &str) -> (String, HashMap<String, String>) {
    let mut query = HashMap::new();
    let Some((path, q)) = raw.split_once('?') else {
        return (raw.to_string(), query);
    };
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            query.insert(percent_decode(k), percent_decode(v));
        }
    }
    (path.to_string(), query)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
