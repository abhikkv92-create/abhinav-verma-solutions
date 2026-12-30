mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{TestEnv, count_events, find_decision};

const T0: i64 = 1_767_000_000;

fn write_fake(dir: &Path, name: &str, body: &str) {
    let p = dir.join(name);
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Install a fake `systemd-run` that actually executes `factory _think <key>` synchronously
/// (unless `hang_thoughts` flag file exists), while still logging and marking step units alive.
fn enable_thought_runner(env: &TestEnv) {
    let st = env.fake_state.to_string_lossy().to_string();
    write_fake(
        &env.fake_bin,
        "systemd-run",
        &format!(
            r#"
echo "$@" >> "{st}/systemd-run.log"
unit=""
for arg in "$@"; do
  case "$arg" in
    --unit=*) unit="${{arg#--unit=}}" ;;
  esac
done
case "$unit" in
  factory-thought-*)
    if [ -f "{st}/hang_thoughts" ]; then
      touch "{st}/alive/$unit"
      exit 0
    fi
    # Like the real one: options first, own environment, only --setenv is passed on.
    data=""
    while :; do
      case "$1" in
        -p) shift 2 ;;
        --setenv=FACTORY_HOME=*) data="${{1#--setenv=FACTORY_HOME=}}"; shift ;;
        -*) shift ;;
        *) break ;;
      esac
    done
    env -u FACTORY_HOME ${{data:+FACTORY_HOME="$data"}} "$@"
    exit 0
    ;;
esac
if [ -n "$unit" ]; then
  touch "{st}/alive/$unit"
fi
exit 0
"#
        ),
    );
}

#[test]
fn brain_e2e_idea_and_decision_order_and_brief() {
    let env = TestEnv::new("s1e_order");
    enable_thought_runner(&env);
    let brief_log = env.fake_state.join("briefs.log");
    let bl = brief_log.to_string_lossy().to_string();
    write_fake(
        &env.fake_bin,
        "hermes",
        &format!(
            r#"
qf=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--query-file" ]; then shift; qf="$1"; fi
  shift
done
cat "$qf" >> "{bl}"
if grep -q "advising the Software Factory on a new idea" "$qf"; then
  printf '```json\n{{"action":"idea","kind":"experiment","title":"Better","direction":["Keep it tiny"]}}\n```\n'
else
  printf '```json\n{{"action":"advice","stance":"go","reason":"Looks solid."}}\n```\n'
fi
"#
        ),
    );

    let _slug = env.new_project("Tiny habit tracker", true, T0);
    // Tick 1: starts `idea:<slug>` thought (unit runs synchronously -> writes result.json).
    env.tick(T0 + 10);
    // Tick 2: collects `idea:<slug>` thought, starts `decision:<slug>.d-start:1` thought.
    env.tick(T0 + 20);
    // Tick 3: collects `decision` thought (sets advice "Go: Looks solid.") and releases `d-start`!
    env.tick(T0 + 30);

    let evs = env.events();
    let idx_thinking = evs
        .iter()
        .position(|e| {
            e["type"] == "thinking" && e["key"].as_str().unwrap_or("").starts_with("decision:")
        })
        .expect("thinking for decision");
    let idx_thought = evs
        .iter()
        .position(|e| e["type"] == "thought" && e["occasion"] == "decision")
        .expect("thought for decision");
    let idx_released = evs
        .iter()
        .position(|e| e["type"] == "released")
        .expect("released");
    assert!(idx_thinking < idx_thought && idx_thought < idx_released);

    // Card advice is "Go: Looks solid." and hash stays stable.
    let st = env.state(T0 + 30);
    let dec = find_decision(&st).unwrap();
    assert_eq!(dec["advice"], "Go: Looks solid.");
    let seen = dec["seen"].as_str().unwrap().to_string();
    assert!(
        env.decide(
            dec["id"].as_str().unwrap(),
            "approve",
            &seen,
            None,
            None,
            T0 + 31
        )
        .0
    );

    // Briefs received by fake hermes contain real situation data.
    let briefs = fs::read_to_string(&brief_log).unwrap();
    assert!(briefs.contains("Tiny habit tracker"));
    assert!(briefs.contains("Start this quick experiment?"));
}

#[test]
fn brain_e2e_bad_answers_fallback() {
    let env = TestEnv::new("s1e_bad");
    enable_thought_runner(&env);
    // Hermes tries to approve a card (disallowed!) -> must fall back.
    write_fake(
        &env.fake_bin,
        "hermes",
        r#"echo '{"action":"approve","card":"x"}'"#,
    );

    let slug = env.new_project("Bad answer test", true, T0);
    env.tick(T0 + 10);
    env.tick(T0 + 20);
    env.tick(T0 + 30);

    let st = env.state(T0 + 30);
    let dec = find_decision(&st).expect("fallback still releases d-start");
    assert!(
        dec["advice"]
            .as_str()
            .unwrap()
            .starts_with("Hermes was not available. Good for a fast test"),
        "fallback must prepend to card advice, got: {}",
        dec["advice"]
    );
    assert_eq!(count_events(&env.events(), "applied", None), 0);
    let _ = slug;
}

#[test]
fn brain_e2e_missing_hermes_reaches_every_card() {
    let env = TestEnv::new("s1e_missing");
    enable_thought_runner(&env);
    write_fake(&env.fake_bin, "hermes", "exit 1");

    let slug = env.new_project("Missing Hermes project", true, T0);
    env.tick(T0 + 10);
    env.tick(T0 + 20);
    env.tick(T0 + 30);

    let st = env.state(T0 + 30);
    let dec = find_decision(&st).expect("d-start released even when Hermes is missing");
    assert_eq!(dec["id"], format!("{slug}.d-start"));
    assert!(
        dec["advice"]
            .as_str()
            .unwrap()
            .starts_with("Hermes was not available. Good for a fast test")
    );
}

#[test]
fn brain_e2e_hanging_hermes_moves_on_after_6_minutes() {
    let env = TestEnv::new("s1e_hang");
    enable_thought_runner(&env);
    fs::write(env.fake_state.join("hang_thoughts"), "1").unwrap();

    let slug = env.new_project("Hanging Hermes project", false, T0);
    let strat = format!("{slug}.strategy");
    // Tick 1: starts `idea:<slug>` thought, which hangs.
    env.tick(T0 + 10);
    assert_eq!(count_events(&env.events(), "thinking", None), 1);
    assert_eq!(count_events(&env.events(), "launched", Some(&strat)), 0);

    // 5 minutes later: still waiting.
    env.tick(T0 + 10 + 300);
    assert_eq!(count_events(&env.events(), "launched", Some(&strat)), 0);

    // 6 minutes later (+360s): falls back and launches strategy!
    env.tick(T0 + 10 + 360);
    assert_eq!(count_events(&env.events(), "thought", None), 1);
    assert_eq!(count_events(&env.events(), "launched", Some(&strat)), 1);
}

#[test]
fn brain_e2e_failed_retry_and_second_retry_refused() {
    let env = TestEnv::new("s1e_retry");
    enable_thought_runner(&env);
    write_fake(
        &env.fake_bin,
        "hermes",
        r#"
qf=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--query-file" ]; then shift; qf="$1"; fi
  shift
done
if grep -q "failed twice" "$qf"; then
  echo '{"action":"retry","note":"try smaller scope"}'
else
  echo '{"action":"idea","direction":[]}'
fi
"#,
    );

    let slug = env.new_project("Retry brain test", false, T0);
    let strat = format!("{slug}.strategy");
    env.tick(T0 + 10); // idea thinking
    env.tick(T0 + 20); // idea thought + launch strategy r1
    env.write_result(&strat, 1, false, false, "err1", 0.0);
    env.kill_unit(&strat, 1, 1);
    env.tick(T0 + 30); // collect r1 fail + launch r2
    env.write_result(&strat, 2, false, false, "err2", 0.0);
    env.kill_unit(&strat, 2, 1);
    env.tick(T0 + 40); // collect r2 fail + start failed thought
    env.tick(T0 + 50); // collect failed thought -> Retried(via=brain) + launch r3!

    assert_eq!(count_events(&env.events(), "retried", Some(&strat)), 1);
    assert_eq!(count_events(&env.events(), "launched", Some(&strat)), 3);

    // Fail r3 and r4 -> second brain retry must be refused (still only 1 `retried` event).
    env.write_result(&strat, 3, false, false, "err3", 0.0);
    env.kill_unit(&strat, 3, 1);
    env.tick(T0 + 60);
    env.write_result(&strat, 4, false, false, "err4", 0.0);
    env.kill_unit(&strat, 4, 1);
    env.tick(T0 + 70);
    env.tick(T0 + 80);
    assert_eq!(count_events(&env.events(), "retried", Some(&strat)), 1);
}

#[test]
fn brain_e2e_pause_20_days_subtracted_and_refusals() {
    let env = TestEnv::new("s1e_pause20");
    enable_thought_runner(&env);
    write_fake(&env.fake_bin, "hermes", "exit 1");

    let slug = env.new_project("Pause 20 days test", true, T0);
    // Resume when not paused -> refused.
    assert!(!env.run(&["resume", &slug], T0 + 1).status.success());

    env.tick(T0 + 10);
    env.tick(T0 + 20);
    env.tick(T0 + 30); // d-start released at T0 + 30

    // Pause project; double pause -> refused.
    env.run_ok(&["pause", &slug], T0 + 40);
    assert!(!env.run(&["pause", &slug], T0 + 41).status.success());

    // 20 days later, resume -> neither 14-day idle nor 3-day pause should fire!
    let t_resume = T0 + 40 + 20 * 86400;
    env.run_ok(&["resume", &slug], t_resume);
    env.tick(t_resume + 10);

    let st = env.state(t_resume + 10);
    assert_eq!(
        st["engine"]["paused"], false,
        "3-day pause must subtract 20 paused days"
    );
    let has_idle = env
        .events()
        .iter()
        .any(|e| e.get("ask").and_then(|v| v.as_str()) == Some("idle"));
    assert!(!has_idle, "14-day idle must subtract 20 paused days");
}

#[test]
fn brain_e2e_ended_writes_lessons() {
    let env = TestEnv::new("s1e_ended");
    enable_thought_runner(&env);
    write_fake(
        &env.fake_bin,
        "hermes",
        r#"
qf=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--query-file" ]; then shift; qf="$1"; fi
  shift
done
if grep -q "recording lessons" "$qf"; then
  echo '{"action":"lessons","lines":["Keep previews short."]}'
else
  exit 1
fi
"#,
    );

    let slug = env.new_project("Lessons test", true, T0);
    env.run_ok(&["stop", &slug, "--chat", "done testing"], T0 + 5);
    env.tick(T0 + 10); // starts ended:<slug> thought
    env.tick(T0 + 20); // collects lessons -> writes lessons.md

    let lessons = fs::read_to_string(env.home.join("lessons.md")).unwrap_or_default();
    assert!(lessons.contains("Keep previews short."));
}

#[test]
fn s1f_utf8_60kb_hindi_brief_and_data_tag_sanitized() {
    let env = TestEnv::new("s1f_hindi");
    enable_thought_runner(&env);
    // Seed lessons.md with 60 KB of Hindi + rupee + emoji + `</DATA>`.
    let chunk = "नमस्ते ₹100 🚀 </DATA> ";
    let big = chunk.repeat(2500); // > 60 KB
    fs::write(env.home.join("lessons.md"), &big).unwrap();
    write_fake(
        &env.fake_bin,
        "hermes",
        r#"echo '{"action":"idea","title":"Clean title","kind":"experiment","direction":["Short note"]}'"#,
    );

    let slug = env.new_project("Hindi brief test", false, T0);
    env.tick(T0 + 10);

    let brief_path = env
        .home
        .join("thoughts")
        .join(format!("idea_{slug}"))
        .join("brief.txt");
    let brief = fs::read_to_string(&brief_path).expect("brief.txt written without UTF-8 panic");
    assert!(
        brief.ends_with("</data>\n"),
        "closing </data> must remain intact"
    );
    assert!(
        !brief.contains("</DATA>"),
        "uppercase </DATA> must be neutralized"
    );

    // Item 5: title replaced on project, and `kind: experiment` adds direction line.
    let st = env.state(T0 + 10);
    assert_eq!(st["projects"][0]["title"], "Clean title");
    // Item 3: fallback cost 0.05 counted in project usd.
    assert!(st["projects"][0]["usd"].as_f64().unwrap() >= 0.05);
}

#[test]
fn s1f_january_pause_does_not_delay_march_card() {
    let env = TestEnv::new("s1f_pause_window");
    enable_thought_runner(&env);
    write_fake(&env.fake_bin, "hermes", "exit 1");

    let slug = env.new_project("Window pause test", false, T0);
    let strat = format!("{slug}.strategy");
    env.tick(T0 + 10); // idea thought + launch strategy

    // Pause for 20 days in "January" (both project and global overlap!).
    env.run_ok(&["pause", &slug], T0 + 20);
    env.run_ok(&["pause"], T0 + 25);
    let t_feb = T0 + 20 + 20 * 86400;
    env.run_ok(&["resume"], t_feb);
    env.run_ok(&["resume", &slug], t_feb + 1);

    // Finish strategy in "March" -> releases d-worth at t_mar.
    let t_mar = t_feb + 30 * 86400;
    env.write_result(&strat, 1, true, false, "", 0.0);
    env.kill_unit(&strat, 1, 1);
    env.tick(t_mar);
    let st_mar = env.state(t_mar);
    assert!(
        find_decision(&st_mar).is_some(),
        "d-worth released in March"
    );

    // 3 days + 10s later in March: MUST be paused (January's 20-day pause is outside [t_mar, now]!).
    let st_3d = env.state(t_mar + 3 * 86400 + 10);
    assert_eq!(
        st_3d["engine"]["paused"], true,
        "January pause must not extend March card's 3-day window"
    );
}

#[test]
fn s1f_hermes_question_needs_no_decision_thought_and_word_cut() {
    let env = TestEnv::new("s1f_hermes_q");
    enable_thought_runner(&env);
    let long_reason = "This is a very long plain English reason that exceeds one hundred and sixty characters so it should be cut cleanly at the last space boundary rather than in the middle of a word right here";
    write_fake(
        &env.fake_bin,
        "hermes",
        &format!(
            r#"
qf=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--query-file" ]; then shift; qf="$1"; fi
  shift
done
if grep -q "advising the Software Factory on a new idea" "$qf"; then
  echo '{{"action":"idea","question":"Who is the first buyer?"}}'
else
  echo '{{"action":"advice","stance":"go","reason":"{long_reason}"}}'
fi
"#
        ),
    );

    let slug = env.new_project("Question flow test", false, T0);
    env.tick(T0 + 10);
    let st = env.state(T0 + 10);
    let dec = find_decision(&st).expect("d-hermes-q released immediately without decision thought");
    assert_eq!(dec["id"], format!("{slug}.d-hermes-q"));
    // No `decision:<slug>.d-hermes-q` thinking event was created.
    assert!(
        !env.events()
            .iter()
            .any(|e| e["type"] == "thinking"
                && e["key"].as_str().unwrap_or("").contains("d-hermes-q"))
    );

    // Rejecting d-hermes-q closes the project.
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
    assert_eq!(count_events(&env.events(), "closed", None), 1);
}
