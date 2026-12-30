mod common;

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use common::TestEnv;
use serde_json::{Value, json};

const NOW: i64 = 1_798_500_000;
const SECRET_KEY: &str = "sb_secret_agent_token_998877";

fn write_exec(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[derive(Clone)]
struct MockState {
    email_done: bool,
    trained: bool,
    sender_name: String,
    postal_address: String,
    product_name: String,
    proposed_entry: String,
    active_playbook: bool,
    calls: Vec<String>,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            email_done: true,
            trained: true,
            sender_name: "Owner Name".to_string(),
            postal_address: "12 MG Road, Mumbai".to_string(),
            product_name: String::new(),
            proposed_entry: String::new(),
            active_playbook: true,
            calls: Vec::new(),
        }
    }
}

fn start_mock_salesbot(state: Arc<Mutex<MockState>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 16384];
            let Ok(n) = stream.read(&mut buf) else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("");
            let path = parts.next().unwrap_or("");

            let has_key = req
                .lines()
                .any(|l| l.eq_ignore_ascii_case(&format!("Authorization: Bearer {SECRET_KEY}")));
            let (status, body) = if !has_key {
                (401, json!({"error": "missing key"}).to_string())
            } else {
                let mut st = state.lock().unwrap();
                st.calls.push(format!("{method} {path}"));
                match (method, path) {
                    ("GET", "/api/setup-status") => (
                        200,
                        json!({
                            "checks": [
                                {"id": "email_provider", "label": "Mailbox", "done": st.email_done, "required": true, "help": "connect"},
                                {"id": "product_trained", "label": "Product", "done": st.trained, "required": true, "help": "train"},
                                {"id": "config", "label": "Config", "done": false, "required": true, "help": "cfg"}
                            ]
                        })
                        .to_string(),
                    ),
                    ("GET", "/api/company") => (
                        200,
                        json!({
                            "persona": {"name": st.sender_name, "email": "alice@secret-domain.example"},
                            "compliance": {"postal_address": st.postal_address},
                            "product": {"name": st.product_name},
                            "offer": {"proposed": {"entry": st.proposed_entry}}
                        })
                        .to_string(),
                    ),
                    ("POST", "/api/offer/suggest") => (
                        200,
                        json!({
                            "ideas": [
                                {"offer": "Generic SaaS", "finding": "other", "why": "unrelated"},
                                {"offer": "Free 14-day Mumbai shop invoice trial", "finding": "shops want fast billing", "why": "Matches LAUNCH.md contact bob@secret-domain.example"}
                            ]
                        })
                        .to_string(),
                    ),
                    ("POST", "/api/offer/propose") => {
                        st.proposed_entry = "Free 14-day Mumbai shop invoice trial".to_string();
                        (200, json!({"ok": true}).to_string())
                    }
                    ("GET", "/api/social") => {
                        let pbs = if st.active_playbook {
                            json!({"playbooks": [{"key": "launch-pb", "name": "Launch", "active": true, "platforms": ["linkedin"]}], "waiting": [], "approved": [], "recent": [], "platforms": {}, "limits": {}, "max_waiting": 5})
                        } else {
                            json!({"playbooks": [{"key": "launch-pb", "name": "Launch", "active": false, "platforms": ["linkedin"]}], "waiting": [], "approved": [], "recent": [], "platforms": {}, "limits": {}, "max_waiting": 5})
                        };
                        (200, pbs.to_string())
                    }
                    ("POST", "/api/social/posts") => (201, json!({"ok": true}).to_string()),
                    ("POST", "/api/sending/pause") => (200, json!({"ok": true}).to_string()),
                    ("GET", "/api/salesbot/status") => (200, json!({"sending_paused": "paused"}).to_string()),
                    _ => (404, json!({"error": "not found"}).to_string()),
                }
            };
            let resp = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    port
}

fn setup_sell_env(
    env: &TestEnv,
    port: u16,
    version: &str,
    backup_ok: bool,
) -> (String, String, std::path::PathBuf) {
    let parent_slug = env.new_project("Invoice app for Mumbai shops", false, NOW);
    let sell_slug = format!("{parent_slug}-sell-1");
    let sell_card = format!("{sell_slug}.sell");

    fs::create_dir_all(env.project_dir(&parent_slug)).unwrap();
    fs::write(
        env.project_dir(&parent_slug).join("LAUNCH.md"),
        "## In short\nFree 14-day Mumbai shop invoice trial.\n",
    )
    .unwrap();

    env.append_raw_events_line(&format!(
        "{}\n{}\n{}\n",
        json!({"t": NOW + 1, "type": "live", "project": parent_slug, "url": "https://shop.example.com"}),
        json!({"t": NOW + 2, "type": "project", "project": sell_slug, "title": "Sell", "text": "sell", "kind": "sell", "limit_usd": 5.0, "of": parent_slug}),
        json!({"t": NOW + 3, "type": "created", "card": sell_card, "project": sell_slug, "step": "sell", "lane": "salesbot", "reserved": false, "title": "Run SalesBot", "fields": {}, "after": [], "before": null, "ask": null})
    ));

    let fake_home = env.root.join("user_home");
    let sb_dir = fake_home.join("salesbot");
    fs::create_dir_all(sb_dir.join("data")).unwrap();
    fs::create_dir_all(sb_dir.join(".venv").join("bin")).unwrap();
    fs::write(
        sb_dir.join("pyproject.toml"),
        format!("[project]\nname = \"salesbot\"\nversion = \"{version}\"\n"),
    )
    .unwrap();
    fs::write(sb_dir.join("data").join("agent-token"), SECRET_KEY).unwrap();
    write_exec(&sb_dir.join(".venv").join("bin").join("salesbot"), "exit 0");

    let backup_dir = fake_home
        .join("Projects")
        .join("9-sales and marketing system -OPS");
    fs::create_dir_all(&backup_dir).unwrap();
    write_exec(
        &backup_dir.join("salesbot-backup.sh"),
        if backup_ok { "exit 0" } else { "exit 1" },
    );

    // Fake systemctl for salesbot_check.sh
    write_exec(&env.fake_bin.join("systemctl"), "echo active\nexit 0");

    // Fake ssh: handles sell-node, salesbot@203.0.113.70 (runs script locally against mock HTTP), and orca ask_free
    let fh = fake_home.to_string_lossy().to_string();
    write_exec(
        &env.fake_bin.join("ssh"),
        &format!(
            r#"
cmd="$*"
case "$cmd" in
  *"root@203.0.113.14"*)
    case "$cmd" in
      *"pct status 901"*) echo "status: stopped"; exit 0 ;;
      *"pct start 901"*) exit 0 ;;
    esac
    exit 0
    ;;
  *"salesbot@203.0.113.70"*)
    HOME="{fh}" SELLBIRD_URL="http://127.0.0.1:{port}" sh -s
    exit $?
    ;;
  *)
    script=$(cat)
    nonce=$(printf '%s\n' "$script" | sed -n 's/.*===BEGIN_\([0-9a-f]*\)===.*/\1/p' | head -n 1)
    if [ -n "$nonce" ]; then
      b64=$(printf '[{{"platform":"linkedin","body":"Try our invoice tool today."}}]' | base64 -w 0)
      printf '===BEGIN_%s===\nRC:0\nOUT_B64:%s\n===END_%s===\n' "$nonce" "$b64" "$nonce"
    fi
    exit 0
    ;;
esac
"#
        ),
    );

    (sell_slug, sell_card, fake_home)
}

fn run_sell_cmd(env: &TestEnv, fake_home: &Path, card: &str, run: u32) -> Value {
    let bin = env!("CARGO_BIN_EXE_factory");
    let out = std::process::Command::new(bin)
        .args(["_run", card, &run.to_string()])
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", (NOW + 10).to_string())
        .env("FACTORY_BIN", bin)
        .env("HOME", fake_home)
        .env("PATH", env.path_env())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let p = env
        .home
        .join("runs")
        .join(card)
        .join(run.to_string())
        .join("result.json");
    serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn sell_happy_path_and_no_secret_or_email_leak() {
    let env = TestEnv::new("sell-happy");
    let state = Arc::new(Mutex::new(MockState::default()));
    let port = start_mock_salesbot(state.clone());
    let (sell_slug, sell_card, fake_home) = setup_sell_env(&env, port, "0.5.0", true);

    let res = run_sell_cmd(&env, &fake_home, &sell_card, 1);
    assert_eq!(res["ok"], true, "res={res}");

    let sell_md = fs::read_to_string(env.project_dir(&sell_slug).join("SELL.md")).unwrap();
    assert!(sell_md.starts_with("## In short"));
    assert!(sell_md.contains("Nothing is sent until you approve it in SalesBot."));
    assert!(sell_md.contains("Free 14-day Mumbai shop invoice trial"));
    assert!(sell_md.contains("Drafted 1 social posts."));
    assert!(!sell_md.contains(SECRET_KEY));
    assert!(!sell_md.contains('@'));

    let res_str = res.to_string();
    assert!(!res_str.contains(SECRET_KEY));
    assert!(!res_str.contains('@'));
}

#[test]
fn sell_blocks_on_old_version_missing_mailbox_and_failed_backup() {
    // 1. Old version 0.4.0
    let env1 = TestEnv::new("sell-old-ver");
    let port1 = start_mock_salesbot(Arc::new(Mutex::new(MockState::default())));
    let (_, card1, fh1) = setup_sell_env(&env1, port1, "0.4.0", true);
    let r1 = run_sell_cmd(&env1, &fh1, &card1, 1);
    assert_eq!(r1["blocked"], true);
    assert_eq!(r1["reason"], "SalesBot needs its update first.");

    // 2. Missing mailbox
    let env2 = TestEnv::new("sell-no-mail");
    let st2 = Arc::new(Mutex::new(MockState {
        email_done: false,
        ..MockState::default()
    }));
    let port2 = start_mock_salesbot(st2);
    let (_, card2, fh2) = setup_sell_env(&env2, port2, "0.5.0", true);
    let r2 = run_sell_cmd(&env2, &fh2, &card2, 1);
    assert_eq!(r2["blocked"], true);
    assert_eq!(r2["reason"], "Connect a mailbox in SalesBot first.");

    // 3. Second product with failed backup
    let env3 = TestEnv::new("sell-bad-backup");
    let st3 = Arc::new(Mutex::new(MockState {
        product_name: "OtherProduct".to_string(),
        ..MockState::default()
    }));
    let port3 = start_mock_salesbot(st3);
    let (_, card3, fh3) = setup_sell_env(&env3, port3, "0.5.0", false);
    let r3 = run_sell_cmd(&env3, &fh3, &card3, 1);
    assert_eq!(r3["blocked"], true);
    assert_eq!(
        r3["reason"],
        "SalesBot's backup failed, so nothing was changed."
    );
}

#[test]
fn sell_no_active_playbook_and_resume_skips_proposed_offer() {
    let env = TestEnv::new("sell-resume");
    let st = Arc::new(Mutex::new(MockState {
        active_playbook: false,
        proposed_entry: "Already Proposed Offer".to_string(),
        ..MockState::default()
    }));
    let port = start_mock_salesbot(st.clone());
    let (sell_slug, sell_card, fake_home) = setup_sell_env(&env, port, "0.5.0", true);

    // Seed meta.json at phase "offer" with matching proposed_offer -> should not call suggest/propose
    let run_dir = env.home.join("runs").join(&sell_card).join("1");
    fs::create_dir_all(&run_dir).unwrap();
    fs::write(
        run_dir.join("meta.json"),
        serde_json::to_string(&json!({
            "phase": "offer",
            "trained_url": "https://shop.example.com",
            "proposed_offer": "Already Proposed Offer"
        }))
        .unwrap(),
    )
    .unwrap();

    let res = run_sell_cmd(&env, &fake_home, &sell_card, 1);
    assert_eq!(res["ok"], true, "res={res}");

    let calls = st.lock().unwrap().calls.clone();
    assert!(!calls.iter().any(|c| c.contains("/api/offer/suggest")));
    assert!(!calls.iter().any(|c| c.contains("/api/offer/propose")));

    let sell_md = fs::read_to_string(env.project_dir(&sell_slug).join("SELL.md")).unwrap();
    assert!(sell_md.contains("No posts drafted: switch on a playbook in SalesBot."));
}

#[test]
fn sell_resume_posts_training_timeout_and_cleanup_pauses_sending() {
    let env = TestEnv::new("sell-s5b-extra");
    let st = Arc::new(Mutex::new(MockState::default()));
    let port = start_mock_salesbot(st.clone());
    let (sell_slug, sell_card, fake_home) = setup_sell_env(&env, port, "0.5.0", true);

    // Resume at phase "posts" with posts_drafted=2 -> must NOT call /api/social/posts again
    let run_dir = env.home.join("runs").join(&sell_card).join("1");
    fs::create_dir_all(&run_dir).unwrap();
    fs::write(
        run_dir.join("meta.json"),
        serde_json::to_string(&json!({
            "phase": "posts",
            "trained_url": "https://shop.example.com",
            "proposed_offer": "Offer A",
            "posts_drafted": 2
        }))
        .unwrap(),
    )
    .unwrap();
    let res = run_sell_cmd(&env, &fake_home, &sell_card, 1);
    assert_eq!(res["ok"], true, "res={res}");
    assert!(
        !st.lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.contains("/api/social/posts"))
    );

    // Training timeout (exit 124) fails cleanly
    write_exec(
        &fake_home
            .join("salesbot")
            .join(".venv")
            .join("bin")
            .join("salesbot"),
        "exit 124",
    );
    let run2_dir = env.home.join("runs").join(&sell_card).join("2");
    fs::create_dir_all(&run2_dir).unwrap();
    fs::write(
        run2_dir.join("meta.json"),
        serde_json::to_string(&json!({"phase": "train"})).unwrap(),
    )
    .unwrap();
    let res2 = run_sell_cmd(&env, &fake_home, &sell_card, 2);
    assert_eq!(res2["ok"], false);

    env.append_raw_events_line(&format!(
        "{}\n",
        json!({"t": NOW + 4, "type": "launched", "card": sell_card, "run": 2, "attempt": 1, "limit": 3600, "effort": "low"})
    ));

    // _cleanup on a sell project pauses sending via POST /api/sending/pause
    let bin = env!("CARGO_BIN_EXE_factory");
    let out = std::process::Command::new(bin)
        .args(["_cleanup", &sell_slug])
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", (NOW + 20).to_string())
        .env("FACTORY_BIN", bin)
        .env("HOME", &fake_home)
        .env("PATH", env.path_env())
        .output()
        .unwrap();
    // The fake builder box does not answer, so the clean-up as a whole reports a failure;
    // the emails must be paused all the same.
    assert!(!out.status.success());
    let calls = st.lock().unwrap().calls.clone();
    assert!(calls.iter().any(|c| c == "POST /api/sending/pause"));
    assert!(calls.iter().any(|c| c == "GET /api/salesbot/status"));
}

#[test]
fn cleanup_pauses_only_a_started_and_unwanted_sale() {
    let bin = env!("CARGO_BIN_EXE_factory");
    for (name, launched, sales_on, want_pause) in [
        ("never-started", false, false, false),
        ("running-well", true, true, false),
        ("stopped", true, false, true),
    ] {
        let env = TestEnv::new(name);
        let st = Arc::new(Mutex::new(MockState::default()));
        let port = start_mock_salesbot(st.clone());
        let (slug, card, fake_home) = setup_sell_env(&env, port, "0.5.0", true);
        if launched {
            env.append_raw_events_line(&format!(
                "{}\n",
                json!({"t": NOW + 4, "type": "launched", "card": card, "run": 1, "attempt": 1, "limit": 3600, "effort": "low"})
            ));
        }
        if sales_on {
            env.append_raw_events_line(&format!(
                "{}\n",
                json!({"t": NOW + 5, "type": "sales", "project": slug, "on": true})
            ));
        }
        std::process::Command::new(bin)
            .args(["_cleanup", &slug])
            .env("FACTORY_HOME", &env.home)
            .env("FACTORY_NOW", (NOW + 20).to_string())
            .env("FACTORY_BIN", bin)
            .env("HOME", &fake_home)
            .env("PATH", env.path_env())
            .output()
            .unwrap();
        let calls = st.lock().unwrap().calls.clone();
        let paused = calls.iter().any(|c| c == "POST /api/sending/pause");
        assert_eq!(paused, want_pause, "{name}: {calls:?}");
    }
}
