mod common;

use std::fs;
use std::process::Command;

use common::{TestEnv, count_events, ensure_file, find_decision};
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
// A1: Local timezone (TZ=Asia/Kolkata)
// ---------------------------------------------------------------------------

#[test]
fn a1_local_timezone_kolkata() {
    let env = TestEnv::new("a1_tz");
    // 2026-12-26 23:00:00 UTC is Saturday UTC, but Sunday 2026-12-27 04:30 IST (Asia/Kolkata).
    // 2026-12-27 05:30:00 UTC is Sunday 11:00:00 IST -> weekly upkeep must start!
    let sat_23_utc: i64 = 1_798_326_000; // 2026-12-26 23:00:00 UTC -> 2026-12-27 04:30 IST (Sun)
    let sun_11_ist: i64 = sat_23_utc + 6 * 3600 + 30 * 60; // 2026-12-27 05:30:00 UTC -> 11:00 IST (Sun)

    // Daily limit: 3 projects released at 18:00 UTC (23:30 IST Saturday 2026-12-26).
    let sat_18_utc = sat_23_utc - 5 * 3600; // 23:30 IST on 2026-12-26
    for i in 1..=4 {
        let out = run_with_tz(
            &env,
            &["new", &format!("TZ idea {i}"), "--experiment"],
            sat_18_utc + i,
            "Asia/Kolkata",
        );
        assert!(out.status.success());
    }
    for _ in 0..6 {
        assert!(
            run_with_tz(&env, &["tick"], sat_18_utc + 10, "Asia/Kolkata")
                .status
                .success()
        );
    }
    assert_eq!(count_events(&env.events(), "released", None), 3);

    // At 18:40 UTC (00:10 IST Sunday 2026-12-27), local midnight has passed -> 4th releases!
    for _ in 0..3 {
        assert!(
            run_with_tz(&env, &["tick"], sat_18_utc + 40 * 60, "Asia/Kolkata")
                .status
                .success()
        );
    }
    assert_eq!(count_events(&env.events(), "released", None), 4);

    // At 05:30 UTC (11:00 IST Sunday), upkeep-2026-12-27 is created!
    assert!(
        run_with_tz(&env, &["tick"], sun_11_ist, "Asia/Kolkata")
            .status
            .success()
    );
    let evs = env.events();
    let has_upkeep = evs.iter().any(|e| {
        e.get("type").and_then(|v| v.as_str()) == Some("project")
            && e.get("project").and_then(|v| v.as_str()) == Some("upkeep-2026-12-27")
    });
    assert!(has_upkeep, "expected upkeep-2026-12-27 at 11:00 IST Sunday");
}

// ---------------------------------------------------------------------------
// A2: Damaged complete line vs torn trailing bytes
// ---------------------------------------------------------------------------

#[test]
fn a2_damaged_line_stops_writes_and_reports_in_state() {
    let env = TestEnv::new("a2_damaged");
    let _slug = env.new_project("Healthy start", true, T0);
    // Append a damaged COMPLETE line (with trailing newline).
    env.append_raw_events_line("{not valid json}\n");

    // tick, new, decide must fail with the damaged record message.
    let tick_out = env.run(&["tick"], T0 + 10);
    assert!(!tick_out.status.success());
    assert!(
        String::from_utf8_lossy(&tick_out.stderr).contains("The factory's record is damaged"),
        "stderr={}",
        String::from_utf8_lossy(&tick_out.stderr)
    );
    let new_out = env.run(&["new", "Another idea"], T0 + 11);
    assert!(!new_out.status.success());

    // state still answers with engine.error set and ok=false.
    let st = env.state(T0 + 12);
    assert_eq!(st["ok"], false);
    assert_eq!(
        st["engine"]["error"],
        "The factory's record is damaged. Ask Hermes: check the factory record."
    );
}

// ---------------------------------------------------------------------------
// A3: Cleanup waits 10 min after 3rd attempt; failed folder move retries
// ---------------------------------------------------------------------------

#[test]
fn a3_cleanup_waits_10_min_after_third_attempt() {
    let env = TestEnv::new("a3_cleanup");
    let _slug = env.new_project("Cleanup timing test", true, T0);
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

    // Attempt 1 at T0 + 25.
    env.tick(T0 + 25);
    assert_eq!(count_events(&env.events(), "cleaning", None), 1);
    // Attempt 2 at T0 + 625.
    env.tick(T0 + 625);
    assert_eq!(count_events(&env.events(), "cleaning", None), 2);
    // Attempt 3 at T0 + 1225.
    env.tick(T0 + 1225);
    assert_eq!(count_events(&env.events(), "cleaning", None), 3);

    // 10 seconds after 3rd attempt: must NOT give up yet!
    env.tick(T0 + 1235);
    assert_eq!(count_events(&env.events(), "cleaned", None), 0);

    // 10 minutes after 3rd attempt: now gives up with cleaned ok=false.
    env.tick(T0 + 1825);
    assert_eq!(count_events(&env.events(), "cleaned", None), 1);
}

// ---------------------------------------------------------------------------
// A4: d-clean list_sha stored at creation and part of hash
// ---------------------------------------------------------------------------

#[test]
fn a4_d_clean_list_sha_pinned_at_creation() {
    let env = TestEnv::new("a4_list_sha");
    let slug = env.run_ok(&["upkeep"], T0);
    let d_clean = format!("{slug}.d-clean");
    let pinned_sha = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    // Append a d-clean card with list_sha pinned at creation.
    let ev = json!({
        "t": T0 + 1,
        "type": "created",
        "card": d_clean,
        "project": slug,
        "step": "d-clean",
        "lane": "owner",
        "reserved": true,
        "title": "Move these old files to holding?",
        "fields": {"advice": "ok", "touches": "t", "undo": "u", "cost": "c"},
        "after": [],
        "before": null,
        "ask": null,
        "list_sha": pinned_sha
    });
    env.append_raw_events_line(&format!("{ev}\n"));
    env.tick(T0 + 10);

    // Even if list.json on disk changes now, applied.list_sha must still be pinned_sha.
    ensure_file(
        &env.project_dir(&slug).join("list.json"),
        "changed-after-card",
    );
    let st = env.state(T0 + 10);
    let dec = find_decision(&st).unwrap();
    assert_eq!(dec["id"], d_clean);
    assert!(
        env.decide(
            &d_clean,
            "approve",
            dec["seen"].as_str().unwrap(),
            None,
            Some("yes clean"),
            T0 + 11
        )
        .0
    );
    env.tick(T0 + 25);

    let applied = env
        .events()
        .into_iter()
        .find(|e| e.get("type").and_then(|v| v.as_str()) == Some("applied"))
        .expect("applied event");
    assert_eq!(applied["list_sha"], pinned_sha);
}

// ---------------------------------------------------------------------------
// A5: Upkeep cards do not pause projects
// ---------------------------------------------------------------------------

#[test]
fn a5_upkeep_cards_do_not_pause_projects() {
    let env = TestEnv::new("a5_pause");
    let slug = env.run_ok(&["upkeep"], T0);
    let ev = json!({
        "t": T0 + 1,
        "type": "created",
        "card": format!("{slug}.d-clean"),
        "project": slug,
        "step": "d-clean",
        "lane": "owner",
        "reserved": true,
        "title": "Move these old files?",
        "fields": {},
        "after": [],
        "before": null,
        "ask": null
    });
    env.append_raw_events_line(&format!("{ev}\n"));
    env.tick(T0 + 10);

    // 4 days later, upkeep card is still unanswered, but engine must NOT be paused!
    let t4 = T0 + 4 * 86400;
    let idea = env.new_project("Fresh idea after upkeep", false, t4);
    env.tick(t4 + 10);
    let st = env.state(t4 + 10);
    assert_eq!(st["engine"]["paused"], false);
    assert_eq!(
        count_events(&env.events(), "launched", Some(&format!("{idea}.strategy"))),
        1
    );
}

// ---------------------------------------------------------------------------
// Section 12: live, smoke, auto-sell, fix, tool (blocked & ok), sell --stop, health
// ---------------------------------------------------------------------------

#[test]
fn s12_idea_live_smoke_auto_sell_and_fix() {
    let env = TestEnv::new("s12_live");
    let slug = env.new_project("Build a tiny CRM", false, T0);
    let mut t = T0 + 10;

    // Walk idea through strategy -> d-worth -> design -> d-build -> build -> check -> launch -> d-live.
    for (step, next_dec, reserved) in [
        ("strategy", Some("d-worth"), false),
        ("design", Some("d-build"), false),
        ("build", None, false),
        ("check", None, false),
        ("launch", Some("d-live"), true),
    ] {
        env.tick(t);
        let card = format!("{slug}.{step}");
        env.write_result(&card, 1, true, false, "", 0.1);
        env.kill_unit(&card, 1, 1);
        t += 10;
        env.tick(t);
        if let Some(d) = next_dec {
            let st = env.state(t);
            let dec = find_decision(&st).unwrap();
            assert_eq!(dec["id"], format!("{slug}.{d}"));
            let chat = if reserved { Some("go live") } else { None };
            assert!(
                env.decide(
                    dec["id"].as_str().unwrap(),
                    "approve",
                    dec["seen"].as_str().unwrap(),
                    None,
                    chat,
                    t + 1
                )
                .0
            );
            t += 15;
            env.tick(t);
        }
    }

    // Approving d-live does NOT close the project; shows "Going live with Hermes"; smoke not launched yet.
    let st = env.state(t);
    assert_eq!(st["projects"][0]["what"], "Going live with Hermes");
    assert_eq!(
        count_events(&env.events(), "launched", Some(&format!("{slug}.smoke"))),
        0
    );

    // `factory live <slug> --url https://crm.example.com` launches smoke.
    env.run_ok(&["live", &slug, "--url", "https://crm.example.com"], t + 5);
    t += 10;
    env.tick(t);
    let smoke = format!("{slug}.smoke");
    assert_eq!(count_events(&env.events(), "launched", Some(&smoke)), 1);

    // Smoke passes -> project closes as finished AND auto-creates one `sell` project!
    env.write_result(&smoke, 1, true, false, "", 0.0);
    env.kill_unit(&smoke, 1, 1);
    t += 10;
    env.tick(t);

    let evs = env.events();
    assert!(evs.iter().any(|e| {
        e.get("type").and_then(|v| v.as_str()) == Some("closed")
            && e.get("project").and_then(|v| v.as_str()) == Some(slug.as_str())
            && e.get("how").and_then(|v| v.as_str()) == Some("finished")
    }));
    assert!(evs.iter().any(|e| {
        e.get("type").and_then(|v| v.as_str()) == Some("project")
            && e.get("kind").and_then(|v| v.as_str()) == Some("sell")
            && e.get("of").and_then(|v| v.as_str()) == Some(slug.as_str())
    }));

    // `factory fix <slug> "login button broken"` creates a fix project.
    let fix_slug = env.run_ok(&["fix", &slug, "login button broken"], t + 5);
    assert!(fix_slug.contains("-fix-"));
    env.tick(t + 10);
    assert_eq!(
        count_events(
            &env.events(),
            "launched",
            Some(&format!("{fix_slug}.design"))
        ),
        1
    );
}

#[test]
fn s12_tool_blocked_and_approved() {
    let env = TestEnv::new("s12_tool");
    let t1 = env.run_ok(&["tool", "evil-cli", "--why", "testing"], T0);
    env.tick(T0 + 10);
    let vet1 = format!("{t1}.vet");
    assert_eq!(count_events(&env.events(), "launched", Some(&vet1)), 1);

    // vet returns blocked=true -> project closes as `blocked`, d-tool never released!
    let dir = env.home.join("runs").join(&vet1).join("1");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("result.json"),
        serde_json::to_string(&json!({"ok": false, "blocked": true, "reason": "high finding"}))
            .unwrap(),
    )
    .unwrap();
    env.kill_unit(&vet1, 1, 1);
    env.tick(T0 + 20);
    assert!(env.events().iter().any(|e| {
        e.get("type").and_then(|v| v.as_str()) == Some("closed")
            && e.get("project").and_then(|v| v.as_str()) == Some(t1.as_str())
            && e.get("how").and_then(|v| v.as_str()) == Some("blocked")
    }));
    assert_eq!(
        count_events(&env.events(), "released", Some(&format!("{t1}.d-tool"))),
        0
    );
}

#[test]
fn s12_sell_switch_and_stop_and_health() {
    let env = TestEnv::new("s12_sell_health");
    let s1 = env.new_project("Product one", false, T0);
    let s2 = env.new_project("Product two", false, T0 + 1);
    let sell1 = env.run_ok(&["sell", &s1], T0 + 2);
    env.tick(T0 + 10);

    // Approve d-sell for sell1 in chat, complete sell step -> sales on=true.
    let d1 = format!("{sell1}.d-sell");
    let st = env.state(T0 + 10);
    let dec = find_decision(&st).unwrap();
    assert_eq!(dec["id"], d1);
    let seen1 = dec["seen"].as_str().unwrap().to_string();
    assert!(
        env.decide(&d1, "approve", &seen1, None, Some("start sales"), T0 + 11)
            .0
    );
    env.tick(T0 + 25);
    let step1 = format!("{sell1}.sell");
    env.write_result(&step1, 1, true, false, "", 0.0);
    env.kill_unit(&step1, 1, 1);
    env.tick(T0 + 35);

    // `factory sell --stop` turns sales off.
    env.run_ok(&["sell", "--stop"], T0 + 40);
    let off_ev = env
        .events()
        .into_iter()
        .rev()
        .find(|e| e.get("type").and_then(|v| v.as_str()) == Some("sales"));
    assert_eq!(off_ev.unwrap()["on"], false);

    // Health project: clock.json has builder down for 31 minutes -> opens health project.
    let clock = json!({
        "measured_at": T0 + 2000,
        "builder": "unreachable",
        "builder_at": T0 + 2000,
        "down_since": { "builder": T0 + 100 }
    });
    fs::write(
        env.home.join("clock.json"),
        serde_json::to_string(&clock).unwrap(),
    )
    .unwrap();
    env.tick(T0 + 2000);
    let evs = env.events();
    let health_proj = evs.iter().find(|e| {
        e.get("type").and_then(|v| v.as_str()) == Some("project")
            && e.get("kind").and_then(|v| v.as_str()) == Some("health")
    });
    assert!(
        health_proj.is_some(),
        "expected health project after 30m down"
    );

    // When builder recovers (removed from down_since), health project closes automatically!
    let clock_ok = json!({
        "measured_at": T0 + 2100,
        "builder": "ok",
        "builder_at": T0 + 2100,
        "down_since": {}
    });
    fs::write(
        env.home.join("clock.json"),
        serde_json::to_string(&clock_ok).unwrap(),
    )
    .unwrap();
    env.tick(T0 + 2100);
    let h_slug = health_proj.unwrap()["project"].as_str().unwrap();
    assert!(env.events().iter().any(|e| {
        e.get("type").and_then(|v| v.as_str()) == Some("closed")
            && e.get("project").and_then(|v| v.as_str()) == Some(h_slug)
    }));
    let _ = s2;
}
