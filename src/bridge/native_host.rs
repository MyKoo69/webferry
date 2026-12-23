//! Official Chrome & Firefox Native Messaging host (4-byte LE length-prefixed JSON on stdio).

use std::io::{self, Read, Write};
use std::sync::Mutex;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::actions::{
    BridgeState, MigrateReq, PullCookiesReq, PushCookiesReq, action_browsers, action_migrate,
    action_pull_cookies, action_push_cookies,
};

const MAX_INBOUND_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_NATIVE_PULL_LIMIT: usize = 350;

/// Runs the Native Messaging stdio loop until the browser closes the port (EOF on stdin).
pub fn run_native_host() -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let state = Mutex::new(BridgeState::default());
    serve_native_stream(stdin.lock(), stdout.lock(), &state)
}

/// Processes framed Native Messaging requests from any `Read`/`Write` pair (directly unit-testable).
pub fn serve_native_stream<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    state: &Mutex<BridgeState>,
) -> Result<()> {
    while let Some(req_val) = read_frame(&mut reader)? {
        let req_id = req_val.get("id").cloned();
        let mut resp = dispatch_native_request(req_val, state);
        if let (Some(id), Some(obj)) = (req_id, resp.as_object_mut()) {
            obj.insert("id".to_string(), id);
        }
        write_frame(&mut writer, &resp)?;
    }
    Ok(())
}

fn dispatch_native_request(req: Value, state: &Mutex<BridgeState>) -> Value {
    let action = req.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "ping" => json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "transport": "native"
        }),
        "browsers" => action_browsers(state),
        "cookies_push" => match serde_json::from_value::<PushCookiesReq>(req) {
            Ok(p) => action_push_cookies(p, state),
            Err(e) => json!({ "ok": false, "error": format!("Invalid cookies_push payload: {e}") }),
        },
        "cookies_pull" => match serde_json::from_value::<PullCookiesReq>(req) {
            Ok(mut p) => {
                // Keep responses safely below Chrome's 1 MB host -> extension Native Messaging cap.
                if p.limit.is_none() {
                    p.limit = Some(DEFAULT_NATIVE_PULL_LIMIT);
                }
                action_pull_cookies(&p, state).1
            }
            Err(e) => json!({ "ok": false, "error": format!("Invalid cookies_pull payload: {e}") }),
        },
        "migrate" => match serde_json::from_value::<MigrateReq>(req) {
            Ok(p) => action_migrate(p, state).1,
            Err(e) => json!({ "ok": false, "error": format!("Invalid migrate payload: {e}") }),
        },
        other => json!({ "ok": false, "error": format!("Unknown action: {other}") }),
    }
}

pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Value>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_INBOUND_BYTES {
        bail!("invalid Native Messaging frame size: {len}");
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(serde_json::from_slice(&payload)?))
}

pub fn write_frame<W: Write>(writer: &mut W, value: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    let len = u32::try_from(bytes.len())?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(v: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        write_frame(&mut out, v).unwrap();
        out
    }

    #[test]
    fn native_host_ping_and_chunked_cookie_roundtrip() {
        let mut input = Vec::new();
        input.extend(frame(&json!({ "id": 1, "action": "ping" })));
        input.extend(frame(&json!({
            "id": 2,
            "action": "cookies_push",
            "sourceBrowser": "Chrome",
            "append": false,
            "cookies": [
                { "name": "a", "value": "1", "domain": ".example.com", "path": "/", "expiresSec": 1900000000.0, "secure": true, "httpOnly": true, "sameSite": "lax", "hostOnly": false }
            ]
        })));
        input.extend(frame(&json!({
            "id": 3,
            "action": "cookies_push",
            "sourceBrowser": "Chrome",
            "append": true,
            "cookies": [
                { "name": "b", "value": "2", "domain": ".test.org", "path": "/", "expiresSec": null, "secure": false, "httpOnly": false, "sameSite": "lax", "hostOnly": true }
            ]
        })));
        input.extend(frame(&json!({ "id": 4, "action": "cookies_pull", "source": "buffer", "offset": 0, "limit": 1 })));
        input.extend(frame(&json!({ "id": 5, "action": "cookies_pull", "source": "buffer", "offset": 1, "limit": 1 })));

        let mut output = Vec::new();
        let state = Mutex::new(BridgeState::default());
        serve_native_stream(input.as_slice(), &mut output, &state).unwrap();

        let mut cursor = output.as_slice();
        let r1 = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(r1["id"], 1);
        assert_eq!(r1["transport"], "native");

        let r2 = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(r2["received"], 1);

        let r3 = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(r3["received"], 2);
        assert_eq!(r3["domains"], 2);

        let r4 = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(r4["total"], 2);
        assert_eq!(r4["count"], 1);
        assert_eq!(r4["hasMore"], true);

        let r5 = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(r5["count"], 1);
        assert_eq!(r5["hasMore"], false);
        assert!(read_frame(&mut cursor).unwrap().is_none());
    }
}
