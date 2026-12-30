use std::cell::Cell;
use std::fs::{self, File};
use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Response, Server, StatusCode};

use crate::engine::{self, DecideAction};
use crate::store::{CardId, Home, Slug, Via, now};

const MAX_BODY: usize = 8 * 1024;
const MAX_NOTE_CHARS: usize = 1000;

/// CSP for the app's own pages and assets. Only Status Panel on 8901 may frame it.
pub const APP_CSP: &str = "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self'; frame-ancestors http://127.0.0.1:8901 http://localhost:8901; base-uri 'none'; form-action 'none'";
/// CSP for AI-written preview `page.html`.
pub const PAGE_CSP: &str = "sandbox allow-scripts allow-forms; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_CSS: &str = include_str!("../web/app.css");
const APP_JS: &str = include_str!("../web/app.js");
const FAVICON_SVG: &str = include_str!("../pkg/factory.svg");

const FILE_NAMES: &[&str] = &[
    "page.html",
    "STRATEGY.md",
    "DESIGN.md",
    "REVIEW.md",
    "LAUNCH.md",
    "GUIDE.md",
];

const JSON: &str = "application/json; charset=utf-8";

#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn reply(status: u16, content_type: &str, body: impl Into<Vec<u8>>, csp: &str) -> Reply {
    let mut headers = Vec::with_capacity(6);
    headers.push(("Content-Type".to_string(), content_type.to_string()));
    headers.push(("Content-Security-Policy".to_string(), csp.to_string()));
    headers.push(("X-Content-Type-Options".to_string(), "nosniff".to_string()));
    headers.push(("Cache-Control".to_string(), "no-store".to_string()));
    Reply {
        status,
        headers,
        body: body.into(),
    }
}

fn text_reply(status: u16, text: &str) -> Reply {
    reply(
        status,
        "text/plain; charset=utf-8",
        text.as_bytes(),
        APP_CSP,
    )
}

fn json_reply(status: u16, value: &Value) -> Reply {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    reply(status, JSON, body, APP_CSP)
}

fn json_error(status: u16, code: &str, msg: &str) -> Reply {
    json_reply(status, &json!({"ok": false, "code": code, "msg": msg}))
}

fn header_values<'a>(headers: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
        .collect()
}

fn single_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let values = header_values(headers, name);
    if values.len() == 1 {
        Some(values[0])
    } else {
        None
    }
}

fn valid_host(port: u16, host: &str) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn is_json_content_type(value: &str) -> bool {
    value
        .split(';')
        .next()
        .map(|v| v.trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = 0u8;
    let mut i = 0usize;
    let max_len = a.len().max(b.len());
    while i < max_len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= x ^ y;
        i += 1;
    }
    diff == 0 && a.len() == b.len()
}

fn post_gate<'a>(
    headers: &'a [(String, String)],
    host: &str,
    token: &str,
    body: &'a [u8],
) -> Result<serde_json::Map<String, Value>, Reply> {
    let content_type = single_header(headers, "content-type");
    match content_type {
        Some(ct) if is_json_content_type(ct) => {}
        _ => {
            return Err(json_error(415, "bad", "Requests must be sent as JSON."));
        }
    }

    let expected_origin = format!("http://{host}");
    match single_header(headers, "origin") {
        Some(origin) if origin == expected_origin => {}
        _ => {
            return Err(json_error(403, "bad", "Origin is not allowed."));
        }
    }

    if body.len() > MAX_BODY {
        return Err(json_error(413, "bad", "Request body is too large."));
    }

    let value: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return Err(json_error(400, "bad", "Request body is not valid JSON.")),
    };
    let Some(obj) = value.as_object() else {
        return Err(json_error(
            400,
            "bad",
            "Request body must be a JSON object.",
        ));
    };

    let supplied = obj.get("token").and_then(|v| v.as_str()).unwrap_or("");
    if !constant_time_eq(supplied.as_bytes(), token.as_bytes()) {
        return Err(json_error(
            403,
            "reload",
            "This page is out of date. Loading it again.",
        ));
    }

    Ok(obj.clone())
}

fn handle_state(home: &Home, token: &str, now: i64) -> Reply {
    match engine::state(home, now) {
        Ok(st) => {
            let mut value = match serde_json::to_value(&st) {
                Ok(value) => value,
                Err(e) => return json_error(500, "error", &format!("cannot serialize state: {e}")),
            };
            if let Some(obj) = value.as_object_mut() {
                obj.insert("token".to_string(), Value::String(token.to_string()));
            }
            json_reply(200, &value)
        }
        Err(e) => json_error(500, "error", &e),
    }
}

fn handle_decide(home: &Home, obj: &serde_json::Map<String, Value>, now: i64) -> Reply {
    let card_text = match obj.get("card").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => return json_error(400, "gone", "That card is not valid."),
    };
    let Ok(card) = CardId::parse(card_text) else {
        return json_error(400, "gone", "That card is not valid.");
    };

    let action = match obj.get("choice").and_then(|v| v.as_str()) {
        Some("approve") => DecideAction::Approve,
        Some("reject") => DecideAction::Reject,
        Some("again") => DecideAction::Again,
        Some("undo") => DecideAction::Undo,
        _ => return json_error(400, "bad", "Unknown choice."),
    };

    let seen = obj.get("seen").and_then(|v| v.as_str()).unwrap_or("");
    let note = match obj.get("note") {
        None | Some(Value::Null) => "",
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return json_error(400, "bad", "The note must be text."),
    };
    if note.chars().count() > MAX_NOTE_CHARS {
        return json_error(400, "bad", "The note is too long.");
    }

    match engine::decide(home, &card, action, seen, note, None, Via::Tap, now) {
        Ok(resp) => match serde_json::to_value(&resp) {
            Ok(value) => json_reply(200, &value),
            Err(e) => json_error(500, "error", &format!("cannot serialize response: {e}")),
        },
        Err(e) => json_error(500, "error", &e),
    }
}

fn handle_new(home: &Home, obj: &serde_json::Map<String, Value>, now: i64) -> Reply {
    let text = match obj.get("text").and_then(|v| v.as_str()) {
        Some(s) => s,
        None => return json_error(400, "bad", "The idea text is missing."),
    };
    let experiment = match obj.get("experiment") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return json_error(400, "bad", "The experiment flag must be true or false."),
    };
    let app = match obj.get("app") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => match Slug::parse(s.trim()) {
            Ok(slug) => Some(slug),
            Err(_) => return json_error(400, "bad", "Unknown connected app."),
        },
        Some(_) => return json_error(400, "bad", "The app field must be text."),
    };

    let res = match app {
        Some(app_slug) => engine::start_change(home, &app_slug, text, now),
        None => engine::new_project(home, text, experiment, now),
    };
    match res {
        Ok(slug) => json_reply(200, &json!({"ok": true, "slug": slug.as_str()})),
        Err(e) => json_error(400, "bad", &e),
    }
}

fn handle_file(home: &Home, path: &str, method: &str) -> Reply {
    if method != "GET" {
        return text_reply(405, "Method not allowed.");
    }
    let Some(rest) = path.strip_prefix("/file/") else {
        return text_reply(404, "Not found.");
    };
    let Some((slug_text, name)) = rest.split_once('/') else {
        return text_reply(404, "Not found.");
    };
    if name.contains('/') {
        return text_reply(404, "Not found.");
    }
    let Ok(slug) = Slug::parse(slug_text) else {
        return text_reply(404, "Not found.");
    };
    if !FILE_NAMES.contains(&name) {
        return text_reply(404, "Not found.");
    }

    let dir = home.project_dir(&slug);
    let Ok(dir_meta) = fs::symlink_metadata(&dir) else {
        return text_reply(404, "Not found.");
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return text_reply(404, "Not found.");
    }
    let candidate = dir.join(name);
    let Ok(file_meta) = fs::symlink_metadata(&candidate) else {
        return text_reply(404, "Not found.");
    };
    if file_meta.file_type().is_symlink() || !file_meta.is_file() {
        return text_reply(404, "Not found.");
    }

    let Ok(canon_dir) = fs::canonicalize(&dir) else {
        return text_reply(404, "Not found.");
    };
    let Ok(canon_file) = fs::canonicalize(&candidate) else {
        return text_reply(404, "Not found.");
    };
    if !canon_file.starts_with(&canon_dir) || !is_normal_file(&canon_file) {
        return text_reply(404, "Not found.");
    }
    let Ok(data) = fs::read(&canon_file) else {
        return text_reply(404, "Not found.");
    };

    if name == "page.html" {
        reply(200, "text/html; charset=utf-8", data, PAGE_CSP)
    } else {
        reply(200, "text/plain; charset=utf-8", data, APP_CSP)
    }
}

fn is_normal_file(path: &Path) -> bool {
    fs::metadata(path).map(|m| m.is_file()).unwrap_or(false)
}

/// Pure request decision: may this request pass, and what is the answer?
#[allow(clippy::too_many_arguments)]
pub fn handle(
    home: &Home,
    token: &str,
    port: u16,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &[u8],
    now: i64,
) -> Reply {
    let Some(host) = single_header(headers, "host") else {
        return text_reply(403, "Forbidden host.");
    };
    if !valid_host(port, host) {
        return text_reply(403, "Forbidden host.");
    }

    let (route, _query) = match path.split_once('?') {
        Some((r, q)) => (r, Some(q)),
        None => (path, None),
    };

    match route {
        "/" => match method {
            "GET" => reply(
                200,
                "text/html; charset=utf-8",
                INDEX_HTML.as_bytes(),
                APP_CSP,
            ),
            _ => text_reply(405, "Method not allowed."),
        },
        "/app.css" => match method {
            "GET" => reply(200, "text/css; charset=utf-8", APP_CSS.as_bytes(), APP_CSP),
            _ => text_reply(405, "Method not allowed."),
        },
        "/app.js" => match method {
            "GET" => reply(
                200,
                "text/javascript; charset=utf-8",
                APP_JS.as_bytes(),
                APP_CSP,
            ),
            _ => text_reply(405, "Method not allowed."),
        },
        "/favicon.ico" => match method {
            "GET" => reply(
                200,
                "image/svg+xml; charset=utf-8",
                FAVICON_SVG.as_bytes(),
                APP_CSP,
            ),
            _ => text_reply(405, "Method not allowed."),
        },
        "/api/state" => match method {
            "GET" => handle_state(home, token, now),
            _ => text_reply(405, "Method not allowed."),
        },
        "/api/decide" => match method {
            "POST" => match post_gate(headers, host, token, body) {
                Ok(obj) => handle_decide(home, &obj, now),
                Err(r) => r,
            },
            _ => text_reply(405, "Method not allowed."),
        },
        "/api/new" => match method {
            "POST" => match post_gate(headers, host, token, body) {
                Ok(obj) => handle_new(home, &obj, now),
                Err(r) => r,
            },
            _ => text_reply(405, "Method not allowed."),
        },
        _ if route.starts_with("/file/") => handle_file(home, route, method),
        _ => text_reply(404, "Not found."),
    }
}

fn port_from_env() -> Result<u16, String> {
    match std::env::var("FACTORY_PORT") {
        Ok(val) if !val.trim().is_empty() => val
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("invalid FACTORY_PORT: {val:?}")),
        _ => Ok(8902),
    }
}

fn generate_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    let mut file =
        File::open("/dev/urandom").map_err(|e| format!("cannot open /dev/urandom: {e}"))?;
    file.read_exact(&mut bytes)
        .map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

thread_local! {
    static TICK_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// Runs a clock tick and returns the exit code if it panicked.
pub(crate) fn tick_exit_code<F>(f: F) -> Option<i32>
where
    F: FnOnce() + panic::UnwindSafe,
{
    panic::catch_unwind(f).err().map(|_| 1)
}

/// Runs the 10-second clock thread and the HTTP server on 127.0.0.1.
pub fn serve(home: &Home) -> Result<(), String> {
    let port = port_from_env()?;
    let token = generate_token()?;
    let server = Server::http(("127.0.0.1", port))
        .map_err(|e| format!("failed to bind 127.0.0.1:{port}: {e}"))?;

    let previous_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if !TICK_THREAD.with(Cell::get) {
            previous_hook(info);
        }
    }));

    let tick_home = home.clone();
    thread::Builder::new()
        .name("factory-tick".to_string())
        .spawn(move || {
            TICK_THREAD.with(|flag| flag.set(true));
            loop {
                let exited = tick_exit_code(AssertUnwindSafe(|| {
                    if let Err(e) = engine::tick(&tick_home, now()) {
                        eprintln!("factory tick failed: {e}");
                    }
                }));
                if let Some(code) = exited {
                    eprintln!("factory clock thread panicked; exiting so it can restart");
                    std::process::exit(code);
                }
                thread::sleep(Duration::from_secs(10));
            }
        })
        .map_err(|e| format!("failed to start clock thread: {e}"))?;

    let token = Arc::new(token);
    for request in server.incoming_requests() {
        let mut request = request;
        let method = request.method().as_str().to_string();
        let path = request.url().to_string();
        let headers: Vec<(String, String)> = request
            .headers()
            .iter()
            .map(|h| {
                (
                    h.field.as_str().as_str().to_string(),
                    h.value.as_str().to_string(),
                )
            })
            .collect();
        let mut body = Vec::new();
        let mut limited = request.as_reader().take((MAX_BODY + 1) as u64);
        let _ = limited.read_to_end(&mut body);

        let reply = handle(
            home,
            token.as_str(),
            port,
            &method,
            &path,
            &headers,
            &body,
            now(),
        );

        let mut response =
            Response::from_data(reply.body).with_status_code(StatusCode(reply.status));
        for (name, value) in reply.headers {
            if let Ok(header) = Header::from_bytes(name.as_bytes(), value.as_bytes()) {
                response = response.with_header(header);
            }
        }
        let _ = request.respond(response);
    }
    Ok(())
}
