mod common;

use std::fs::{self, File};
use std::path::Path;
use std::process::Command;

use common::TestEnv;
use serde_json::{Value, json};

const T0: i64 = 1_767_000_000;

fn run_with_home(env: &TestEnv, user_home: &Path, args: &[&str], now: i64) -> std::process::Output {
    let bin = env!("CARGO_BIN_EXE_factory");
    Command::new(bin)
        .args(args)
        .env("HOME", user_home)
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", now.to_string())
        .env("FACTORY_BIN", bin)
        .env("PATH", env.path_env())
        .output()
        .expect("run factory")
}

fn set_mtime(path: &Path, ts: i64) {
    let out = Command::new("/usr/bin/python3")
        .args([
            "-c",
            "import os, sys; os.utime(sys.argv[1], (int(sys.argv[2]), int(sys.argv[2])))",
            path.to_str().unwrap(),
            &ts.to_string(),
        ])
        .output()
        .expect("utime");
    assert!(out.status.success());
}

fn sha256_file(path: &Path) -> String {
    let out = Command::new("/usr/bin/python3")
        .args([
            "-c",
            "import hashlib, sys; print(hashlib.sha256(open(sys.argv[1],'rb').read()).hexdigest())",
            path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn upkeep_inventory_tree_env_names_only_and_diff() {
    let env = TestEnv::new("upkeep_inv_s4b");
    let user_home = env.root.join("user_home");
    let hermes = user_home.join(".hermes");
    fs::create_dir_all(hermes.join("skills/team/my-skill")).unwrap();
    fs::write(hermes.join("skills/team/my-skill/SKILL.md"), "# My Skill\n").unwrap();
    fs::create_dir_all(hermes.join("bin")).unwrap();
    fs::write(hermes.join("bin/my-tool"), "#!/bin/sh\n").unwrap();
    fs::write(
        hermes.join("config.yaml"),
        "mcp_servers:\n  hindsight:\n    url: http://secret\n",
    )
    .unwrap();
    // Plant a secret value in .env: its NAME must appear, its VALUE must NEVER appear!
    fs::write(
        hermes.join(".env"),
        "API_TOKEN=SUPER_SECRET_VALUE_9999\n# comment\n",
    )
    .unwrap();

    let out = run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0);
    assert!(out.status.success());
    let raw = fs::read_to_string(env.home.join("inventory.json")).unwrap();
    assert!(
        !raw.contains("SUPER_SECRET_VALUE_9999"),
        ".env value must never appear in inventory.json"
    );
    let inv: Value = serde_json::from_str(&raw).unwrap();
    assert!(inv["skills"].get("team/my-skill").is_some());
    assert_eq!(inv["mcp_servers"][0], "hindsight");
    assert_eq!(inv["env_names"][0], "API_TOKEN");

    // Modify skill -> second inventory records it in diff_changed.
    fs::write(hermes.join("skills/team/my-skill/SKILL.md"), "# Updated\n").unwrap();
    let out2 = run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0 + 10);
    assert!(out2.status.success());
    let inv2: Value =
        serde_json::from_str(&fs::read_to_string(env.home.join("inventory.json")).unwrap())
            .unwrap();
    assert_eq!(inv2["diff_changed"][0], "skill team/my-skill");
}

#[test]
fn upkeep_real_names_scratch_recursive_and_in_use() {
    let env = TestEnv::new("upkeep_s4b_rules");
    let user_home = env.root.join("user_home");
    let hermes = user_home.join(".hermes");
    let scratch = hermes.join("cache/scratch");
    fs::create_dir_all(&scratch).unwrap();

    // Item 2: real emergency names + real dated bak names + plain .bak refused.
    let em_old = hermes.join("state.db.pre-update-emergency-20261001T000000Z-100.bak");
    let em_new = hermes.join("state.db.pre-update-emergency-20261101T000000Z-200.bak");
    let cfg_old = hermes.join("config.yaml.bak-20261001T095132Z");
    let cfg_new = hermes.join("config.yaml.bak-20261101-videogen");
    let plain_bak = hermes.join("config.yaml.bak");
    for (p, mt) in [
        (&em_old, T0 - 60 * 86400),
        (&em_new, T0 - 40 * 86400),
        (&cfg_old, T0 - 60 * 86400),
        (&cfg_new, T0 - 40 * 86400),
        (&plain_bak, T0 - 60 * 86400),
    ] {
        fs::write(p, "data").unwrap();
        set_mtime(p, mt);
    }

    // Item 3: scratch folder whose dir mtime is old, but inner file is NEW today -> MUST NOT be listed!
    let active_dir = scratch.join("active-job");
    fs::create_dir_all(&active_dir).unwrap();
    let inner_new = active_dir.join("fresh.txt");
    fs::write(&inner_new, "fresh").unwrap();
    set_mtime(&inner_new, T0 - 60);
    set_mtime(&active_dir, T0 - 20 * 86400);

    // Item 4: scratch file that is old, but held open by THIS process -> MUST NOT be listed!
    let open_file_path = scratch.join("in-use.tmp");
    fs::write(&open_file_path, "busy").unwrap();
    set_mtime(&open_file_path, T0 - 20 * 86400);
    let _keep_open = File::open(&open_file_path).unwrap();

    // Valid old scratch file.
    let stale = scratch.join("stale.tmp");
    fs::write(&stale, "stale").unwrap();
    set_mtime(&stale, T0 - 20 * 86400);

    let out = run_with_home(&env, &user_home, &["upkeep"], T0);
    let slug = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let u_list = format!("{slug}.u-list");
    assert!(
        run_with_home(&env, &user_home, &["_run", &u_list, "1"], T0)
            .status
            .success()
    );

    let list_val: Value = serde_json::from_str(
        &fs::read_to_string(env.home.join("projects").join(&slug).join("list.json")).unwrap(),
    )
    .unwrap();
    let paths: Vec<&str> = list_val["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["path"].as_str().unwrap())
        .collect();

    assert!(
        paths
            .iter()
            .any(|p| p.ends_with("20261001T000000Z-100.bak"))
    );
    assert!(
        !paths
            .iter()
            .any(|p| p.ends_with("20261101T000000Z-200.bak")),
        "newest emergency must be kept"
    );
    assert!(
        paths
            .iter()
            .any(|p| p.ends_with("config.yaml.bak-20261001T095132Z"))
    );
    assert!(
        !paths
            .iter()
            .any(|p| p.ends_with("config.yaml.bak-20261101-videogen")),
        "newest config bak must be kept"
    );
    assert!(
        !paths.iter().any(|p| p.ends_with("config.yaml.bak")),
        "undated .bak must never be listed"
    );
    assert!(
        !paths.iter().any(|p| p.ends_with("active-job")),
        "folder with fresh inner file must not be listed"
    );
    assert!(
        !paths.iter().any(|p| p.ends_with("in-use.tmp")),
        "open file must not be listed"
    );
    assert!(paths.iter().any(|p| p.ends_with("stale.tmp")));
}

#[test]
fn upkeep_per_project_approval_crash_recovery_and_restore_validation() {
    let env = TestEnv::new("upkeep_s4b_apply");
    let user_home = env.root.join("user_home");
    let trash_files = user_home.join(".local/share/Trash/files");
    let trash_info = user_home.join(".local/share/Trash/info");
    fs::create_dir_all(&trash_files).unwrap();
    fs::create_dir_all(&trash_info).unwrap();

    let item = trash_files.join("junk.bin");
    fs::write(&item, "junk").unwrap();
    let ti = trash_info.join("junk.bin.trashinfo");
    fs::write(&ti, "[Trash Info]\nPath=/tmp/junk.bin\n").unwrap();

    let out = run_with_home(&env, &user_home, &["upkeep"], T0);
    let slug = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let u_list = format!("{slug}.u-list");
    assert!(
        run_with_home(&env, &user_home, &["_run", &u_list, "1"], T0)
            .status
            .success()
    );

    let list_path = env.home.join("projects").join(&slug).join("list.json");
    let list_sha = sha256_file(&list_path);

    // Item 5: approval for a DIFFERENT project's d-clean with the same sha must be refused!
    let other_ev = json!({
        "t": T0 + 1,
        "type": "applied",
        "card": "upkeep-2026-01-01.d-clean",
        "round": 1,
        "choice": "approve",
        "via": "chat",
        "list_sha": list_sha
    });
    env.append_raw_events_line(&format!("{other_ev}\n"));
    let u_apply = format!("{slug}.u-apply");
    let _ = run_with_home(&env, &user_home, &["_run", &u_apply, "1"], T0 + 2);
    let res1: Value = serde_json::from_str(
        &fs::read_to_string(env.home.join("runs").join(&u_apply).join("1/result.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(res1["ok"], false);
    assert!(item.exists());

    // Approve THIS project's d-clean in chat.
    let chat_ev = json!({
        "t": T0 + 3,
        "type": "applied",
        "card": format!("{slug}.d-clean"),
        "round": 1,
        "choice": "approve",
        "via": "chat",
        "list_sha": list_sha
    });
    env.append_raw_events_line(&format!("{chat_ev}\n"));

    // Item 6: simulate crash after moving `item` to holding but before moving `.trashinfo` or updating status.
    let date_str = "2025-12-29";
    let hold_dir = env
        .home
        .join("holding/upkeep")
        .join(format!("{date_str}-{}", &list_sha[..8]));
    fs::create_dir_all(&hold_dir).unwrap();
    fs::rename(&item, hold_dir.join("0000-junk.bin")).unwrap();
    let crashed_manifest = json!({
        "date": date_str,
        "list_sha": list_sha,
        "entries": [{
            "original_path": item.to_string_lossy(),
            "held_name": "0000-junk.bin",
            "trashinfo_original": ti.to_string_lossy(),
            "trashinfo_held": "0000-junk.bin.trashinfo",
            "size": 4,
            "status": "moving"
        }]
    });
    fs::write(
        hold_dir.join("manifest.json"),
        serde_json::to_string_pretty(&crashed_manifest).unwrap(),
    )
    .unwrap();

    // Running u-apply recovers the "moving" entry, moves .trashinfo, and marks it "moved"!
    let _ = run_with_home(&env, &user_home, &["_run", &u_apply, "2"], T0 + 4);
    assert!(
        !ti.exists(),
        ".trashinfo should have been moved during crash recovery"
    );
    assert!(hold_dir.join("0000-junk.bin.trashinfo").exists());
    let recovered: Value =
        serde_json::from_str(&fs::read_to_string(hold_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(recovered["entries"][0]["status"], "moved");

    // Item 7: restore refuses invalid date format, and succeeds for valid date.
    let bad_date = run_with_home(&env, &user_home, &["restore", "../etc"], T0 + 5);
    assert!(!bad_date.status.success());
    let ok_restore = run_with_home(&env, &user_home, &["restore", date_str], T0 + 6);
    assert!(ok_restore.status.success());
    assert!(item.exists());
    assert!(ti.exists());
}

fn write_exec(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn s4d_real_vc_shape_changed_skill_block_safe_and_hermes_missing() {
    let env = TestEnv::new("s4d_scans");
    let user_home = env.root.join("user_home");
    let hermes = user_home.join(".hermes");
    fs::create_dir_all(hermes.join("skills/demo-skill")).unwrap();
    fs::write(hermes.join("skills/demo-skill/SKILL.md"), "# Demo v1\n").unwrap();

    // Fake skillspector: clean on v1, HIGH on v2+.
    write_exec(
        &env.fake_bin.join("skillspector"),
        r#"
if [ "$1" = "--version" ]; then
  echo "skillspector 2.11.1"
  exit 0
fi
DIR="$2"
OUT=""
while [ $# -gt 0 ]; do
  case "$1" in
    --output) OUT="$2"; shift 2 ;;
    *) shift ;;
  esac
done
if grep -q "v1" "$DIR/SKILL.md"; then
  cat <<'EOF' > "$OUT"
{"execution_successful":true,"analysis_completeness":{"is_complete":true},"metadata":{"skillspector_version":"2.11.1"},"issues":[]}
EOF
else
  cat <<'EOF' > "$OUT"
{"execution_successful":true,"analysis_completeness":{"is_complete":true},"metadata":{"skillspector_version":"2.11.1"},"issues":[{"severity":"HIGH","finding":"Shell injection risk","location":{"file":"run.sh"}}]}
EOF
fi
exit 0
"#,
    );

    // Real Status Panel shape: boxes is an object keyed by id; ext has updatable/behind.
    write_exec(
        &env.fake_bin.join("curl"),
        r#"
for arg in "$@"; do
  case "$arg" in
    *api.github.com*)
      echo '{"tag_name":"v2.14.0"}'
      exit 0
      ;;
    *127.0.0.1:8901*)
      echo '{"ok":true,"time":1,"health":{},"groups":{},"ext":{"updatable":15,"outdated":0,"behind":0,"checked":true,"cache_mb":7045},"reclaim":{},"mem":{},"topmem":{},"boxes":{"100":{"label":"nextcloud","desc":"","logo":"","subtype":"","host":"infra-node"},"900":{"label":"orca","desc":"","logo":"","subtype":"","host":"build-node"}}}'
      exit 0
      ;;
  esac
done
exit 1
"#,
    );

    // Day 1: baseline scan (clean).
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0)
            .status
            .success()
    );
    let inv: Value =
        serde_json::from_str(&fs::read_to_string(env.home.join("inventory.json")).unwrap())
            .unwrap();
    assert_eq!(inv["boxes"].as_array().unwrap().len(), 2);
    assert_eq!(inv["nodes"], json!(["build-node", "infra-node"]));

    // Day 2: skill changes to v2 -> daily inventory scans it -> triggers new HIGH!
    fs::write(hermes.join("skills/demo-skill/SKILL.md"), "# Demo v2\n").unwrap();
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0 + 86400)
            .status
            .success()
    );

    // Case A: hermes missing/fails -> no card, "not reviewed".
    write_exec(&env.fake_bin.join("hermes"), "exit 1");
    let out_nr = run_with_home(&env, &user_home, &["upkeep"], T0 + 86400);
    let slug_nr = String::from_utf8_lossy(&out_nr.stdout).trim().to_string();
    assert!(
        run_with_home(
            &env,
            &user_home,
            &["_run", &format!("{slug_nr}.u-list"), "1"],
            T0 + 86400
        )
        .status
        .success()
    );
    let upkeep_nr: Value = serde_json::from_str(
        &fs::read_to_string(env.home.join("projects").join(&slug_nr).join("upkeep.json")).unwrap(),
    )
    .unwrap();
    assert!(upkeep_nr["safety_findings"].as_array().unwrap().is_empty());
    assert!(!upkeep_nr["not_reviewed"].as_array().unwrap().is_empty());

    // Case B: hermes returns VERDICT: BLOCK -> ordinary d-safety card!
    write_exec(&env.fake_bin.join("hermes"), "echo 'VERDICT: BLOCK'");
    let out_blk = run_with_home(&env, &user_home, &["upkeep"], T0 + 2 * 86400);
    let slug_blk = String::from_utf8_lossy(&out_blk.stdout).trim().to_string();
    assert!(
        run_with_home(
            &env,
            &user_home,
            &["_run", &format!("{slug_blk}.u-list"), "1"],
            T0 + 2 * 86400
        )
        .status
        .success()
    );
    let events = env.events();
    let d_safety = events
        .iter()
        .find(|e| e.get("step").and_then(|s| s.as_str()) == Some("d-safety"))
        .expect("d-safety card must be created on BLOCK");
    assert_eq!(d_safety["reserved"], json!(false));
    assert_eq!(
        d_safety["title"],
        json!("Look at these skills with Hermes?")
    );

    // Case C: skill changes to v3 -> daily inventory scans it -> hermes returns VERDICT: SAFE -> no card!
    fs::write(hermes.join("skills/demo-skill/SKILL.md"), "# Demo v3\n").unwrap();
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0 + 3 * 86400)
            .status
            .success()
    );
    write_exec(&env.fake_bin.join("hermes"), "echo 'VERDICT: SAFE'");
    let out_safe = run_with_home(&env, &user_home, &["upkeep"], T0 + 3 * 86400);
    let slug_safe = String::from_utf8_lossy(&out_safe.stdout).trim().to_string();
    assert!(
        run_with_home(
            &env,
            &user_home,
            &["_run", &format!("{slug_safe}.u-list"), "1"],
            T0 + 3 * 86400
        )
        .status
        .success()
    );
    let upkeep_safe: Value = serde_json::from_str(
        &fs::read_to_string(
            env.home
                .join("projects")
                .join(&slug_safe)
                .join("upkeep.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        upkeep_safe["safety_findings"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn s4d_baseline_100_skills_30_high_no_card_one_line() {
    let env = TestEnv::new("s4d_baseline_100");
    let user_home = env.root.join("user_home");
    let skills = user_home.join(".hermes/skills");
    for i in 0..100 {
        let dir = skills.join(format!("skill-{i:03}"));
        fs::create_dir_all(&dir).unwrap();
        let body = if i < 30 { "HIGH_MARKER" } else { "CLEAN" };
        fs::write(dir.join("SKILL.md"), body).unwrap();
    }

    write_exec(
        &env.fake_bin.join("skillspector"),
        r#"
if [ "$1" = "--version" ]; then echo "2.11.1"; exit 0; fi
DIR="$2"
OUT=""
while [ $# -gt 0 ]; do
  case "$1" in --output) OUT="$2"; shift 2 ;; *) shift ;; esac
done
if grep -q "HIGH_MARKER" "$DIR/SKILL.md"; then
  echo '{"execution_successful":true,"analysis_completeness":{"is_complete":true},"metadata":{"skillspector_version":"2.11.1"},"issues":[{"severity":"HIGH","finding":"Harmless word","location":{"file":"SKILL.md"}}]}' > "$OUT"
else
  echo '{"execution_successful":true,"analysis_completeness":{"is_complete":true},"metadata":{"skillspector_version":"2.11.1"},"issues":[]}' > "$OUT"
fi
exit 0
"#,
    );

    // Run daily inventory twice (60 + 40 = 100 skills scanned in baseline).
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0)
            .status
            .success()
    );
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0 + 86400)
            .status
            .success()
    );

    // Weekly upkeep: 30 baseline HIGH hints -> NO card, one line "30 skills have scanner hints, not reviewed".
    let out = run_with_home(&env, &user_home, &["upkeep"], T0 + 2 * 86400);
    let slug = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(
        run_with_home(
            &env,
            &user_home,
            &["_run", &format!("{slug}.u-list"), "1"],
            T0 + 2 * 86400
        )
        .status
        .success()
    );
    let upkeep: Value = serde_json::from_str(
        &fs::read_to_string(env.home.join("projects").join(&slug).join("upkeep.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(upkeep["baseline_hint_count"], json!(30));
    assert!(upkeep["safety_findings"].as_array().unwrap().is_empty());
    let has_line = upkeep["lines"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["text"].as_str() == Some("30 skills have scanner hints, not reviewed"));
    assert!(has_line);
    assert!(
        !env.events()
            .iter()
            .any(|e| e.get("step").and_then(|s| s.as_str()) == Some("d-safety"))
    );
}

#[test]
fn s4d_symlinks_nested_ignored_dirs_noise_ssh_and_cloudflare() {
    let env = TestEnv::new("s4d_details");
    let user_home = env.root.join("user_home");
    let hermes = user_home.join(".hermes");
    let skills = hermes.join("skills");

    // 1. Symlinked skill inside home_dir
    let real_target = user_home.join("linked_target");
    fs::create_dir_all(&real_target).unwrap();
    fs::write(real_target.join("SKILL.md"), "# Linked\n").unwrap();
    fs::create_dir_all(&skills).unwrap();
    std::os::unix::fs::symlink(&real_target, skills.join("my-linked-skill")).unwrap();

    // 2. Outer skill containing an inner skill + __pycache__
    let outer = skills.join("outer-skill");
    let inner = outer.join("inner-skill");
    let pycache = outer.join("__pycache__");
    fs::create_dir_all(&inner).unwrap();
    fs::create_dir_all(&pycache).unwrap();
    fs::write(outer.join("SKILL.md"), "# Outer\n").unwrap();
    fs::write(inner.join("SKILL.md"), "# Inner v1\n").unwrap();
    fs::write(pycache.join("x.pyc"), "v1").unwrap();

    // 3. SSH keys deduplicated without .pub
    let ssh_dir = user_home.join(".ssh");
    fs::create_dir_all(&ssh_dir).unwrap();
    fs::write(ssh_dir.join("id_ed25519"), "priv").unwrap();
    fs::write(ssh_dir.join("id_ed25519.pub"), "pub").unwrap();
    fs::write(ssh_dir.join("deploy_key"), "priv").unwrap();
    fs::write(ssh_dir.join("deploy_key.pub"), "pub").unwrap();

    // 4. Noisy services filtered
    write_exec(
        &env.fake_bin.join("systemctl"),
        "printf 'dbus-org.foo.service loaded active running\napp-gnome.service loaded active running\nfactory-step-1.service loaded active running\nfactory.service loaded active running\n'",
    );

    // 5. Cloudflare skill without .source
    let cf = skills.join("cloudflare/security-audit");
    fs::create_dir_all(&cf).unwrap();
    fs::write(cf.join("SKILL.md"), "# CF\n").unwrap();

    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0)
            .status
            .success()
    );
    let inv1: Value =
        serde_json::from_str(&fs::read_to_string(env.home.join("inventory.json")).unwrap())
            .unwrap();
    assert!(inv1["skills"].get("my-linked-skill").is_some());
    assert_eq!(inv1["services"], json!(["factory.service"]));
    assert_eq!(inv1["ssh_keys"], json!(["deploy_key", "id_ed25519"]));
    let outer_hash_1 = inv1["skills"]["outer-skill"].as_str().unwrap().to_string();

    // Modify inner skill and __pycache__ -> outer skill's hash must NOT change!
    fs::write(inner.join("SKILL.md"), "# Inner v2\n").unwrap();
    fs::write(pycache.join("x.pyc"), "v2").unwrap();
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0 + 10)
            .status
            .success()
    );
    let inv2: Value =
        serde_json::from_str(&fs::read_to_string(env.home.join("inventory.json")).unwrap())
            .unwrap();
    assert_eq!(
        inv2["skills"]["outer-skill"].as_str().unwrap(),
        outer_hash_1
    );
}

#[test]
fn s4c_unreadable_source_keeps_last_known_never_gone() {
    let env = TestEnv::new("s4c_unreadable");
    let user_home = env.root.join("user_home");
    let hermes = user_home.join(".hermes");
    fs::create_dir_all(hermes.join("bin")).unwrap();
    fs::write(hermes.join("bin/tool-a"), "#!/bin/sh\n").unwrap();

    // Fake systemctl succeeds on run 1 with factory.service.
    write_exec(
        &env.fake_bin.join("systemctl"),
        "echo 'factory.service loaded active running Factory'",
    );
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0)
            .status
            .success()
    );
    let inv1: Value =
        serde_json::from_str(&fs::read_to_string(env.home.join("inventory.json")).unwrap())
            .unwrap();
    assert_eq!(inv1["services"], json!(["factory.service"]));

    // On run 2, systemctl fails -> services must keep ["factory.service"], NOT be marked gone,
    // and notes must say "services: could not check".
    write_exec(&env.fake_bin.join("systemctl"), "exit 1");
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0 + 60)
            .status
            .success()
    );
    let inv2: Value =
        serde_json::from_str(&fs::read_to_string(env.home.join("inventory.json")).unwrap())
            .unwrap();
    assert_eq!(inv2["services"], json!(["factory.service"]));
    assert!(inv2["diff_gone"].as_array().unwrap().is_empty());
    assert!(
        inv2["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str() == Some("services: could not check"))
    );
}

#[test]
fn s4e_new_skill_after_baseline_is_reviewed_with_cost() {
    let env = TestEnv::new("s4e_new_skill");
    let user_home = env.root.join("user_home");
    let hermes = user_home.join(".hermes");
    fs::create_dir_all(hermes.join("skills/old-skill")).unwrap();
    fs::write(hermes.join("skills/old-skill/SKILL.md"), "# Old\n").unwrap();

    write_exec(
        &env.fake_bin.join("skillspector"),
        r#"
if [ "$1" = "--version" ]; then echo "2.11.1"; exit 0; fi
DIR="$2"
OUT=""
while [ $# -gt 0 ]; do
  case "$1" in --output) OUT="$2"; shift 2 ;; *) shift ;; esac
done
if grep -q "NEW_RISKY" "$DIR/SKILL.md"; then
  echo '{"execution_successful":true,"analysis_completeness":{"is_complete":true},"metadata":{"skillspector_version":"2.11.1"},"issues":[{"severity":"CRITICAL","finding":"Exfil","location":{"file":"run.sh"}}]}' > "$OUT"
else
  echo '{"execution_successful":true,"analysis_completeness":{"is_complete":true},"metadata":{"skillspector_version":"2.11.1"},"issues":[]}' > "$OUT"
fi
exit 0
"#,
    );

    // Day 1: baseline records only `old-skill`.
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0)
            .status
            .success()
    );

    // Day 2: brand new skill installed with CRITICAL finding -> NOT in baseline -> MUST be reviewed!
    fs::create_dir_all(hermes.join("skills/brand-new")).unwrap();
    fs::write(hermes.join("skills/brand-new/SKILL.md"), "NEW_RISKY\n").unwrap();
    assert!(
        run_with_home(&env, &user_home, &["upkeep", "--inventory"], T0 + 86400)
            .status
            .success()
    );

    // Fake hermes emits session_id on stderr and VERDICT: BLOCK on stdout.
    // Fake python3 returns cost $0.0325 for that session.
    write_exec(
        &env.fake_bin.join("hermes"),
        "echo 'session_id: sess-review-42' >&2\necho 'VERDICT: BLOCK'",
    );
    write_exec(
        &env.fake_bin.join("python3"),
        r#"echo '{"found":true,"usd":0.0325}'"#,
    );

    let out = run_with_home(&env, &user_home, &["upkeep"], T0 + 2 * 86400);
    let slug = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(
        run_with_home(
            &env,
            &user_home,
            &["_run", &format!("{slug}.u-list"), "1"],
            T0 + 2 * 86400
        )
        .status
        .success()
    );

    let upkeep: Value = serde_json::from_str(
        &fs::read_to_string(env.home.join("projects").join(&slug).join("upkeep.json")).unwrap(),
    )
    .unwrap();
    assert!(
        !upkeep["safety_findings"].as_array().unwrap().is_empty(),
        "new skill installed after baseline must be reviewed and blocked"
    );
    let safety_line = upkeep["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"].as_str() == Some("Tool safety"))
        .unwrap();
    assert!(
        safety_line["text"]
            .as_str()
            .unwrap()
            .contains("review cost $0.0325"),
        "weekly line should show review cost: {safety_line}"
    );
}
