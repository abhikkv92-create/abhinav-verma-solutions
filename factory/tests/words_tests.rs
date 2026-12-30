mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::TestEnv;
use serde_json::{Value, json};

const NOW: i64 = 1_798_500_000;

fn write_exec(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn read_result(env: &TestEnv, card: &str, run: u32) -> Value {
    let p = env
        .home
        .join("runs")
        .join(card)
        .join(run.to_string())
        .join("result.json");
    let text = fs::read_to_string(&p)
        .unwrap_or_else(|e| panic!("missing result.json at {}: {e}", p.display()));
    serde_json::from_str(&text).unwrap()
}

fn install_fake_ssh_check_empty(env: &TestEnv, exit_code: i32) {
    write_exec(
        &env.fake_bin.join("ssh"),
        &format!(
            r#"
script=$(cat)
nonce=$(printf '%s\n' "$script" | sed -n 's/.*===BEGIN_\([0-9a-f]*\)===.*/\1/p' | head -n 1)
if [ -n "$nonce" ]; then
  printf '===BEGIN_%s===\nEXIT:%d\nFAIL 1\n===END_%s===\n' "$nonce" {exit_code} "$nonce"
  exit 0
fi
exit 0
"#
        ),
    );
}

fn valid_design_reply() -> String {
    [
        "session_id: sess-design-42",
        "=== FILE: DESIGN.md ===",
        "## In short",
        "A simple offline ₹499 invoice tool for Mumbai shops — नमस्ते 🚀.",
        "",
        "## User flow",
        "Enter items and print receipt.",
        "",
        "## Contract",
        "index.html is the page.",
        "=== END ===",
        "=== FILE: page.html ===",
        "<!doctype html><html><body><h1>Invoice ₹499</h1><a href=\"https://example.com\">Help</a></body></html>",
        "=== END ===",
        "=== FILE: ACCEPT.md ===",
        "## In short",
        "Checks invoice creation and total.",
        "",
        "1. Opens page.",
        "2. Adds line item.",
        "3. Computes total in rupees.",
        "Smoke sentence: Invoice ready",
        "=== END ===",
        "=== FILE: check.sh ===",
        "#!/bin/bash",
        "test -f index.html",
        "=== END ===",
    ]
    .join("\n")
}

#[test]
fn design_refuses_without_applied_approval() {
    let env = TestEnv::new("design-no-approval");
    let slug = env.new_project("Invoice app ₹499 — नमस्ते 🚀", false, NOW);
    let card = format!("{slug}.design");

    env.run_ok(&["_run", &card, "1"], NOW);
    let res = read_result(&env, &card, 1);
    assert_eq!(res["ok"], false);
    assert!(
        res["reason"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("approval")
    );
}

#[test]
fn design_happy_path_utf8_cost_effort_cap_and_resume() {
    let env = TestEnv::new("design-happy");
    let slug = env.new_project("Invoice app ₹499 — नमस्ते 🚀", false, NOW);
    let worth = format!("{slug}.d-worth");
    let design = format!("{slug}.design");

    // Put a >60 KB STRATEGY.md to test the 60 KB earlier-output cap
    let big_strategy = format!(
        "## In short\nBig strategy ₹499.\n\n{}",
        "a".repeat(65 * 1024)
    );
    fs::create_dir_all(env.project_dir(&slug)).unwrap();
    fs::write(env.project_dir(&slug).join("STRATEGY.md"), big_strategy).unwrap();

    // Seed meta.json with phase="calling" to prove interrupted call retries cleanly (point 8)
    let run1_dir = env.home.join("runs").join(&design).join("1");
    fs::create_dir_all(&run1_dir).unwrap();
    fs::write(
        run1_dir.join("meta.json"),
        serde_json::to_string(&json!({"phase": "calling"})).unwrap(),
    )
    .unwrap();

    env.append_raw_events_line(&format!(
        "{}\n{}\n",
        json!({"t": NOW, "type": "applied", "card": worth, "round": 1, "choice": "approve", "via": "tap"}),
        json!({"t": NOW + 1, "type": "launched", "card": design, "run": 1, "attempt": 1, "effort": "medium"})
    ));

    let st = env.fake_state.to_string_lossy().to_string();
    let reply_path = env.fake_state.join("design_reply.txt");
    fs::write(&reply_path, valid_design_reply()).unwrap();

    write_exec(
        &env.fake_bin.join("hermes"),
        &format!(
            r#"
echo "$@" >> "{st}/hermes.log"
cat "{}"
exit 0
"#,
            reply_path.display()
        ),
    );
    // Verify the python3 query uses actual_cost_usd and estimated_cost_usd
    write_exec(
        &env.fake_bin.join("python3"),
        r#"
case "$2" in
  *"actual_cost_usd"*"estimated_cost_usd"*)
    echo '{"found": true, "usd": 0.42}'
    exit 0
    ;;
  *)
    echo "unexpected query" >&2
    exit 2
    ;;
esac
"#,
    );
    install_fake_ssh_check_empty(&env, 1);

    env.run_ok(&["_run", &design, "1"], NOW + 2);
    let res = read_result(&env, &design, 1);
    assert_eq!(res["ok"], true, "res={res}");
    assert_eq!(res["session"], "sess-design-42");
    assert_eq!(res["usd"], 0.42);

    let brief = fs::read_to_string(run1_dir.join("brief.txt")).unwrap();
    assert!(brief.contains("omitted to stay under the 60 KB limit"));
    assert!(brief.contains("STRATEGY.md"));

    let hermes_log = env.read_log("hermes.log");
    assert!(hermes_log.contains("--reasoning medium"));
    assert!(hermes_log.contains("-m claude-sonnet-5-5"));
    assert!(hermes_log.contains("-t clarify"));

    assert!(env.project_dir(&slug).join("DESIGN.md").exists());
    assert!(env.project_dir(&slug).join("page.html").exists());
    assert!(env.project_dir(&slug).join("ACCEPT.md").exists());
    assert!(
        env.home
            .join("checks")
            .join(&slug)
            .join("check.sh")
            .exists()
    );
}

#[test]
fn design_rejects_external_page_load_and_empty_pass() {
    let env = TestEnv::new("design-bad");
    let slug = env.new_project("Invoice app for Mumbai shops", false, NOW);
    let worth = format!("{slug}.d-worth");
    let design = format!("{slug}.design");

    env.append_raw_events_line(&format!(
        "{}\n{}\n",
        json!({"t": NOW, "type": "applied", "card": worth, "round": 1, "choice": "approve", "via": "tap"}),
        json!({"t": NOW + 1, "type": "launched", "card": design, "run": 1, "attempt": 1, "effort": "low"})
    ));

    let bad_reply = valid_design_reply().replace(
        "<a href=\"https://example.com\">Help</a>",
        "<script src=\"https://evil.example/x.js\"></script>",
    );
    let reply_path = env.fake_state.join("bad_reply.txt");
    fs::write(&reply_path, bad_reply).unwrap();
    write_exec(
        &env.fake_bin.join("hermes"),
        &format!("cat \"{}\"\nexit 0", reply_path.display()),
    );
    install_fake_ssh_check_empty(&env, 1);

    env.run_ok(&["_run", &design, "1"], NOW + 2);
    let res = read_result(&env, &design, 1);
    assert_eq!(res["ok"], false);
    assert!(!env.project_dir(&slug).join("DESIGN.md").exists());

    // Now valid reply, but check_fails_on_empty returns 0 (passed on empty)
    fs::write(&reply_path, valid_design_reply()).unwrap();
    install_fake_ssh_check_empty(&env, 0);
    env.append_raw_events_line(&format!(
        "{}\n",
        json!({"t": NOW + 3, "type": "launched", "card": design, "run": 2, "attempt": 1, "effort": "low"})
    ));
    env.run_ok(&["_run", &design, "2"], NOW + 4);
    let res2 = read_result(&env, &design, 2);
    assert_eq!(res2["ok"], false);
    assert!(res2["reason"].as_str().unwrap().contains("empty folder"));
}

#[test]
fn mirofish_uses_sell_node_box119_and_real_cli() {
    let env = TestEnv::new("mirofish-real");
    let slug = env.new_project("Invoice app ₹499 — नमस्ते 🚀", false, NOW);
    env.run_ok(
        &["mirofish", &slug, "Will shopkeepers pay ₹499 — नमस्ते?"],
        NOW,
    );

    let d_card = format!("{slug}.d-mirofish-1");
    let m_card = format!("{slug}.mirofish-1");

    // Without approval -> refused
    env.run_ok(&["_run", &m_card, "1"], NOW + 1);
    assert_eq!(read_result(&env, &m_card, 1)["ok"], false);

    // Approve the reserved mirofish decision
    env.append_raw_events_line(&format!(
        "{}\n",
        json!({"t": NOW + 2, "type": "applied", "card": d_card, "round": 1, "choice": "approve", "via": "chat"})
    ));

    let st = env.fake_state.to_string_lossy().to_string();
    let fake_home = env.root.join("user_home");
    fs::create_dir_all(&fake_home).unwrap();
    let set_name = format!("f-{slug}");

    write_exec(
        &env.fake_bin.join("ssh"),
        &format!(
            r#"
echo "$@" >> "{st}/ssh.log"
cmd="$*"
case "$cmd" in
  *"root@203.0.113.13"*)
    echo "wrong host infra-node!" >&2
    exit 99
    ;;
  *"root@203.0.113.14"*)
    case "$cmd" in
      *'$(hostname)'*'sell-node'*) ;;
      *) echo "missing sell-node hostname check" >&2; exit 98 ;;
    esac
    case "$cmd" in
      *"pct shutdown 902"*) echo "status: stopped"; exit 0 ;;
      *"pct status 902"*) echo "status: stopped"; exit 0 ;;
      *"pct start 902"*) exit 0 ;;
    esac
    ;;
  *"root@203.0.113.74"*)
    if [ "$cmd" != "${{cmd#*sh -s}}" ]; then
      cat > "{st}/upload.sh"
    fi
    exit 0
    ;;
esac
exit 0
"#
        ),
    );

    // Fake mirofish-run refuses file paths and requires: F1 --set <set>
    let findings_dir = fake_home
        .join("Documents")
        .join("mirofish")
        .join(&set_name)
        .join("runs");
    write_exec(
        &env.fake_bin.join("mirofish-run"),
        &format!(
            r#"
echo "$@" >> "{st}/mirofish.log"
if [ "$1" != "F1" ] || [ "$2" != "--set" ] || [ "$3" != "{set_name}" ]; then
  echo "bad args: $@" >&2
  exit 2
fi
mkdir -p "{}"
printf 'Most shopkeepers preferred a free trial first.\n' > "{}/F1.findings.md"
exit 0
"#,
            findings_dir.display(),
            findings_dir.display()
        ),
    );

    let bin = env!("CARGO_BIN_EXE_factory");
    let out = std::process::Command::new(bin)
        .args(["_run", &m_card, "2"])
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", (NOW + 3).to_string())
        .env("FACTORY_BIN", bin)
        .env("HOME", &fake_home)
        .env("PATH", env.path_env())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let res = read_result(&env, &m_card, 2);
    assert_eq!(res["ok"], true, "res={res}");
    let md = fs::read_to_string(env.project_dir(&slug).join("MIROFISH.md")).unwrap();
    assert!(md.contains("Invented people. These are questions to test, not evidence."));
    assert!(!env.home.join("mirofish_on").exists());

    let ssh_log = env.read_log("ssh.log");
    assert!(ssh_log.contains("root@203.0.113.14"));
    assert!(ssh_log.contains("root@203.0.113.74"));
    assert!(ssh_log.contains(&format!("rm -rf -- /root/mirofish/{set_name}")));
    assert!(ssh_log.contains("pct shutdown 902 --timeout 90"));
}

#[test]
fn vet_skills_sh_blocked_and_github_full_flow() {
    let env = TestEnv::new("vet-s2e");

    // 1. skills.sh -> blocked with "Give me its GitHub address."
    let s_slug = env.run_ok(
        &["tool", "https://skills.sh/acme/foo", "--why", "testing"],
        NOW,
    );
    let s_card = format!("{s_slug}.vet");
    env.run_ok(&["_run", &s_card, "1"], NOW + 1);
    let res_s = read_result(&env, &s_card, 1);
    assert_eq!(res_s["ok"], false);
    assert_eq!(res_s["blocked"], true);
    assert_eq!(res_s["reason"], "Give me its GitHub address.");

    // 2. Full GitHub flow: safe git clone, SkillSpector 2.14.0 JSON file output (is_complete: false),
    //    and fresh review via server::ask_free (fake ssh) returning VERDICT: SAFE
    let g_slug = env.run_ok(
        &[
            "tool",
            "https://github.com/acme/good-tool",
            "--why",
            "need helper",
        ],
        NOW,
    );
    let g_card = format!("{g_slug}.vet");
    let st = env.fake_state.to_string_lossy().to_string();

    write_exec(
        &env.fake_bin.join("curl"),
        r#"
case "$*" in
  *"NVIDIA/SkillSpector/releases/latest"*)
    echo '{"tag_name":"v2.14.0"}'
    ;;
  *"api.github.com/repos/acme/good-tool"*)
    echo '{"archived":false,"license":{"spdx_id":"MIT"},"pushed_at":"2026-12-20T00:00:00Z"}'
    ;;
  *)
    exit 1
    ;;
esac
exit 0
"#,
    );
    write_exec(
        &env.fake_bin.join("git"),
        &format!(
            r#"
echo "$@" >> "{st}/git.log"
if [ "$1" = "-C" ]; then
  echo "abcdef1234567890abcdef1234567890abcdef12"
  exit 0
fi
# Refuse clone without hooks/symlinks/submodules flags
case "$*" in
  *"core.hooksPath=/dev/null"*"core.symlinks=false"*"--no-recurse-submodules"*) ;;
  *) echo "unsafe git clone: $@" >&2; exit 2 ;;
esac
dest=""
for a in "$@"; do dest="$a"; done
mkdir -p "$dest/.git"
echo "print('hello ₹499')" > "$dest/tool.py"
exit 0
"#
        ),
    );
    // Fake skillspector refuses --latest-version and writes JSON to --output <file>
    write_exec(
        &env.fake_bin.join("skillspector"),
        r#"
for a in "$@"; do
  if [ "$a" = "--latest-version" ]; then
    echo "unknown option --latest-version" >&2
    exit 2
  fi
done
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "--output" ]; then out="$a"; fi
  prev="$a"
done
echo "warning on stderr/stdout should be ignored"
cat > "$out" <<'EOF'
{
  "execution_successful": true,
  "risk_assessment": {"severity": "LOW"},
  "issues": [],
  "analysis_completeness": {
    "is_complete": false,
    "entirely_uninspected_files": 0,
    "partially_inspected_files": 1,
    "ledger_exceptions": [
      {"outcome":"partial","phase":"static","reason_code":"static_parse_limit","message":"limit","path":"tool.py","start_line":null,"end_line":null,"fatal":false},
      {"outcome":"partial","phase":"static","reason_code":"reference_unresolved","message":"ref","path":"other.py","start_line":null,"end_line":null,"fatal":false}
    ]
  },
  "metadata": {"skillspector_version": "2.14.0"}
}
EOF
exit 0
"#,
    );
    // Fake ssh for server::ask_free returning VERDICT: SAFE (base64 encoded)
    write_exec(
        &env.fake_bin.join("ssh"),
        r#"
script=$(cat)
nonce=$(printf '%s\n' "$script" | sed -n 's/.*===BEGIN_\([0-9a-f]*\)===.*/\1/p' | head -n 1)
if [ -n "$nonce" ]; then
  b64=$(printf 'Clean script, no hidden calls.\nVERDICT: SAFE\n' | base64 -w 0)
  printf '===BEGIN_%s===\nRC:0\nOUT_B64:%s\n===END_%s===\n' "$nonce" "$b64" "$nonce"
  exit 0
fi
exit 0
"#,
    );

    env.run_ok(&["_run", &g_card, "1"], NOW + 2);
    let res_g = read_result(&env, &g_card, 1);
    assert_eq!(res_g["ok"], true, "res_g={res_g}");
    assert_eq!(res_g["blocked"], false);

    // .git must be removed from quarantine
    assert!(
        !env.project_dir(&g_slug)
            .join("quarantine-r1")
            .join(".git")
            .exists()
    );

    let vet_md = fs::read_to_string(env.project_dir(&g_slug).join("VET.md")).unwrap();
    assert!(vet_md.contains("The scanner could not fully read 1 files"));
    assert!(vet_md.contains("abcdef1234567890abcdef1234567890abcdef12"));
    assert!(vet_md.contains("Files SHA-256:"));
}
