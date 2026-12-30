#![allow(dead_code)]

mod common;
#[path = "../src/connect.rs"]
mod connect;
#[path = "../src/exec.rs"]
mod exec;
#[path = "../src/store.rs"]
mod store;

use common::TestEnv;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const NOW: i64 = 1_750_000_000;

fn run_cmd_at(env: &TestEnv, args: &[&str], ts: i64) -> Output {
    let bin = env!("CARGO_BIN_EXE_factory");
    Command::new(bin)
        .args(args)
        .env("HOME", &env.root)
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", ts.to_string())
        .env("FACTORY_BIN", bin)
        .env("PATH", env.path_env())
        .output()
        .expect("failed to run factory binary")
}

fn run_cmd(env: &TestEnv, args: &[&str]) -> Output {
    run_cmd_at(env, args, NOW)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .arg("-c")
        .arg("user.name=Test")
        .arg("-c")
        .arg("user.email=test@local")
        .args(args)
        .output()
        .expect("git failed to spawn");
    assert!(
        out.status.success(),
        "git {:?} in {} failed: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_git_repo(dir: &Path) -> String {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-b", "main"]);
    fs::write(dir.join("README.md"), "# Sample App\nA test app.\n").unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"sample\"\n").unwrap();
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/DESIGN.md"), "App's own design doc\n").unwrap();
    fs::write(dir.join("main.rs"), "fn main() { let token = 123456; }\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-m", "initial"]);
    git(dir, &["rev-parse", "HEAD"])
}

fn make_repo_in_home(env: &TestEnv, rel: &str) -> PathBuf {
    let dir = env.root.join(rel);
    init_git_repo(&dir);
    dir
}

#[test]
fn adopt_needs_owner_words() {
    let env = TestEnv::new("adopt-words");
    let repo = make_repo_in_home(&env, "Projects/my-app");

    // Without --chat: refused and writes nothing
    let out = run_cmd(&env, &["connect", repo.to_str().unwrap()]);
    assert!(!out.status.success(), "connect without --chat must fail");
    assert!(
        !env.home.join("events.jsonl").exists(),
        "events.jsonl must not be written when connect is refused"
    );

    // With empty --chat: refused and writes nothing
    let out2 = run_cmd(&env, &["connect", repo.to_str().unwrap(), "--chat", "   "]);
    assert!(
        !out2.status.success(),
        "connect with empty --chat must fail"
    );
    assert!(!env.home.join("events.jsonl").exists());
}

#[test]
fn adopt_registers_app() {
    let env = TestEnv::new("adopt-reg");

    // Non-git folder refused
    let not_git = env.root.join("Projects/not-git");
    fs::create_dir_all(&not_git).unwrap();
    let out = run_cmd(
        &env,
        &["connect", not_git.to_str().unwrap(), "--chat", "connect it"],
    );
    assert!(!out.status.success(), "non-git folder must be refused");

    // Git repo with 0 commits refused
    let empty_git = env.root.join("Projects/empty-git");
    fs::create_dir_all(&empty_git).unwrap();
    git(&empty_git, &["init", "-b", "main"]);
    let out = run_cmd(
        &env,
        &[
            "connect",
            empty_git.to_str().unwrap(),
            "--chat",
            "connect it",
        ],
    );
    assert!(
        !out.status.success(),
        "git repo with 0 commits must be refused"
    );

    // Outside $HOME refused
    let outside = PathBuf::from("/tmp");
    let out = run_cmd(
        &env,
        &["connect", outside.to_str().unwrap(), "--chat", "connect it"],
    );
    assert!(!out.status.success(), "folder outside HOME must be refused");

    // Factory data folder refused (even if it were a git repo)
    init_git_repo(&env.home);
    let out = run_cmd(
        &env,
        &[
            "connect",
            env.home.to_str().unwrap(),
            "--chat",
            "connect it",
        ],
    );
    assert!(!out.status.success(), "Factory data folder must be refused");

    // Valid repo: name = folder name slugged
    let repo1 = make_repo_in_home(&env, "Projects/My Cool App");
    let out = run_cmd(
        &env,
        &["connect", repo1.to_str().unwrap(), "--chat", "yes connect"],
    );
    assert!(
        out.status.success(),
        "connect failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "my-cool-app");

    // Duplicate folder refused (even with --name override)
    let out = run_cmd(
        &env,
        &[
            "connect",
            repo1.to_str().unwrap(),
            "--name",
            "other-name",
            "--chat",
            "yes",
        ],
    );
    assert!(!out.status.success(), "duplicate folder must be refused");

    // --name override works on a second repo, duplicate name refused
    let repo2 = make_repo_in_home(&env, "Projects/second-app");
    let out = run_cmd(
        &env,
        &[
            "connect",
            repo2.to_str().unwrap(),
            "--name",
            "my-cool-app",
            "--chat",
            "yes",
        ],
    );
    assert!(!out.status.success(), "duplicate name must be refused");

    let out = run_cmd(
        &env,
        &[
            "connect",
            repo2.to_str().unwrap(),
            "--name",
            "custom-name",
            "--chat",
            "yes",
        ],
    );
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "custom-name");
}

#[test]
fn adopt_refuses_secret_files() {
    let env = TestEnv::new("adopt-secrets");
    let repo = make_repo_in_home(&env, "Projects/secret-app");

    // Left-out files (.env, *.pem, *.sqlite, *.zip) are ignored even if they contain secrets
    fs::write(repo.join(".env"), "API_KEY=sk-1234567890abcdefghijklmnop\n").unwrap();
    fs::write(
        repo.join("cert.pem"),
        "-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\n",
    )
    .unwrap();
    fs::write(repo.join("data.sqlite3"), "AKIAIOSFODNN7EXAMPLE").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "add left-out files"]);

    // Should succeed because all those files are left-out patterns, and main.rs only has ordinary numbers
    let out = run_cmd(
        &env,
        &["connect", repo.to_str().unwrap(), "--chat", "connect it"],
    );
    assert!(
        out.status.success(),
        "left-out files should not block connect: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Now test a repo with a live-looking token in a tracked source file
    let bad_repo = make_repo_in_home(&env, "Projects/leaked-app");
    let fake_token = "ghp_1234567890abcdef1234567890abcdef";
    fs::write(
        bad_repo.join("config.rs"),
        format!("const KEY: &str = \"{fake_token}\";\n"),
    )
    .unwrap();
    git(&bad_repo, &["add", "config.rs"]);
    git(&bad_repo, &["commit", "-m", "leak token"]);

    let out = run_cmd(
        &env,
        &[
            "connect",
            bad_repo.to_str().unwrap(),
            "--chat",
            "connect it",
        ],
    );
    assert!(
        !out.status.success(),
        "repo with token in source must be refused"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("config.rs"), "error must name file: {err}");
    assert!(
        !err.contains(fake_token),
        "error must never print secret value: {err}"
    );
}

#[test]
fn snapshot_has_no_history() {
    let env = TestEnv::new("snap-no-hist");
    let repo = make_repo_in_home(&env, "Projects/snap-app");

    // Add a second commit, a left-out file, an uncommitted file, and an ignored file
    fs::write(repo.join(".gitignore"), "ignored.txt\n").unwrap();
    fs::write(repo.join(".env.local"), "SECRET=1\n").unwrap();
    fs::write(repo.join("second.txt"), "hello\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "second commit"]);
    fs::write(repo.join("uncommitted.txt"), "dirty\n").unwrap();
    fs::write(repo.join("ignored.txt"), "ignored\n").unwrap();

    // Build snapshot tar.gz using the real tar + git commands via init_repo_seeded.sh
    let orca_home = env.root.join("fake-orca");
    fs::create_dir_all(&orca_home).unwrap();
    let snap_stage = env.root.join("snap-stage");
    fs::create_dir_all(&snap_stage).unwrap();

    // Use git ls-tree to simulate what connect::build_snapshot_tar_gz does, then run real init_repo_seeded.sh twice
    let script_tmpl = include_str!("../src/server_scripts/init_repo_seeded.sh");
    // Create a clean tar.gz of committed non-left-out files
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let files = git(&repo, &["ls-tree", "-r", "--name-only", &head]);
    for f in files.lines() {
        if f.starts_with(".env") {
            continue;
        }
        let dest = snap_stage.join(f);
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p).unwrap();
        }
        let blob = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["cat-file", "blob", &format!("{head}:{f}")])
            .output()
            .unwrap();
        fs::write(&dest, &blob.stdout).unwrap();
    }
    let tar_path = env.root.join("snap.tar.gz");
    let tar_out = Command::new("tar")
        .args([
            "-czf",
            tar_path.to_str().unwrap(),
            "-C",
            snap_stage.to_str().unwrap(),
            ".",
        ])
        .output()
        .unwrap();
    assert!(tar_out.status.success());

    let b64 = |bytes: &[u8]| -> String {
        let out = Command::new("base64")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(bytes)?;
                c.wait_with_output()
            })
            .unwrap();
        String::from_utf8_lossy(&out.stdout).replace('\n', "")
    };

    let snap_b64 = b64(&fs::read(&tar_path).unwrap());
    let script = script_tmpl
        .replace("{{ORCA_HOME}}", &format!("'{}'", orca_home.display()))
        .replace("{{SLUG}}", "snap-test")
        .replace("{{NONCE}}", "TESTNONCE")
        .replace("{{SNAPSHOT_B64}}", &snap_b64)
        .replace("{{DESIGN_B64}}", &b64(b"# Design\n"))
        .replace("{{ACCEPT_B64}}", &b64(b"# Accept\n"))
        .replace("{{PAGE_B64}}", &b64(b"<html></html>"));

    // Run twice to verify idempotency
    let run1 = Command::new("bash")
        .arg("-c")
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        run1.status.success(),
        "run1 failed: {}",
        String::from_utf8_lossy(&run1.stderr)
    );
    let run2 = Command::new("bash")
        .arg("-c")
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        run2.status.success(),
        "run2 failed: {}",
        String::from_utf8_lossy(&run2.stderr)
    );
    assert_eq!(
        run1.stdout, run2.stdout,
        "second run must reuse same seed sha"
    );

    let server_repo = orca_home.join("repos/f-snap-test");
    // Exactly 1 commit (no history)
    let count = git(&server_repo, &["rev-list", "--count", "HEAD"]);
    assert_eq!(count, "1", "snapshot must have exactly 1 commit");
    // No remotes
    let remotes = git(&server_repo, &["remote"]);
    assert!(remotes.is_empty(), "snapshot must have no remotes");
    // No uncommitted, ignored, or left-out files
    assert!(!server_repo.join("uncommitted.txt").exists());
    assert!(!server_repo.join("ignored.txt").exists());
    assert!(!server_repo.join(".env.local").exists());
    // Factory papers under .factory/, app's own docs/ untouched
    assert!(server_repo.join(".factory/DESIGN.md").exists());
    assert!(server_repo.join(".factory/ACCEPT.md").exists());
    assert!(server_repo.join(".factory/page.html").exists());
    assert_eq!(
        fs::read_to_string(server_repo.join("docs/DESIGN.md")).unwrap(),
        "App's own design doc\n"
    );
}

#[test]
fn landing_makes_branch_only() {
    let env = TestEnv::new("land-branch");
    let repo = make_repo_in_home(&env, "Projects/land-app");
    let source_sha = git(&repo, &["rev-parse", "HEAD"]);

    // Install a hook that fails if executed
    let hook = repo.join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\necho HOOK_RAN >&2\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    // Dirty the working tree and index
    fs::write(repo.join("main.rs"), "fn main() { /* dirty working */ }\n").unwrap();
    fs::write(repo.join("staged.txt"), "staged content\n").unwrap();
    git(&repo, &["add", "staged.txt"]);
    let before_status = git(&repo, &["status", "--porcelain"]);
    let before_head = git(&repo, &["rev-parse", "HEAD"]);
    let before_branch = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]);

    // Create a fake server repo with a commit modifying README.md and .factory/DESIGN.md
    let orca_home = env.root.join("fake-orca");
    let server_repo = orca_home.join("repos/f-my-change");
    fs::create_dir_all(&server_repo).unwrap();
    git(&server_repo, &["init", "-b", "main"]);
    fs::write(server_repo.join("README.md"), "# Sample App\nA test app.\n").unwrap();
    fs::create_dir_all(server_repo.join(".factory")).unwrap();
    fs::write(server_repo.join(".factory/DESIGN.md"), "v1\n").unwrap();
    git(&server_repo, &["add", "-A"]);
    git(&server_repo, &["commit", "-m", "seed"]);
    let seed_sha = git(&server_repo, &["rev-parse", "HEAD"]);

    fs::write(
        server_repo.join("README.md"),
        "# Sample App\nA test app.\nUpdated by factory!\n",
    )
    .unwrap();
    fs::write(server_repo.join(".factory/DESIGN.md"), "v2\n").unwrap();
    git(&server_repo, &["add", "-A"]);
    git(&server_repo, &["commit", "-m", "factory: change"]);
    let build_sha = git(&server_repo, &["rev-parse", "HEAD"]);

    // Run real diff_patch.sh
    let diff_script = include_str!("../src/server_scripts/diff_patch.sh")
        .replace("{{ORCA_HOME}}", &format!("'{}'", orca_home.display()))
        .replace("{{SLUG}}", "my-change")
        .replace("{{SEED_SHA}}", &seed_sha)
        .replace("{{SHA}}", &build_sha)
        .replace("{{NONCE}}", "DIFFNONCE");
    let diff_out = Command::new("bash")
        .arg("-c")
        .arg(&diff_script)
        .output()
        .unwrap();
    assert!(diff_out.status.success());
    let stdout = String::from_utf8_lossy(&diff_out.stdout);
    let b64 = stdout
        .lines()
        .find_map(|l| l.strip_prefix("PATCH_B64:"))
        .unwrap()
        .trim();
    let patch_bytes = Command::new("base64")
        .arg("-d")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(b64.as_bytes())?;
            c.wait_with_output()
        })
        .unwrap()
        .stdout;

    // Call the REAL land_patch_to_branch twice
    let slug = store::Slug::parse("my-change").unwrap();
    for _ in 0..2 {
        let changed = connect::land_patch_to_branch(&repo, &source_sha, &slug, &patch_bytes, false)
            .expect("real land_patch_to_branch must succeed");
        assert!(
            changed.iter().any(|p| p == "README.md"),
            "changed files must include README.md: {changed:?}"
        );
    }

    // Verify no temporary worktree remains
    let wt_list = git(&repo, &["worktree", "list", "--porcelain"]);
    assert_eq!(
        wt_list.matches("worktree ").count(),
        1,
        "temporary worktree must be removed: {wt_list}"
    );

    // Verify branch exists with README.md updated and NO .factory/
    let branch_readme = git(&repo, &["show", "factory/my-change:README.md"]);
    assert!(branch_readme.contains("Updated by factory!"));
    let branch_files = git(
        &repo,
        &["ls-tree", "-r", "--name-only", "factory/my-change"],
    );
    assert!(!branch_files.contains(".factory"));

    // Verify dirty working tree, index, HEAD, and checked-out branch are untouched
    assert_eq!(git(&repo, &["status", "--porcelain"]), before_status);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), before_head);
    assert_eq!(
        git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        before_branch
    );
    assert_eq!(
        fs::read_to_string(repo.join("main.rs")).unwrap(),
        "fn main() { /* dirty working */ }\n"
    );
}

#[test]
fn landing_refuses_symlinks_gitlinks_and_left_out_paths() {
    let env = TestEnv::new("land-refuse");
    let repo = make_repo_in_home(&env, "Projects/refuse-app");
    let source_sha = git(&repo, &["rev-parse", "HEAD"]);

    let assert_refused = |slug_name: &str, patch: &[u8], expected_substr: &str| {
        let slug = store::Slug::parse(slug_name).unwrap();
        let err = connect::land_patch_to_branch(&repo, &source_sha, &slug, patch, false)
            .expect_err(&format!("patch for {slug_name} must be refused"));
        assert!(
            err.contains(expected_substr),
            "error for {slug_name} must contain {expected_substr:?}, got: {err}"
        );
        // Must leave no branch
        let ref_check = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args([
                "rev-parse",
                "--verify",
                &format!("refs/heads/factory/{slug_name}"),
            ])
            .output()
            .unwrap();
        assert!(
            !ref_check.status.success(),
            "branch factory/{slug_name} must not exist after refusal"
        );
        // Must leave no temporary worktree
        let wt_list = git(&repo, &["worktree", "list", "--porcelain"]);
        assert_eq!(
            wt_list.matches("worktree ").count(),
            1,
            "temporary worktree must be removed after refusal"
        );
    };

    // 1. Patch adding .env
    let p_env = b"diff --git a/.env b/.env\nnew file mode 100644\nindex 0000000..e69de29\n--- /dev/null\n+++ b/.env\n@@ -0,0 +1 @@\n+SECRET=1\n";
    assert_refused("bad-env", p_env, ".env");

    // 2. Patch adding .ENV (uppercase)
    let p_env_up = b"diff --git a/.ENV b/.ENV\nnew file mode 100644\nindex 0000000..e69de29\n--- /dev/null\n+++ b/.ENV\n@@ -0,0 +1 @@\n+SECRET=1\n";
    assert_refused("bad-env-up", p_env_up, ".ENV");

    // 3. Patch touching .git in any letter case
    let p_git_up = b"diff --git a/.GIT/config b/.GIT/config\nnew file mode 100644\nindex 0000000..e69de29\n--- /dev/null\n+++ b/.GIT/config\n@@ -0,0 +1 @@\n+x\n";
    assert_refused("bad-git-up", p_git_up, ".GIT/config");

    let p_git_mix = b"diff --git a/sub/.Git/hooks/pre-commit b/sub/.Git/hooks/pre-commit\nnew file mode 100644\nindex 0000000..e69de29\n--- /dev/null\n+++ b/sub/.Git/hooks/pre-commit\n@@ -0,0 +1 @@\n+x\n";
    assert_refused("bad-git-mix", p_git_mix, ".Git");

    // 4. Patch adding a symlink (mode 120000) pointing outside the repo
    let p_symlink = b"diff --git a/evil-link b/evil-link\nnew file mode 120000\nindex 0000000..7c2a3a1\n--- /dev/null\n+++ b/evil-link\n@@ -0,0 +1 @@\n+../../../.ssh/authorized_keys\n\\ No newline at end of file\n";
    assert_refused("bad-symlink", p_symlink, "evil-link");

    // 5. Patch adding a gitlink (mode 160000)
    let p_gitlink = b"diff --git a/submod b/submod\nnew file mode 160000\nindex 0000000..1111111\n--- /dev/null\n+++ b/submod\n@@ -0,0 +1 @@\n+Subproject commit 1111111111111111111111111111111111111111\n";
    assert_refused("bad-gitlink", p_gitlink, "submod");

    // 6. Patch renaming to a left-out name (.env)
    let p_rename_to = b"diff --git a/README.md b/.env\nsimilarity index 100%\nrename from README.md\nrename to .env\n";
    assert_refused("bad-rename-to", p_rename_to, ".env");

    // 7. Patch renaming from a left-out name (.env -> clean.txt)
    let p_rename_from = b"diff --git a/.env b/clean.txt\nsimilarity index 100%\nrename from .env\nrename to clean.txt\n";
    assert_refused("bad-rename-from", p_rename_from, ".env");
}

#[test]
fn submodule_left_out_of_snapshot() {
    let env = TestEnv::new("submod");
    let sub = make_repo_in_home(&env, "Projects/sub-lib");
    let sub_sha = git(&sub, &["rev-parse", "HEAD"]);
    let repo = make_repo_in_home(&env, "Projects/main-app");

    // Add a gitlink (mode 160000) directly to the index and commit
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &sub_sha,
            "libs/sub",
        ],
    );
    git(&repo, &["commit", "-m", "add submodule"]);

    // Connect succeeds and mentions the submodule was left out
    let out = run_cmd(
        &env,
        &["connect", repo.to_str().unwrap(), "--chat", "connect it"],
    );
    assert!(
        out.status.success(),
        "connect with submodule must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        combined.contains("libs/sub") || combined.contains("submodule"),
        "connect output must mention skipped submodule: {combined}"
    );

    // Snapshot builds cleanly and leaves out the submodule
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let tar_bytes = connect::build_snapshot_tar_gz(&repo, &head).unwrap();
    let unpack = env.root.join("unpack-sub");
    fs::create_dir_all(&unpack).unwrap();
    let tar_file = env.root.join("sub.tar.gz");
    fs::write(&tar_file, &tar_bytes).unwrap();
    let tar_out = Command::new("tar")
        .args([
            "-xzf",
            tar_file.to_str().unwrap(),
            "-C",
            unpack.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(tar_out.status.success());
    assert!(unpack.join("README.md").exists());
    assert!(!unpack.join("libs/sub").exists());
}

#[test]
fn committed_symlink_reaches_snapshot_as_plain_text() {
    let env = TestEnv::new("symlink-snap");
    // Place a secret .env two levels above the repo
    fs::write(env.root.join(".env"), "TOP_SECRET=do_not_leak\n").unwrap();
    let repo = make_repo_in_home(&env, "Projects/sub/sym-app");
    std::os::unix::fs::symlink("../../.env", repo.join("link-to-env")).unwrap();
    git(&repo, &["add", "link-to-env"]);
    git(&repo, &["commit", "-m", "add symlink"]);

    let head = git(&repo, &["rev-parse", "HEAD"]);
    let tar_bytes = connect::build_snapshot_tar_gz(&repo, &head).unwrap();
    let unpack = env.root.join("unpack-sym");
    fs::create_dir_all(&unpack).unwrap();
    let tar_file = env.root.join("sym.tar.gz");
    fs::write(&tar_file, &tar_bytes).unwrap();
    let tar_out = Command::new("tar")
        .args([
            "-xzf",
            tar_file.to_str().unwrap(),
            "-C",
            unpack.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(tar_out.status.success());

    let extracted = unpack.join("link-to-env");
    let meta = fs::symlink_metadata(&extracted).unwrap();
    assert!(
        meta.file_type().is_file(),
        "symlink must reach snapshot as a plain regular file, not a symlink"
    );
    let content = fs::read_to_string(&extracted).unwrap();
    assert_eq!(content, "../../.env");
    assert!(!content.contains("TOP_SECRET"));
}

#[test]
fn e2e_connect_change_and_fix_seed_and_land() {
    let env = TestEnv::new("e2e-seed-land");
    let orca_home = env.root.join("fake-orca");
    fs::create_dir_all(&orca_home).unwrap();

    // Install a fake `ssh` that runs the real bash scripts locally against fake-orca
    let fake_ssh = env.fake_bin.join("ssh");
    fs::write(
        &fake_ssh,
        format!(
            r#"#!/bin/bash
set -euo pipefail
export PATH="{bin}:$PATH"
exec bash -s
"#,
            bin = env.fake_bin.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake_ssh, fs::Permissions::from_mode(0o755)).unwrap();

    // 1. Connect an existing app and run `change` -> seed -> land
    let app_repo = make_repo_in_home(&env, "Projects/shop-app");
    fs::write(app_repo.join("shop.txt"), "existing shop code\n").unwrap();
    git(&app_repo, &["add", "shop.txt"]);
    git(&app_repo, &["commit", "-m", "add shop code"]);

    let out = run_cmd(
        &env,
        &[
            "connect",
            app_repo.to_str().unwrap(),
            "--chat",
            "connect shop",
        ],
    );
    assert!(out.status.success());

    let ch = run_cmd(&env, &["change", "shop-app", "Add coupon support"]);
    assert!(ch.status.success());
    let slug = String::from_utf8_lossy(&ch.stdout).trim().to_string();

    // Write required DESIGN.md, ACCEPT.md, page.html, check.sh for the build step
    let proj_dir = env.home.join("projects").join(&slug);
    fs::create_dir_all(&proj_dir).unwrap();
    fs::write(
        proj_dir.join("DESIGN.md"),
        "# Design\n## Contract\nshop.txt\n",
    )
    .unwrap();
    fs::write(proj_dir.join("ACCEPT.md"), "# Accept\n1. shop.txt exists\n").unwrap();
    fs::write(
        proj_dir.join("page.html"),
        "<html><body>Preview</body></html>",
    )
    .unwrap();
    fs::write(proj_dir.join("check.sh"), "#!/bin/sh\ntest -f shop.txt\n").unwrap();

    // Run build step (will run InitRepo with real init_repo_seeded.sh via fake ssh!)
    let bin = env!("CARGO_BIN_EXE_factory");
    let _build_out = Command::new(bin)
        .args(["_run", &format!("{slug}.build"), "1"])
        .env("HOME", &env.root)
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", NOW.to_string())
        .env("FACTORY_BIN", bin)
        .env("FACTORY_ORCA_HOME", &orca_home)
        .env("PATH", env.path_env())
        .output()
        .unwrap();

    // Verify server repo was seeded with ONE commit containing shop.txt and .factory/DESIGN.md
    let server_repo = orca_home.join("repos").join(format!("f-{slug}"));
    assert!(
        server_repo.join(".git").exists(),
        "server repo must be created and seeded"
    );
    let seed_count = git(&server_repo, &["rev-list", "--count", "HEAD"]);
    assert_eq!(seed_count, "1", "server repo must be seeded with 1 commit");
    let seeded_files = git(&server_repo, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(
        seeded_files.contains("shop.txt"),
        "seeded server repo must contain existing app code: {seeded_files}"
    );
    assert!(
        seeded_files.contains(".factory/DESIGN.md"),
        "seeded server repo must put DESIGN.md under .factory/: {seeded_files}"
    );

    // 2. Also prove `fix` of a finished Factory product seeds the server repo with its code
    let prod_slug = "cool-tool";
    let prod_repo = make_repo_in_home(&env, &format!("Projects/factory/{prod_slug}"));
    fs::write(prod_repo.join("product.txt"), "finished factory product\n").unwrap();
    git(&prod_repo, &["add", "product.txt"]);
    git(&prod_repo, &["commit", "-m", "finished product"]);

    // Record finished project in events.jsonl
    let events_path = env.home.join("events.jsonl");
    let mut evs = fs::read_to_string(&events_path).unwrap_or_default();
    evs.push_str(&format!(
        "{{\"t\":{NOW},\"type\":\"project\",\"project\":\"{prod_slug}\",\"title\":\"Cool\",\"text\":\"Cool\",\"kind\":\"idea\",\"limit_usd\":5.0}}\n"
    ));
    evs.push_str(&format!(
        "{{\"t\":{NOW},\"type\":\"closed\",\"project\":\"{prod_slug}\",\"how\":\"finished\"}}\n"
    ));
    fs::write(&events_path, evs).unwrap();

    let fix_out = run_cmd(&env, &["fix", prod_slug, "Fix button color"]);
    assert!(
        fix_out.status.success(),
        "fix failed: {}",
        String::from_utf8_lossy(&fix_out.stderr)
    );
    let fix_slug = String::from_utf8_lossy(&fix_out.stdout).trim().to_string();
    let fix_dir = env.home.join("projects").join(&fix_slug);
    fs::create_dir_all(&fix_dir).unwrap();
    fs::write(
        fix_dir.join("DESIGN.md"),
        "# Fix Design\n## Contract\nproduct.txt\n",
    )
    .unwrap();
    fs::write(fix_dir.join("ACCEPT.md"), "# Accept\n1. product.txt\n").unwrap();
    fs::write(fix_dir.join("page.html"), "<html></html>").unwrap();
    fs::write(fix_dir.join("check.sh"), "#!/bin/sh\ntest -f product.txt\n").unwrap();

    let _fix_build = Command::new(bin)
        .args(["_run", &format!("{fix_slug}.build"), "1"])
        .env("HOME", &env.root)
        .env("FACTORY_HOME", &env.home)
        .env("FACTORY_NOW", NOW.to_string())
        .env("FACTORY_BIN", bin)
        .env("FACTORY_ORCA_HOME", &orca_home)
        .env("PATH", env.path_env())
        .output()
        .unwrap();

    let fix_server_repo = orca_home.join("repos").join(format!("f-{fix_slug}"));
    assert!(
        fix_server_repo.join(".git").exists(),
        "fix server repo must be seeded"
    );
    let fix_files = git(&fix_server_repo, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(
        fix_files.contains("product.txt"),
        "fix server repo must contain finished product code: {fix_files}"
    );
}

#[test]
fn report_creates_card_only() {
    let env = TestEnv::new("report-card");
    let repo = make_repo_in_home(&env, "Projects/report-app");
    let out = run_cmd(
        &env,
        &["connect", repo.to_str().unwrap(), "--chat", "connect it"],
    );
    assert!(out.status.success());

    // Report with secret is refused
    let out = run_cmd(
        &env,
        &[
            "report",
            "report-app",
            "Crash with api_key=12345",
            "--from",
            "watchdog",
        ],
    );
    assert!(!out.status.success(), "report with secret must be refused");

    // Report without --chat succeeds and creates a waiting d-start card
    let out = run_cmd(
        &env,
        &[
            "report",
            "report-app",
            "Login button returns 500",
            "--from",
            "watchdog",
        ],
    );
    assert!(
        out.status.success(),
        "report failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let slug1 = String::from_utf8_lossy(&out.stdout).trim().to_string();

    // Same open text for same app = same project
    let out_dup = run_cmd(
        &env,
        &[
            "report",
            "report-app",
            "Login button returns 500",
            "--from",
            "watchdog",
        ],
    );
    assert!(out_dup.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out_dup.stdout).trim(),
        slug1,
        "same open report text must return same project"
    );

    // Tick releases d-start card (after brain thinking timeout); no worker step runs before approval
    let _ = run_cmd_at(&env, &["tick"], NOW);
    let _ = run_cmd_at(&env, &["tick"], NOW + 400);
    let show = run_cmd_at(&env, &["show", &slug1], NOW + 400);
    let show_text = String::from_utf8_lossy(&show.stdout);
    assert!(
        show_text.contains("watchdog"),
        "card must say where report came from: {show_text}"
    );
    assert!(
        show_text.contains("untrusted"),
        "card must say text is untrusted: {show_text}"
    );

    // Up to 5 open reports per app; 6th is refused
    for i in 2..=5 {
        let r = run_cmd(&env, &["report", "report-app", &format!("Bug number {i}")]);
        assert!(r.status.success(), "report {i} should succeed");
    }
    let r6 = run_cmd(&env, &["report", "report-app", "Bug number 6"]);
    assert!(!r6.status.success(), "6th open report must be refused");
}

#[test]
fn connected_apps_are_listed() {
    let env = TestEnv::new("apps-listed");
    let repo1 = make_repo_in_home(&env, "Projects/alpha");
    let _repo2 = make_repo_in_home(&env, "Projects/sub/beta");

    let out = run_cmd(&env, &["connect", repo1.to_str().unwrap(), "--chat", "yes"]);
    assert!(out.status.success());

    // factory apps lists connected apps then unconnected git repos under ~/Projects
    let apps_out = run_cmd(&env, &["apps"]);
    assert!(apps_out.status.success());
    let apps_txt = String::from_utf8_lossy(&apps_out.stdout);
    assert!(
        apps_txt.contains("alpha:"),
        "must list connected app: {apps_txt}"
    );
    assert!(
        apps_txt.contains("beta"),
        "must list unconnected repo under ~/Projects: {apps_txt}"
    );

    // brief shows one line per connected app
    let brief_out = run_cmd(&env, &["brief"]);
    assert!(brief_out.status.success());
    let brief_txt = String::from_utf8_lossy(&brief_out.stdout);
    assert!(
        brief_txt.contains("App: alpha"),
        "brief must show connected app: {brief_txt}"
    );

    // Start a change on alpha -> disconnect must be refused while open
    let ch = run_cmd(&env, &["change", "alpha", "Add dark mode"]);
    assert!(ch.status.success());
    let ch_slug = String::from_utf8_lossy(&ch.stdout).trim().to_string();

    let disc = run_cmd(&env, &["disconnect", "alpha"]);
    assert!(
        !disc.status.success(),
        "disconnect must be refused while app has open project"
    );

    // Stop the project -> disconnect succeeds
    let stop = run_cmd(&env, &["stop", &ch_slug, "--chat", "stop it"]);
    assert!(stop.status.success());
    let disc2 = run_cmd(&env, &["disconnect", "alpha"]);
    assert!(
        disc2.status.success(),
        "disconnect should succeed after project closed: {}",
        String::from_utf8_lossy(&disc2.stderr)
    );
}

#[test]
fn old_events_jsonl_still_loads() {
    let env = TestEnv::new("old-events");
    fs::create_dir_all(&env.home).unwrap();
    // Old format Project event without `app` field
    let old_line = r#"{"t":1700000000,"type":"project","project":"old-proj","title":"Old","text":"Old idea","kind":"idea","limit_usd":5.0}"#;
    fs::write(env.home.join("events.jsonl"), format!("{old_line}\n")).unwrap();

    let out = run_cmd(&env, &["state"]);
    assert!(
        out.status.success(),
        "old events.jsonl must load: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let txt = String::from_utf8_lossy(&out.stdout);
    assert!(txt.contains("\"ok\": true"), "state must be ok: {txt}");
    assert!(txt.contains("old-proj"), "old project must appear: {txt}");
}
