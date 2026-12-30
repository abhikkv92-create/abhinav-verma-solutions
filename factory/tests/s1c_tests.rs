mod common;

use std::fs;
use std::process::Command;

use common::{TestEnv, count_events, find_decision};
use serde_json::json;

const T0: i64 = 1_767_000_000;

fn run_with_tz(env: &TestEnv, args: &[&str], now: i64, tz: &str) -> std::process::Output {
    let bin = env!("CARGO_BIN_EXE_factory");
    Command::new(bin)
        .args(args)
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", now.to_string())
        .env("FACTORY_BIN", bin)
        .env("TZ", tz)
        .env("PATH", env.path_env())
        .output()
        .expect("failed to run factory")
}

// ---------------------------------------------------------------------------
// 1. Undo window: tick 1s after click applies nothing; tick after 10s does
// ---------------------------------------------------------------------------

#[test]
fn s1c_1_undo_window_blocks_early_apply() {
    let env = TestEnv::new("s1c_1_undo");
    let slug = env.new_project("Undo window test", true, T0);
    let d_start = format!("{slug}.d-start");
    let design = format!("{slug}.design");

    env.tick(T0 + 10);
    let st = env.state(T0 + 10);
    let dec = find_decision(&st).unwrap();
    assert_eq!(dec["id"], d_start);

    // Click approve at T0 + 12 (apply_after = T0 + 22).
    assert!(
        env.decide(
            &d_start,
            "approve",
            dec["seen"].as_str().unwrap(),
            None,
            None,
            T0 + 12
        )
        .0
    );

    // Tick 1 second later (T0 + 13): applies nothing and starts nothing.
    env.tick(T0 + 13);
    assert_eq!(count_events(&env.events(), "applied", Some(&d_start)), 0);
    assert_eq!(count_events(&env.events(), "launched", Some(&design)), 0);

    // Tick after 10 seconds (T0 + 22): applies d-start and launches design.
    env.tick(T0 + 22);
    assert_eq!(count_events(&env.events(), "applied", Some(&d_start)), 1);
    assert_eq!(count_events(&env.events(), "launched", Some(&design)), 1);
}

// ---------------------------------------------------------------------------
// 2. Pending reject blocks ready step until undone
// ---------------------------------------------------------------------------

#[test]
fn s1c_2_pending_reject_blocks_ready_step_until_undone() {
    let env = TestEnv::new("s1c_2_reject");
    let slug = env.new_project("Pending reject test", true, T0);
    let d_start = format!("{slug}.d-start");
    let design = format!("{slug}.design");

    // Approve d-start so design becomes ready, then add an ordinary decision card alongside it.
    env.tick(T0 + 10);
    let st = env.state(T0 + 10);
    let dec = find_decision(&st).unwrap();
    assert!(
        env.decide(
            &d_start,
            "approve",
            dec["seen"].as_str().unwrap(),
            None,
            None,
            T0 + 11
        )
        .0
    );
    // Add an ordinary decision card that is ready right after d-start.
    let extra = env.run_ok(
        &[
            "add",
            &slug,
            "--title",
            "Pause or stop?",
            "--lane",
            "owner",
            "--after",
            &d_start,
            "--ordinary",
        ],
        T0 + 12,
    );
    // Apply d-start and launch design (run 1); then fail design once so design is ready for run 2.
    env.tick(T0 + 25);
    assert_eq!(count_events(&env.events(), "launched", Some(&design)), 1);
    env.write_result(&design, 1, false, false, "transient", 0.0);
    env.kill_unit(&design, 1, 1);

    // Reject `extra` at T0 + 26 (apply_after = T0 + 36) BEFORE the next tick.
    let st2 = env.state(T0 + 26);
    let dec2 = find_decision(&st2).unwrap();
    assert_eq!(dec2["id"], extra);
    let seen_extra = dec2["seen"].as_str().unwrap().to_string();
    assert!(
        env.decide(&extra, "reject", &seen_extra, None, None, T0 + 26)
            .0
    );

    // Tick at T0 + 27 (inside reject undo window): collects design r1 failure, so design is Ready,
    // but must NOT launch run 2 because a reject is pending!
    env.tick(T0 + 27);
    assert_eq!(count_events(&env.events(), "launched", Some(&design)), 1);

    // Undo the reject at T0 + 28, then tick at T0 + 29: now design run 2 starts!
    assert!(
        env.decide(&extra, "undo", &seen_extra, None, None, T0 + 28)
            .0
    );
    env.tick(T0 + 29);
    assert_eq!(count_events(&env.events(), "launched", Some(&design)), 2);
}

// ---------------------------------------------------------------------------
// 4. Weekly upkeep catch-up: off Saturday -> Wednesday starts on Wednesday, once
// ---------------------------------------------------------------------------

#[test]
fn s1c_4_upkeep_catches_up_on_wednesday_once() {
    let env = TestEnv::new("s1c_4_upkeep");
    // 2026-12-26 12:00 UTC = Saturday 17:30 IST.
    let sat: i64 = 1_798_286_400;
    // First tick on Saturday: must NOT create upkeep for the previous Sunday.
    assert!(
        run_with_tz(&env, &["tick"], sat, "Asia/Kolkata")
            .status
            .success()
    );
    assert_eq!(count_events(&env.events(), "project", None), 0);

    // Laptop is off until Wednesday 2026-12-30 10:00 UTC (15:30 IST).
    let wed: i64 = sat + 4 * 86400;
    assert!(
        run_with_tz(&env, &["tick"], wed, "Asia/Kolkata")
            .status
            .success()
    );
    let evs = env.events();
    let upkeeps: Vec<&str> = evs
        .iter()
        .filter(|e| {
            e.get("type").and_then(|v| v.as_str()) == Some("project")
                && e.get("kind").and_then(|v| v.as_str()) == Some("upkeep")
        })
        .filter_map(|e| e.get("project").and_then(|v| v.as_str()))
        .collect();
    assert_eq!(upkeeps, vec!["upkeep-2026-12-27"]);

    // Another tick on Wednesday does not create a second upkeep.
    assert!(
        run_with_tz(&env, &["tick"], wed + 60, "Asia/Kolkata")
            .status
            .success()
    );
    let count = env
        .events()
        .iter()
        .filter(|e| e.get("type").and_then(|v| v.as_str()) == Some("project"))
        .count();
    assert_eq!(count, 1);
}

// ---------------------------------------------------------------------------
// 5 & 6. mark_live guards and LiveUrl validation
// ---------------------------------------------------------------------------

#[test]
fn s1c_5_6_mark_live_guards_and_url_validation() {
    let env = TestEnv::new("s1c_5_6_live");
    let idea = env.new_project("Idea for live check", false, T0);
    let exp = env.new_project("Experiment cannot go live", true, T0 + 1);
    let rej = env.new_project("Rejected idea", true, T0 + 2);

    // Before d-live approval: both --url and --not-now refused.
    let out1 = env.run(&["live", &idea, "--url", "https://app.example.com"], T0 + 5);
    assert!(!out1.status.success());
    assert!(
        String::from_utf8_lossy(&out1.stderr)
            .contains("This project is not approved to go live yet.")
    );
    let out2 = env.run(&["live", &idea, "--not-now"], T0 + 5);
    assert!(!out2.status.success());

    // Experiment (no d-live/smoke): refused.
    let out3 = env.run(&["live", &exp, "--url", "https://exp.example.com"], T0 + 5);
    assert!(!out3.status.success());

    // Rejected project: refused.
    env.tick(T0 + 10);
    let st = env.state(T0 + 10);
    let dec = find_decision(&st).unwrap();
    assert!(
        env.decide(
            dec["id"].as_str().unwrap(),
            "reject",
            dec["seen"].as_str().unwrap(),
            None,
            None,
            T0 + 11
        )
        .0
    );
    env.tick(T0 + 25);
    let out4 = env.run(&["live", &rej, "--not-now"], T0 + 30);
    assert!(!out4.status.success());
    assert_eq!(count_events(&env.events(), "live", None), 0);

    // Walk a clean `idea` to approved d-live, then test invalid LiveUrls.
    let env2 = TestEnv::new("s1c_6_urls");
    let idea2 = env2.new_project("Idea for URL validation", false, T0);
    let mut t = T0 + 10;
    for (step, next_dec, reserved) in [
        ("strategy", Some("d-worth"), false),
        ("design", Some("d-build"), false),
        ("build", None, false),
        ("check", None, false),
        ("launch", Some("d-live"), true),
    ] {
        env2.tick(t);
        let card = format!("{idea2}.{step}");
        env2.write_result(&card, 1, true, false, "", 0.0);
        env2.kill_unit(&card, 1, 1);
        t += 10;
        env2.tick(t);
        if let Some(d) = next_dec {
            let st = env2.state(t);
            let dec = find_decision(&st).unwrap();
            let chat = if reserved { Some("go live") } else { None };
            assert!(
                env2.decide(
                    &format!("{idea2}.{d}"),
                    "approve",
                    dec["seen"].as_str().unwrap(),
                    None,
                    chat,
                    t + 1
                )
                .0
            );
            t += 15;
            env2.tick(t);
        }
    }

    for bad in [
        "http://app.example.com",
        "https://localhost/app",
        "https://127.0.0.1/app",
        "https://203.0.113.10",
        "https://user@app.example.com",
        "https://app.example.com:8443",
        "https://app.example.com?q=1",
        "https://app.example.com/a\"b",
        "https://nodot",
    ] {
        let out = env2.run(&["live", &idea2, "--url", bad], t + 1);
        assert!(!out.status.success(), "expected {bad} to be rejected");
    }

    // Valid https URL with path succeeds.
    env2.run_ok(
        &["live", &idea2, "--url", "https://app.example.com/v1/home"],
        t + 2,
    );
    assert_eq!(count_events(&env2.events(), "live", None), 1);
}

// ---------------------------------------------------------------------------
// 7. Health exact watched name (`fee` vs `fee-test`)
// ---------------------------------------------------------------------------

#[test]
fn s1c_7_health_exact_watched_name() {
    let env = TestEnv::new("s1c_7_health");
    // Both `fee` and `fee-test` are down for > 30 min.
    let clock = json!({
        "measured_at": T0 + 2000,
        "builder": "ok",
        "builder_at": T0 + 2000,
        "down_since": {
            "fee": T0 + 100,
            "fee-test": T0 + 100
        }
    });
    fs::write(
        env.home.join("clock.json"),
        serde_json::to_string(&clock).unwrap(),
    )
    .unwrap();
    env.tick(T0 + 2000);

    let health_projs: Vec<String> = env
        .events()
        .iter()
        .filter(|e| {
            e.get("type").and_then(|v| v.as_str()) == Some("project")
                && e.get("kind").and_then(|v| v.as_str()) == Some("health")
        })
        .filter_map(|e| {
            e.get("text")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .collect();
    assert_eq!(health_projs.len(), 2);
    assert!(health_projs.contains(&"fee".to_string()));
    assert!(health_projs.contains(&"fee-test".to_string()));

    // Now `fee` recovers while `fee-test` is still down: ONLY `fee` closes!
    let clock2 = json!({
        "measured_at": T0 + 2100,
        "builder": "ok",
        "builder_at": T0 + 2100,
        "down_since": {
            "fee-test": T0 + 100
        }
    });
    fs::write(
        env.home.join("clock.json"),
        serde_json::to_string(&clock2).unwrap(),
    )
    .unwrap();
    env.tick(T0 + 2100);

    let closed_count = env
        .events()
        .iter()
        .filter(|e| e.get("type").and_then(|v| v.as_str()) == Some("closed"))
        .count();
    assert_eq!(closed_count, 1, "only `fee` should close, not `fee-test`");
}
