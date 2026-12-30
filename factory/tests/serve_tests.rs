#![allow(dead_code)]

mod common;

#[path = "../src/brain.rs"]
mod brain;
#[path = "../src/connect.rs"]
mod connect;
#[path = "../src/engine.rs"]
mod engine;
#[path = "../src/exec.rs"]
mod exec;
#[path = "../src/inventory.rs"]
mod inventory;
#[path = "../src/lanes.rs"]
mod lanes;
#[path = "../src/sell.rs"]
mod sell;
#[path = "../src/serve.rs"]
mod serve;
#[path = "../src/server.rs"]
mod server;
#[path = "../src/slow.rs"]
mod slow;
#[path = "../src/store.rs"]
mod store;
#[path = "../src/upkeep.rs"]
mod upkeep;
#[path = "../src/words.rs"]
mod words;

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use common::TestEnv;
use serde_json::{Value, json};
use store::{Home, Slug};

use serve::Reply;

trait ReplyExt {
    fn header(&self, name: &str) -> Option<&str>;
    fn body_text(&self) -> String;
}

impl ReplyExt for Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

const T0: i64 = 1_767_000_000;
const PORT: u16 = 8902;
const HOST: &str = "127.0.0.1:8902";
const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

const APP_CSP_EXPECTED: &str = "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self'; frame-ancestors http://127.0.0.1:8901 http://localhost:8901; base-uri 'none'; form-action 'none'";
const PAGE_CSP_EXPECTED: &str = "sandbox allow-scripts allow-forms; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

static ENV_LOCK: Mutex<()> = Mutex::new(());
static NEXT_HOME: AtomicU64 = AtomicU64::new(1);

struct TempHome {
    root: PathBuf,
    home: Home,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("factory-serve-{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let home = home_from_path(&root);
        home.ensure_dirs().unwrap();
        Self { root, home }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn home_from_path(path: &Path) -> Home {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = std::env::var_os("FACTORY_HOME");
    // The test process has no other reader of FACTORY_HOME while ENV_LOCK is held.
    unsafe {
        std::env::set_var("FACTORY_HOME", path);
    }
    let home = Home::from_env().unwrap();
    match previous {
        Some(value) => unsafe {
            std::env::set_var("FACTORY_HOME", value);
        },
        None => unsafe {
            std::env::remove_var("FACTORY_HOME");
        },
    }
    home
}

fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn host_headers(host: &str) -> Vec<(String, String)> {
    headers(&[("Host", host)])
}

fn post_headers(host: &str) -> Vec<(String, String)> {
    headers(&[
        ("Host", host),
        ("Origin", &format!("http://{host}")),
        ("Content-Type", "application/json"),
    ])
}

fn assert_common_headers(reply: &Reply) {
    assert_eq!(
        reply.header("X-Content-Type-Options"),
        Some("nosniff"),
        "missing nosniff"
    );
    assert_eq!(
        reply.header("Cache-Control"),
        Some("no-store"),
        "missing no-store"
    );
    assert!(
        reply
            .headers
            .iter()
            .all(|(name, _)| !name.eq_ignore_ascii_case("Access-Control-Allow-Origin")),
        "reply must never allow another origin"
    );
}

fn checked(reply: Reply) -> Reply {
    assert_common_headers(&reply);
    reply
}

fn get_at(home: &Home, path: &str, now: i64) -> Reply {
    checked(serve::handle(
        home,
        TOKEN,
        PORT,
        "GET",
        path,
        &host_headers(HOST),
        &[],
        now,
    ))
}

fn get(home: &Home, path: &str) -> Reply {
    get_at(home, path, T0)
}

fn get_host_at(home: &Home, path: &str, host: &str, now: i64) -> Reply {
    checked(serve::handle(
        home,
        TOKEN,
        PORT,
        "GET",
        path,
        &host_headers(host),
        &[],
        now,
    ))
}

fn post_raw_at(
    home: &Home,
    path: &str,
    method: &str,
    hdrs: &[(String, String)],
    body: &[u8],
    now: i64,
) -> Reply {
    checked(serve::handle(
        home, TOKEN, PORT, method, path, hdrs, body, now,
    ))
}

fn post_json_at(home: &Home, path: &str, body: &Value, now: i64) -> Reply {
    let bytes = serde_json::to_vec(body).unwrap();
    post_raw_at(home, path, "POST", &post_headers(HOST), &bytes, now)
}

fn json_body(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap_or_else(|e| {
        panic!(
            "reply was not JSON ({e}): {}",
            String::from_utf8_lossy(&reply.body)
        )
    })
}

fn assert_csp(reply: &Reply, expected: &str) {
    assert_eq!(
        reply.header("Content-Security-Policy"),
        Some(expected),
        "unexpected CSP"
    );
}

fn write_project_file(home: &Home, slug: &str, name: &str, content: &str) {
    let parsed = Slug::parse(slug).unwrap();
    let dir = home.project_dir(&parsed);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), content).unwrap();
}

#[test]
fn app_routes_serve_pages_and_assets() {
    let temp = TempHome::new("app-routes");

    let index = get(&temp.home, "/");
    assert_eq!(index.status, 200);
    assert_csp(&index, APP_CSP_EXPECTED);
    assert_eq!(
        index.header("Content-Type"),
        Some("text/html; charset=utf-8")
    );
    let html = index.body_text();
    assert!(html.contains("<title>Factory</title>"));
    assert!(html.contains("id=\"idea\""));
    assert!(html.contains("Quick experiment"));
    assert!(html.contains("What is your idea?"));
    assert!(html.contains("Needs you"));
    assert!(html.contains("In progress"));
    assert!(html.contains("Looking after itself"));
    assert!(html.contains("AI use"));
    assert!(html.contains("Finished"));
    assert!(html.contains("Paused earlier"));
    assert!(html.contains("<script src=\"/app.js\" defer></script>"));
    assert!(html.contains("<link rel=\"stylesheet\" href=\"/app.css\">"));

    let panel = get(&temp.home, "/?in=panel");
    assert_eq!(panel.status, 200);
    assert_csp(&panel, APP_CSP_EXPECTED);
    assert_eq!(panel.body, index.body);

    let css = get(&temp.home, "/app.css");
    assert_eq!(css.status, 200);
    assert_csp(&css, APP_CSP_EXPECTED);
    assert_eq!(css.header("Content-Type"), Some("text/css; charset=utf-8"));
    assert!(css.body_text().contains(".page-title"));
    assert!(css.body_text().contains("prefers-color-scheme: dark"));

    let js = get(&temp.home, "/app.js");
    assert_eq!(js.status, 200);
    assert_csp(&js, APP_CSP_EXPECTED);
    assert_eq!(
        js.header("Content-Type"),
        Some("text/javascript; charset=utf-8")
    );
    assert!(js.body_text().contains("\"use strict\""));
    assert!(!js.body_text().contains("innerHTML"));

    let localhost = get_host_at(&temp.home, "/api/state", "localhost:8902", T0);
    assert_eq!(localhost.status, 200);
    assert_csp(&localhost, APP_CSP_EXPECTED);
    assert_eq!(json_body(&localhost)["ok"], true);

    let missing = get(&temp.home, "/nope");
    assert_eq!(missing.status, 404);
    assert_eq!(
        missing.header("Content-Type"),
        Some("text/plain; charset=utf-8")
    );

    let wrong_method = post_raw_at(&temp.home, "/", "POST", &post_headers(HOST), b"{}", T0);
    assert_eq!(wrong_method.status, 405);

    let wrong_api_method = get(&temp.home, "/api/decide");
    assert_eq!(wrong_api_method.status, 405);
}

#[test]
fn state_route_returns_shape_and_token() {
    let temp = TempHome::new("state-route");
    let reply = get(&temp.home, "/api/state");
    assert_eq!(reply.status, 200);
    assert_csp(&reply, APP_CSP_EXPECTED);
    assert_eq!(
        reply.header("Content-Type"),
        Some("application/json; charset=utf-8")
    );

    let state = json_body(&reply);
    assert_eq!(state["ok"], true);
    assert_eq!(state["token"], TOKEN);
    assert!(state["measured_at"].is_number() || state["measured_at"].is_null());
    assert_eq!(state["now"], T0);
    assert!(state["engine"].is_object());
    assert!(state["decision"].is_null());
    assert_eq!(state["waiting"], 0);
    assert!(state["projects"].is_array());
    assert!(state["done"].is_array());
    // Never measured yet = unknown, not "none".
    assert!(state["paused_earlier"].is_null());
    assert!(state["usage"].is_null());
    assert!(state["upkeep"].is_object());
}

#[test]
fn new_route_creates_project() {
    let temp = TempHome::new("new-route");
    let reply = post_json_at(
        &temp.home,
        "/api/new",
        &json!({
            "text": "Build a local invoice tracker",
            "experiment": true,
            "token": TOKEN
        }),
        T0,
    );
    assert_eq!(reply.status, 200);
    assert_csp(&reply, APP_CSP_EXPECTED);

    let created = json_body(&reply);
    assert_eq!(created["ok"], true);
    let slug = created["slug"].as_str().expect("slug");
    assert!(!slug.is_empty());

    let state = json_body(&get_at(&temp.home, "/api/state", T0));
    let projects = state["projects"].as_array().expect("projects");
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0]["slug"], slug);
    assert_eq!(projects[0]["title"], "Build a local invoice tracker");
    assert_eq!(projects[0]["kind"], "experiment");
}

#[test]
fn decide_route_approves_card_with_tap() {
    let env = TestEnv::new("serve-decide");
    let slug = env.new_project("Build a habit tracker", true, T0);
    env.tick(T0 + 10);

    let state = env.state(T0 + 10);
    let decision = state["decision"].as_object().expect("released decision");
    assert_eq!(decision["id"], format!("{slug}.d-start"));
    assert_eq!(decision["klass"], "ordinary");
    assert_eq!(decision["pending"], Value::Null);

    let home = home_from_path(&env.home);
    let body = json!({
        "card": decision["id"].as_str().unwrap(),
        "choice": "approve",
        "seen": decision["seen"].as_str().unwrap(),
        "note": "",
        "token": TOKEN
    });
    let reply = post_json_at(&home, "/api/decide", &body, T0 + 10);
    assert_eq!(reply.status, 200);
    assert_csp(&reply, APP_CSP_EXPECTED);
    let result = json_body(&reply);
    assert_eq!(result["ok"], true);
    assert_eq!(result["code"], "ok");
    assert_eq!(result["msg"], "Started.");

    let after = json_body(&get_at(&home, "/api/state", T0 + 10));
    assert_eq!(after["decision"]["pending"]["choice"], "approve");
    assert_eq!(after["decision"]["pending"]["until"], T0 + 20);
}

#[test]
fn file_route_serves_allowed_files() {
    let temp = TempHome::new("file-route");
    let slug = "demo-1234";
    for name in [
        "page.html",
        "STRATEGY.md",
        "DESIGN.md",
        "REVIEW.md",
        "LAUNCH.md",
        "GUIDE.md",
    ] {
        write_project_file(&temp.home, slug, name, &format!("content for {name}"));
    }

    for name in [
        "page.html",
        "STRATEGY.md",
        "DESIGN.md",
        "REVIEW.md",
        "LAUNCH.md",
        "GUIDE.md",
    ] {
        let reply = get(&temp.home, &format!("/file/{slug}/{name}"));
        assert_eq!(reply.status, 200, "{name}");
        assert_eq!(reply.body_text(), format!("content for {name}"));
        if name == "page.html" {
            assert_eq!(
                reply.header("Content-Type"),
                Some("text/html; charset=utf-8")
            );
            assert_csp(&reply, PAGE_CSP_EXPECTED);
        } else {
            assert_eq!(
                reply.header("Content-Type"),
                Some("text/plain; charset=utf-8")
            );
        }
    }

    assert_eq!(get(&temp.home, "/file/other-1234/page.html").status, 404);
}

#[test]
fn post_guards_refuse_bad_host_and_origin() {
    let temp = TempHome::new("host-origin");
    let body = serde_json::to_vec(&json!({
        "text": "A small test idea",
        "token": TOKEN
    }))
    .unwrap();

    for bad_host in [
        "evil.test:8902",
        "127.0.0.1:8901",
        "127.0.0.1:9999",
        "localhost:8901",
        "127.0.0.1",
    ] {
        let reply = checked(serve::handle(
            &temp.home,
            TOKEN,
            PORT,
            "GET",
            "/",
            &host_headers(bad_host),
            &[],
            T0,
        ));
        assert_eq!(reply.status, 403, "host {bad_host}");
    }

    let no_host = checked(serve::handle(
        &temp.home,
        TOKEN,
        PORT,
        "GET",
        "/",
        &[],
        &[],
        T0,
    ));
    assert_eq!(no_host.status, 403);

    let no_origin = post_raw_at(
        &temp.home,
        "/api/new",
        "POST",
        &headers(&[("Host", HOST), ("Content-Type", "application/json")]),
        &body,
        T0,
    );
    assert_eq!(no_origin.status, 403);

    for bad_origin in [
        "http://evil.test:8902",
        "http://localhost:8902",
        "https://127.0.0.1:8902",
        "http://127.0.0.1:8901",
        "",
    ] {
        let reply = post_raw_at(
            &temp.home,
            "/api/new",
            "POST",
            &headers(&[
                ("Host", HOST),
                ("Origin", bad_origin),
                ("Content-Type", "application/json"),
            ]),
            &body,
            T0,
        );
        assert_eq!(reply.status, 403, "origin {bad_origin:?}");
        assert_eq!(json_body(&reply)["code"], "bad");
    }

    let local_dash = post_raw_at(
        &temp.home,
        "/api/new",
        "POST",
        &post_headers("localhost:8902"),
        &serde_json::to_vec(&json!({
            "text": "A localhost idea",
            "token": TOKEN
        }))
        .unwrap(),
        T0,
    );
    assert_eq!(local_dash.status, 200);
    assert_eq!(json_body(&local_dash)["ok"], true);
}

#[test]
fn post_guards_refuse_bad_json_size_token_note_and_choice() {
    let temp = TempHome::new("post-guards");
    let good_json = serde_json::to_vec(&json!({
        "text": "A small test idea",
        "token": TOKEN
    }))
    .unwrap();

    let wrong_type = post_raw_at(
        &temp.home,
        "/api/new",
        "POST",
        &headers(&[
            ("Host", HOST),
            ("Origin", &format!("http://{HOST}")),
            ("Content-Type", "text/plain"),
        ]),
        &good_json,
        T0,
    );
    assert_eq!(wrong_type.status, 415);
    assert_eq!(json_body(&wrong_type)["code"], "bad");

    let not_json = post_raw_at(
        &temp.home,
        "/api/new",
        "POST",
        &post_headers(HOST),
        b"this is not json",
        T0,
    );
    assert_eq!(not_json.status, 400);
    assert_eq!(json_body(&not_json)["code"], "bad");

    let too_big = post_raw_at(
        &temp.home,
        "/api/new",
        "POST",
        &post_headers(HOST),
        &vec![b' '; 8 * 1024 + 1],
        T0,
    );
    assert_eq!(too_big.status, 413);
    assert_eq!(json_body(&too_big)["code"], "bad");

    let wrong_token = post_json_at(
        &temp.home,
        "/api/new",
        &json!({"text": "A small test idea", "token": "wrong-token"}),
        T0,
    );
    assert_eq!(wrong_token.status, 403);
    assert_eq!(json_body(&wrong_token)["code"], "reload");

    let no_token = post_json_at(
        &temp.home,
        "/api/new",
        &json!({"text": "A small test idea"}),
        T0,
    );
    assert_eq!(no_token.status, 403);
    assert_eq!(json_body(&no_token)["code"], "reload");

    let long_note = post_json_at(
        &temp.home,
        "/api/decide",
        &json!({
            "card": "demo-1234.d-start",
            "choice": "again",
            "seen": "seen",
            "note": "a".repeat(1001),
            "token": TOKEN
        }),
        T0,
    );
    assert_eq!(long_note.status, 400);
    assert_eq!(json_body(&long_note)["code"], "bad");

    let unknown_choice = post_json_at(
        &temp.home,
        "/api/decide",
        &json!({
            "card": "demo-1234.d-start",
            "choice": "maybe",
            "seen": "seen",
            "token": TOKEN
        }),
        T0,
    );
    assert_eq!(unknown_choice.status, 400);
    assert_eq!(json_body(&unknown_choice)["code"], "bad");
}

#[test]
fn file_route_refuses_traversal_bad_names_symlinks_and_wrong_method() {
    let temp = TempHome::new("file-refusals");
    let slug = "demo-1234";
    write_project_file(&temp.home, slug, "page.html", "safe page");
    write_project_file(&temp.home, slug, "notes.txt", "not on the list");

    let outside = temp.root.join("outside.txt");
    fs::write(&outside, "outside secret").unwrap();
    let project_dir = temp.home.project_dir(&Slug::parse(slug).unwrap());
    std::os::unix::fs::symlink(&outside, project_dir.join("STRATEGY.md")).unwrap();

    let other_dir = temp.home.root().join("projects").join("target-dir");
    fs::create_dir_all(&other_dir).unwrap();
    fs::write(other_dir.join("page.html"), "target page").unwrap();
    std::os::unix::fs::symlink(
        &other_dir,
        temp.home.root().join("projects").join("linked-1234"),
    )
    .unwrap();

    for path in [
        "/file/../x/page.html",
        "/file/..%2Fx/page.html",
        "/file/demo-1234/../secret",
        "/file/demo-1234/notes.txt",
        "/file/demo-1234/MISSING",
        "/file/demo-1234/STRATEGY.md",
        "/file/linked-1234/page.html",
        "/file/no-such-slug/page.html",
    ] {
        let reply = get(&temp.home, path);
        assert_eq!(reply.status, 404, "{path}");
        assert!(
            !reply.body_text().contains("outside secret"),
            "leaked symlink target for {path}"
        );
        assert!(
            !reply.body_text().contains("target page"),
            "leaked linked directory for {path}"
        );
    }

    let wrong_method = post_raw_at(
        &temp.home,
        "/file/demo-1234/page.html",
        "POST",
        &post_headers(HOST),
        b"{}",
        T0,
    );
    assert_eq!(wrong_method.status, 405);
}

#[test]
fn reserved_card_cannot_be_approved_by_tap() {
    let env = TestEnv::new("serve-reserved");
    let slug = env.new_project("Build a private experiment", true, T0);
    env.tick(T0 + 10);

    let first = env.state(T0 + 10);
    let first_decision = first["decision"].as_object().expect("d-start decision");
    assert_eq!(first_decision["klass"], "ordinary");
    let (ok, _) = env.decide(
        first_decision["id"].as_str().unwrap(),
        "approve",
        first_decision["seen"].as_str().unwrap(),
        None,
        None,
        T0 + 11,
    );
    assert!(ok);
    env.tick(T0 + 25);

    env.run_ok(
        &[
            "add",
            &slug,
            "--title",
            "Go live?",
            "--lane",
            "owner",
            "--after",
            &format!("{slug}.d-start"),
        ],
        T0 + 26,
    );
    env.tick(T0 + 30);

    let state = env.state(T0 + 30);
    let reserved = state["decision"].as_object().expect("reserved decision");
    assert_eq!(reserved["klass"], "reserved");
    assert_eq!(reserved["question"], "Go live?");

    let home = home_from_path(&env.home);
    let reply = post_json_at(
        &home,
        "/api/decide",
        &json!({
            "card": reserved["id"].as_str().unwrap(),
            "choice": "approve",
            "seen": reserved["seen"].as_str().unwrap(),
            "note": "",
            "token": TOKEN
        }),
        T0 + 30,
    );
    assert_eq!(reply.status, 200);
    let result = json_body(&reply);
    assert_eq!(result["ok"], false);
    assert_eq!(result["code"], "reserved");

    let after = json_body(&get_at(&home, "/api/state", T0 + 31));
    assert_eq!(after["decision"]["klass"], "reserved");
    assert!(after["decision"]["pending"].is_null());
}

fn socket_request(port: u16, path: &str) -> Option<String> {
    let addr = format!("127.0.0.1:{port}");
    let mut stream =
        TcpStream::connect_timeout(&addr.parse().ok()?, Duration::from_millis(200)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    Some(response)
}

#[test]
fn real_socket_starts_and_answers_state() {
    let temp = TempHome::new("socket");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous_port = std::env::var_os("FACTORY_PORT");
    unsafe {
        std::env::set_var("FACTORY_PORT", port.to_string());
    }
    let server_home = temp.home.clone();
    thread::spawn(move || {
        let _ = serve::serve(&server_home);
    });

    let mut response = None;
    for _ in 0..120 {
        if let Some(raw) = socket_request(port, "/api/state")
            && (raw.starts_with("HTTP/1.1 200") || raw.starts_with("HTTP/1.0 200"))
        {
            response = Some(raw);
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    match previous_port {
        Some(value) => unsafe {
            std::env::set_var("FACTORY_PORT", value);
        },
        None => unsafe {
            std::env::remove_var("FACTORY_PORT");
        },
    }
    drop(guard);

    let raw = response.expect("server should start and answer /api/state on the test port");
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .expect("HTTP response has headers and body");
    assert!(head.contains("200"));
    let value: Value = serde_json::from_str(body).expect("state body is JSON");
    assert_eq!(value["ok"], true);
    assert!(value["token"].as_str().is_some_and(|t| t.len() == 64));
    assert!(
        !head
            .to_ascii_lowercase()
            .contains("access-control-allow-origin")
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("x-content-type-options: nosniff")
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("cache-control: no-store")
    );
}

#[test]
fn tick_panic_wrapper_returns_exit_code() {
    assert_eq!(serve::tick_exit_code(|| {}), None);
    let code = serve::tick_exit_code(|| panic!("simulated tick panic"));
    assert_eq!(code, Some(1));
}

#[test]
fn s3c_favicon_and_web_static_safety() {
    let env = TempHome::new("s3c_favicon");
    let headers = vec![("Host".to_string(), HOST.to_string())];
    let rep = serve::handle(
        &env.home,
        TOKEN,
        PORT,
        "GET",
        "/favicon.ico",
        &headers,
        b"",
        T0,
    );
    assert_eq!(rep.status, 200);
    assert!(String::from_utf8_lossy(&rep.body).contains("<svg"));

    // Static safety checks on web/*: no outside URL, no innerHTML, no inline event handler.
    let js = include_str!("../web/app.js");
    let html = include_str!("../web/index.html");
    let css = include_str!("../web/app.css");
    assert!(!js.contains("innerHTML"), "app.js must never use innerHTML");
    assert!(!js.contains("http://") && !js.contains("https://"));
    assert!(!html.contains("onclick=") && !html.contains("onload="));
    assert!(css.contains("min-height: 44px"));
    assert!(js.contains("Hermes says: Go"));
    assert!(js.contains("Health and safety"));
    assert!(js.contains("Not measured yet"));
}
