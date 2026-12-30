mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use common::TestEnv;
use serde_json::{Value, json};

const T0: i64 = 1_767_000_000;

fn write_fake(dir: &Path, name: &str, body: &str) {
    let p = dir.join(name);
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
}

fn run_slow(env: &TestEnv, user_home: &Path, now: i64) -> Value {
    let bin = env!("CARGO_BIN_EXE_factory");
    let out = Command::new(bin)
        .args(["_slow"])
        .env("HOME", user_home)
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", now.to_string())
        .env("FACTORY_BIN", bin)
        .env("PATH", env.path_env())
        .output()
        .expect("run _slow");
    assert!(
        out.status.success(),
        "_slow failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let clock = fs::read_to_string(env.home.join("clock.json")).unwrap();
    serde_json::from_str(&clock).unwrap()
}

fn run_real_python(script: &str, args: &[&str]) {
    let out = Command::new("/usr/bin/python3")
        .arg("-c")
        .arg(script)
        .args(args)
        .output()
        .expect("run python3 for sqlite setup");
    assert!(
        out.status.success(),
        "sqlite setup failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn slow_ai_use_and_paused_earlier_real_sqlite_good_and_bad_schema() {
    let env = TestEnv::new("slow_sqlite");
    let user_home = env.root.join("user_home");
    let hermes = user_home.join(".hermes");
    fs::create_dir_all(hermes.join("kanban/boards/main")).unwrap();
    fs::create_dir_all(hermes.join("kanban/boards/_hidden")).unwrap();

    // Let python3 in fake_bin delegate to /usr/bin/python3 for real sqlite3 queries.
    write_fake(&env.fake_bin, "python3", "exec /usr/bin/python3 \"$@\"");
    write_fake(&env.fake_bin, "ip", "echo 'default via 203.0.113.1'");
    write_fake(
        &env.fake_bin,
        "worker-ide",
        "echo '{\"result\":{\"runtime\":{\"state\":\"ready\",\"reachable\":true}}}'",
    );
    write_fake(
        &env.fake_bin,
        "curl",
        "echo '{\"health\":{\"disk_free\":50,\"mem_pct\":40}}'",
    );

    // Create real state.db with measured `sessions` schema.
    let state_db = hermes.join("state.db");
    run_real_python(
        r#"
import sqlite3, sys
con = sqlite3.connect(sys.argv[1])
now = float(sys.argv[2])
con.execute("CREATE TABLE sessions(id TEXT, source TEXT, parent_session_id TEXT, started_at REAL, estimated_cost_usd REAL, actual_cost_usd REAL)")
# This week: actual > 0 uses actual (1.50); actual == 0 uses estimated (0.75) => 2.25
con.execute("INSERT INTO sessions VALUES('s1','cli',NULL,?,0.50,1.50)", (now - 100,))
con.execute("INSERT INTO sessions VALUES('s2','cli',NULL,?,0.75,0.0)", (now - 200,))
# Last week: 3.25
con.execute("INSERT INTO sessions VALUES('s3','cli',NULL,?,3.25,NULL)", (now - 8*86400,))
con.commit()
"#,
        &[state_db.to_str().unwrap(), &T0.to_string()],
    );

    // Create real kanban.db in `main` and `_hidden`.
    let main_kb = hermes.join("kanban/boards/main/kanban.db");
    let hidden_kb = hermes.join("kanban/boards/_hidden/kanban.db");
    for (p, title) in [(&main_kb, "Blocked task 1"), (&hidden_kb, "Should skip")] {
        run_real_python(
            r#"
import sqlite3, sys
con = sqlite3.connect(sys.argv[1])
con.execute("CREATE TABLE tasks(status TEXT, title TEXT)")
con.execute("INSERT INTO tasks VALUES('blocked', ?)", (sys.argv[2],))
con.execute("INSERT INTO tasks VALUES('open', 'Not blocked')")
con.commit()
"#,
            &[p.to_str().unwrap(), title],
        );
    }

    // Add a factory result event worth $0.40 this week.
    let ev = json!({
        "t": T0 - 50,
        "type": "result",
        "card": "demo-1234.strategy",
        "run": 1,
        "ok": true,
        "usd": 0.40
    });
    env.append_raw_events_line(&format!("{ev}\n"));

    let clock = run_slow(&env, &user_home, T0);
    assert_eq!(clock["builder"], "ok");
    let usage = &clock["usage"];
    assert!((usage["this_week_usd"].as_f64().unwrap() - 2.25).abs() < 1e-6);
    assert!((usage["last_week_usd"].as_f64().unwrap() - 3.25).abs() < 1e-6);
    assert!((usage["factory_week_usd"].as_f64().unwrap() - 0.40).abs() < 1e-6);

    let paused = clock["paused_earlier"].as_array().unwrap();
    assert_eq!(paused.len(), 1);
    assert_eq!(paused[0]["title"], "Blocked task 1");
    assert_eq!(paused[0]["board"], "main");

    // Now replace both DBs with WRONG schemas -> must become null (unknown), NEVER 0 or []!
    fs::remove_file(&state_db).unwrap();
    run_real_python(
        "import sqlite3, sys; c=sqlite3.connect(sys.argv[1]); c.execute('CREATE TABLE wrong(x INT)'); c.commit()",
        &[state_db.to_str().unwrap()],
    );
    fs::remove_file(&main_kb).unwrap();
    run_real_python(
        "import sqlite3, sys; c=sqlite3.connect(sys.argv[1]); c.execute('CREATE TABLE wrong(x INT)'); c.commit()",
        &[main_kb.to_str().unwrap()],
    );
    let clock2 = run_slow(&env, &user_home, T0 + 4000);
    assert!(
        clock2["usage"].is_null(),
        "wrong schema must yield null usage"
    );
    assert!(
        clock2["paused_earlier"].is_null(),
        "wrong schema must yield null paused_earlier"
    );
}

#[test]
fn slow_watched_things_thresholds_and_offline() {
    let env = TestEnv::new("slow_health");
    let user_home = env.root.join("user_home");
    fs::create_dir_all(&user_home).unwrap();

    // 1. Offline laptop (no default route): nothing is counted as down!
    write_fake(&env.fake_bin, "ip", "exit 0");
    write_fake(&env.fake_bin, "worker-ide", "exit 1");
    write_fake(&env.fake_bin, "curl", "exit 1");
    write_fake(&env.fake_bin, "systemctl", "exit 3");

    let clock_off = run_slow(&env, &user_home, T0);
    assert_eq!(clock_off["builder"], "unknown");
    assert!(clock_off["down_since"].as_object().unwrap().is_empty());

    // 2. Online: builder unreachable, memory down, hermes down, disk < 10GB, mem > 95% (1st reading).
    write_fake(&env.fake_bin, "ip", "echo 'default via 203.0.113.1'");
    write_fake(
        &env.fake_bin,
        "worker-ide",
        "echo '{\"result\":{\"runtime\":{\"reachable\":false}}}'",
    );
    write_fake(
        &env.fake_bin,
        "curl",
        r#"
for a in "$@"; do
  case "$a" in
    *8888*) exit 1 ;;
    *8901*) echo '{"health":{"disk_free":8.5,"mem_pct":96.2}}'; exit 0 ;;
  esac
done
exit 1
"#,
    );

    let clock1 = run_slow(&env, &user_home, T0 + 60);
    assert_eq!(clock1["builder"], "unreachable");
    let ds1 = clock1["down_since"].as_object().unwrap();
    assert!(ds1.contains_key("builder"));
    assert!(ds1.contains_key("memory"));
    assert!(ds1.contains_key("hermes"));
    assert!(ds1.contains_key("laptop_disk"));
    // Memory > 95% requires TWO readings in a row!
    assert!(!ds1.contains_key("laptop_memory"));

    // 2nd reading in a row with mem_pct > 95%: now `laptop_memory` is marked down.
    let clock2 = run_slow(&env, &user_home, T0 + 120);
    assert!(
        clock2["down_since"]
            .as_object()
            .unwrap()
            .contains_key("laptop_memory")
    );
}
