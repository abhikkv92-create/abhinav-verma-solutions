use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::exec;
use crate::store::{Home, ProjectKind, Slug, World, slug_piece};

pub const MAX_SNAPSHOT_BYTES: u64 = 20 * 1024 * 1024;
pub const EXISTING_APP_INSTRUCTION: &str = "This app already exists. Follow its conventions, change as little as possible, keep its tests passing.";
pub const CHECK_OFFLINE_INSTRUCTION: &str = "The check runs with no network and without installed packages. Any test that cannot run in that environment must be reported as not run, never as passed.";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceRecord {
    pub source_sha: String,
    pub seed_sha: String,
    #[serde(default)]
    pub changed_files: Vec<String>,
}

/// Resolve the local git source repo for a project in one place:
/// - project has `app` -> the connected app's folder (re-validated under $HOME)
/// - kind `fix` -> `~/Projects/factory/<root slug>` (follow `of` up to the first project)
/// - otherwise None
pub fn resolve_project_source(world: &World, slug: &Slug) -> Option<PathBuf> {
    let proj = world.projects.get(slug)?;
    if let Some(app_name) = &proj.app {
        let raw_path = world.apps.get(app_name)?;
        return validate_path_under_home(Path::new(raw_path)).ok();
    }
    if proj.kind == ProjectKind::Fix {
        let mut cur = slug;
        let mut seen = BTreeSet::new();
        while let Some(p) = world.projects.get(cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            if let Some(parent) = &p.of {
                cur = parent;
            } else {
                break;
            }
        }
        let home_dir = std::env::var("HOME").ok()?;
        let candidate = PathBuf::from(home_dir)
            .join("Projects")
            .join("factory")
            .join(cur.as_str());
        if candidate.join(".git").exists() {
            return validate_path_under_home(&candidate).ok();
        }
    }
    None
}

pub fn is_factory_product_source(source: &Path) -> bool {
    let Ok(home_dir) = std::env::var("HOME") else {
        return false;
    };
    let factory_root = PathBuf::from(home_dir).join("Projects").join("factory");
    let canon_root = fs::canonicalize(&factory_root).unwrap_or(factory_root);
    let canon_src = fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    canon_src.starts_with(&canon_root)
}

pub fn validate_path_under_home(path: &Path) -> Result<PathBuf, String> {
    let home_dir = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    let canon_home =
        fs::canonicalize(&home_dir).map_err(|e| format!("cannot resolve HOME: {e}"))?;
    let canon_path =
        fs::canonicalize(path).map_err(|_| format!("Folder does not exist: {}", path.display()))?;
    if !canon_path.starts_with(&canon_home) {
        return Err("Folder must be inside your home directory.".to_string());
    }
    Ok(canon_path)
}

pub fn validate_connect_folder(home: &Home, folder: &Path) -> Result<PathBuf, String> {
    let canon = validate_path_under_home(folder)?;
    if !canon.is_dir() {
        return Err("Path is not a folder.".to_string());
    }
    let factory_root = fs::canonicalize(home.root()).unwrap_or_else(|_| home.root().to_path_buf());
    if canon == factory_root || canon.starts_with(&factory_root) {
        return Err("Cannot connect the Factory data folder.".to_string());
    }
    let head = git_head_sha(&canon)?;
    if head.is_empty() {
        return Err("Folder must be a git repository with at least one commit.".to_string());
    }
    Ok(canon)
}

pub fn default_app_name(folder: &Path) -> Result<Slug, String> {
    let base = folder
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Cannot determine folder name.".to_string())?;
    Slug::parse(&slug_piece(base, 48))
}

pub fn git_head_sha(repo: &Path) -> Result<String, String> {
    let repo_s = repo.to_string_lossy().to_string();
    let out = exec::run(
        "git",
        &[
            "-C",
            &repo_s,
            "-c",
            "core.hooksPath=/dev/null",
            "rev-parse",
            "--verify",
            "HEAD",
        ],
        None,
        Duration::from_secs(15),
        4096,
    )?;
    if out.timed_out || out.code != 0 {
        return Err("Folder must be a git repository with at least one commit.".to_string());
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Folder must be a git repository with at least one commit.".to_string());
    }
    Ok(sha)
}

/// Returns true if a relative path should be left out of snapshots and refused in landing patches.
pub fn is_left_out_path(rel_path: &str) -> bool {
    let p = Path::new(rel_path);
    for comp in p.components() {
        if let Component::Normal(os) = comp {
            let s = os.to_string_lossy();
            if s.eq_ignore_ascii_case(".git") {
                return true;
            }
        }
    }
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if lower.starts_with(".env") || lower.starts_with("id_rsa") || lower.starts_with("id_ed25519") {
        return true;
    }
    if lower.contains(".sqlite") || lower.contains(".tar") {
        return true;
    }
    const EXTS: &[&str] = &[
        ".pem", ".key", ".p12", ".pfx", ".db", ".xlsx", ".xls", ".csv", ".dump", ".bak", ".zip",
        ".apk",
    ];
    EXTS.iter().any(|ext| lower.ends_with(ext))
}

/// Scan file contents for private key blocks or live-looking tokens.
/// Does NOT flag ordinary numbers or generic `token=` assignments in source code.
pub fn content_has_secret(bytes: &[u8]) -> bool {
    // Check UTF-8 / ASCII text lines
    let text = String::from_utf8_lossy(bytes);
    for line in text.lines() {
        if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY") {
            return true;
        }
    }
    // Check live-looking tokens: AKIA..., ghp_..., sk-..., xox...
    let b = text.as_bytes();
    let len = b.len();
    let mut i = 0;
    while i < len {
        if b[i..].starts_with(b"AKIA") && i + 20 <= len {
            let tail = &b[i + 4..i + 20];
            if tail
                .iter()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            {
                return true;
            }
        } else if b[i..].starts_with(b"ghp_") && i + 24 <= len {
            let tail = &b[i + 4..i + 24];
            if tail.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                return true;
            }
        } else if b[i..].starts_with(b"sk-") && i + 23 <= len {
            let tail = &b[i + 3..i + 23];
            if tail
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
            {
                return true;
            }
        } else if (b[i..].starts_with(b"xoxb-")
            || b[i..].starts_with(b"xoxp-")
            || b[i..].starts_with(b"xoxa-")
            || b[i..].starts_with(b"xoxr-")
            || b[i..].starts_with(b"xoxs-"))
            && i + 15 <= len
        {
            let tail = &b[i + 5..i + 15];
            if tail.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-') {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// List committed file paths at `sha` in `repo`, separating out submodules (mode 160000).
pub fn list_committed_entries(
    repo: &Path,
    sha: &str,
) -> Result<(Vec<String>, Vec<String>), String> {
    let repo_s = repo.to_string_lossy().to_string();
    let out = exec::run(
        "git",
        &[
            "-C",
            &repo_s,
            "-c",
            "core.hooksPath=/dev/null",
            "ls-tree",
            "-r",
            "-z",
            sha,
        ],
        None,
        Duration::from_secs(30),
        4 * 1024 * 1024,
    )?;
    if out.timed_out || out.code != 0 {
        return Err("Failed to list files in repository HEAD.".to_string());
    }
    let mut files = Vec::new();
    let mut submodules = Vec::new();
    for chunk in out.stdout.split(|&b| b == 0) {
        if chunk.is_empty() {
            continue;
        }
        let s = String::from_utf8_lossy(chunk);
        // Format: "<mode> <type> <object>\t<path>"
        let Some((meta, path)) = s.split_once('\t') else {
            continue;
        };
        let mode = meta.split_whitespace().next().unwrap_or("");
        if mode == "160000" {
            submodules.push(path.to_string());
        } else {
            files.push(path.to_string());
        }
    }
    Ok((files, submodules))
}

/// List committed non-submodule file paths at `sha` in `repo`.
pub fn list_committed_files(repo: &Path, sha: &str) -> Result<Vec<String>, String> {
    let (files, _) = list_committed_entries(repo, sha)?;
    Ok(files)
}

/// Read a single committed blob from `repo` at `sha:rel_path`.
fn read_committed_blob(repo: &Path, sha: &str, rel_path: &str) -> Result<Vec<u8>, String> {
    let repo_s = repo.to_string_lossy().to_string();
    let spec = format!("{sha}:{rel_path}");
    let out = exec::run(
        "git",
        &[
            "-C",
            &repo_s,
            "-c",
            "core.hooksPath=/dev/null",
            "cat-file",
            "blob",
            &spec,
        ],
        None,
        Duration::from_secs(15),
        MAX_SNAPSHOT_BYTES as usize,
    )?;
    if out.timed_out || out.code != 0 {
        return Err(format!("Failed to read {rel_path} from HEAD."));
    }
    Ok(out.stdout)
}

/// Scan all non-left-out committed files at HEAD for secrets.
/// Refuses with a message naming the file (never printing the value).
pub fn scan_repo_for_secrets(repo: &Path, sha: &str) -> Result<Vec<String>, String> {
    let all_files = list_committed_files(repo, sha)?;
    let mut kept = Vec::new();
    for rel in all_files {
        if is_left_out_path(&rel) {
            continue;
        }
        let bytes = read_committed_blob(repo, sha, &rel)?;
        if content_has_secret(&bytes) {
            return Err(format!(
                "Refused: secret or private key found in {rel}. Remove it from git history or exclude it before connecting."
            ));
        }
        kept.push(rel);
    }
    Ok(kept)
}

fn unique_tmp_dir(prefix: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("{prefix}-{pid}-{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create temp dir: {e}"))?;
    Ok(dir)
}

/// Build a compressed tar.gz snapshot of `repo` at `sha`, leaving out secret/data files
/// and refusing if any remaining file contains a secret or if the archive exceeds 20 MB.
pub fn build_snapshot_tar_gz(repo: &Path, sha: &str) -> Result<Vec<u8>, String> {
    let kept = scan_repo_for_secrets(repo, sha)?;
    let tmp = unique_tmp_dir("factory-snap")?;
    let stage = tmp.join("tree");
    fs::create_dir_all(&stage).map_err(|e| format!("failed to create stage dir: {e}"))?;

    let build_res = (|| -> Result<Vec<u8>, String> {
        for rel in &kept {
            let bytes = read_committed_blob(repo, sha, rel)?;
            let dest = stage.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create dir for {rel}: {e}"))?;
            }
            fs::write(&dest, &bytes).map_err(|e| format!("failed to write {rel}: {e}"))?;
        }
        let archive = tmp.join("snapshot.tar.gz");
        let archive_s = archive.to_string_lossy().to_string();
        let stage_s = stage.to_string_lossy().to_string();
        let out = exec::run(
            "tar",
            &["-czf", &archive_s, "-C", &stage_s, "."],
            None,
            Duration::from_secs(60),
            64 * 1024,
        )?;
        if out.timed_out || out.code != 0 {
            return Err(format!(
                "Failed to package snapshot: {}",
                out.stderr_str().trim()
            ));
        }
        let meta = fs::metadata(&archive).map_err(|e| format!("failed to stat snapshot: {e}"))?;
        if meta.len() > MAX_SNAPSHOT_BYTES {
            return Err(format!(
                "Snapshot is too large ({:.1} MB compressed; limit is 20 MB).",
                meta.len() as f64 / (1024.0 * 1024.0)
            ));
        }
        fs::read(&archive).map_err(|e| format!("failed to read snapshot: {e}"))
    })();

    let _ = fs::remove_dir_all(&tmp);
    build_res
}

/// Build a short non-AI digest of an existing app at `sha`.
pub fn build_app_digest(repo: &Path, sha: &str) -> Result<String, String> {
    let all_files = list_committed_files(repo, sha)?;
    let kept: Vec<String> = all_files
        .into_iter()
        .filter(|p| !is_left_out_path(p))
        .collect();

    let mut out = String::new();
    out.push_str("## Files (up to 200)\n");
    for f in kept.iter().take(200) {
        out.push_str("- ");
        out.push_str(f);
        out.push('\n');
    }
    if kept.len() > 200 {
        out.push_str(&format!("... and {} more files\n", kept.len() - 200));
    }

    // README head
    let readme_name = kept.iter().find(|f| {
        let lower = f.to_ascii_lowercase();
        lower == "readme.md" || lower == "readme.txt" || lower == "readme"
    });
    if let Some(rm) = readme_name
        && let Ok(bytes) = read_committed_blob(repo, sha, rm)
    {
        let text = String::from_utf8_lossy(&bytes);
        let head: String = text.lines().take(30).collect::<Vec<_>>().join("\n");
        let head: String = head.chars().take(1500).collect();
        if !head.trim().is_empty() {
            out.push_str("\n## README head\n");
            out.push_str(&head);
            out.push('\n');
        }
    }

    // Manifest files and implied test commands
    const MANIFESTS: &[(&str, &str)] = &[
        ("package.json", "npm test"),
        ("composer.json", "composer test / vendor/bin/phpunit"),
        ("Cargo.toml", "cargo test"),
        ("pyproject.toml", "pytest"),
        ("requirements.txt", "pytest"),
        ("go.mod", "go test ./..."),
        ("pom.xml", "mvn test"),
        ("build.gradle", "./gradlew test"),
        ("Makefile", "make test"),
    ];
    let mut found_manifests = Vec::new();
    for (manifest, cmd) in MANIFESTS {
        if kept.iter().any(|f| f == manifest) {
            found_manifests.push(format!("- {manifest} (implied test command: `{cmd}`)"));
        }
    }
    if !found_manifests.is_empty() {
        out.push_str("\n## Manifests & test commands\n");
        for m in found_manifests {
            out.push_str(&m);
            out.push('\n');
        }
    }

    Ok(out)
}

/// Parse touched file paths from a unified git diff.
pub fn patch_touched_paths(patch: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(patch);
    let mut paths = BTreeSet::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // diff --git a/foo b/bar
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 2 {
                if let Some(a) = parts[0].strip_prefix("a/") {
                    paths.insert(a.to_string());
                }
                if let Some(b) = parts[1].strip_prefix("b/") {
                    paths.insert(b.to_string());
                }
            }
        } else if let Some(p) = line.strip_prefix("+++ b/") {
            paths.insert(p.to_string());
        } else if let Some(p) = line.strip_prefix("--- a/") {
            paths.insert(p.to_string());
        } else if let Some(p) = line.strip_prefix("rename from ") {
            paths.insert(p.to_string());
        } else if let Some(p) = line.strip_prefix("rename to ") {
            paths.insert(p.to_string());
        }
    }
    paths.into_iter().collect()
}

/// Apply a binary patch to a temporary worktree of `source_repo` at `source_sha`,
/// commit it, and update `refs/heads/factory/<slug>`.
/// Never touches the checked-out branch, HEAD, index, or working files; never runs hooks.
/// Returns the list of changed files.
pub fn land_patch_to_branch(
    source_repo: &Path,
    source_sha: &str,
    slug: &Slug,
    patch: &[u8],
    is_factory_fix: bool,
) -> Result<Vec<String>, String> {
    let touched = patch_touched_paths(patch);
    for p in &touched {
        if is_left_out_path(p) {
            return Err(format!(
                "Refused to land patch: touches protected or excluded path {p}."
            ));
        }
    }

    let repo_s = source_repo.to_string_lossy().to_string();
    let tmp = unique_tmp_dir("factory-land")?;
    let wt_dir = tmp.join("wt");
    let wt_s = wt_dir.to_string_lossy().to_string();
    let patch_file = tmp.join("change.patch");
    fs::write(&patch_file, patch).map_err(|e| format!("failed to write patch: {e}"))?;
    let patch_s = patch_file.to_string_lossy().to_string();

    let safe = [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.symlinks=false",
    ];

    let res = (|| -> Result<String, String> {
        let mut args = vec!["-C", &repo_s];
        args.extend(safe);
        args.extend(["worktree", "add", "--detach", &wt_s, source_sha]);
        let out = exec::run("git", &args, None, Duration::from_secs(60), 64 * 1024)?;
        if out.timed_out || out.code != 0 {
            return Err(format!(
                "Failed to create temporary worktree: {}",
                out.stderr_str().trim()
            ));
        }

        if !patch.is_empty() {
            let mut apply_args = vec!["-C", &wt_s];
            apply_args.extend(safe);
            apply_args.extend(["apply", "--index", "--binary", &patch_s]);
            let out = exec::run("git", &apply_args, None, Duration::from_secs(60), 64 * 1024)?;
            if out.timed_out || out.code != 0 {
                return Err(format!(
                    "Failed to apply patch in worktree: {}",
                    out.stderr_str().trim()
                ));
            }
            // Check the staged index after apply, before commit: refuse symlinks (120000),
            // gitlinks (160000), and any left-out/protected paths.
            let mut diff_args = vec!["-C", &wt_s];
            diff_args.extend(safe);
            diff_args.extend(["diff", "--cached", "--raw", "-z"]);
            let diff_out = exec::run(
                "git",
                &diff_args,
                None,
                Duration::from_secs(30),
                4 * 1024 * 1024,
            )?;
            if diff_out.timed_out || diff_out.code != 0 {
                return Err("Failed to inspect staged index after patch apply.".to_string());
            }
            let mut parts = diff_out.stdout.split(|&b| b == 0).peekable();
            while let Some(meta_bytes) = parts.next() {
                if meta_bytes.is_empty() {
                    continue;
                }
                let meta = String::from_utf8_lossy(meta_bytes);
                // Format: ":<old_mode> <new_mode> <old_sha> <new_sha> <status>"
                let fields: Vec<&str> = meta.trim_start_matches(':').split_whitespace().collect();
                let new_mode = fields.get(1).copied().unwrap_or("");
                let status = fields.get(4).copied().unwrap_or("");
                let path1 = parts
                    .next()
                    .map(|b| String::from_utf8_lossy(b).to_string())
                    .unwrap_or_default();
                let path2 = if status.starts_with('R') || status.starts_with('C') {
                    parts.next().map(|b| String::from_utf8_lossy(b).to_string())
                } else {
                    None
                };
                let target_path = path2.as_deref().unwrap_or(&path1);
                if new_mode == "120000" {
                    return Err(format!(
                        "Refused to land patch: adds or changes symlink {target_path}."
                    ));
                }
                if new_mode == "160000" {
                    return Err(format!(
                        "Refused to land patch: adds or changes gitlink {target_path}."
                    ));
                }
                if is_left_out_path(&path1) || path2.as_deref().is_some_and(is_left_out_path) {
                    return Err(format!(
                        "Refused to land patch: touches protected or excluded path {target_path}."
                    ));
                }
            }
        }

        let commit_msg = format!("factory: {slug}");
        let mut commit_args = vec!["-C", &wt_s];
        commit_args.extend(safe);
        commit_args.extend([
            "-c",
            "user.name=Factory",
            "-c",
            "user.email=factory@local",
            "commit",
            "--allow-empty",
            "-m",
            &commit_msg,
        ]);
        let out = exec::run(
            "git",
            &commit_args,
            None,
            Duration::from_secs(60),
            64 * 1024,
        )?;
        if out.timed_out || out.code != 0 {
            return Err(format!(
                "Failed to commit landed change: {}",
                out.stderr_str().trim()
            ));
        }

        let new_sha = git_head_sha(&wt_dir)?;
        let ref_name = format!("refs/heads/factory/{slug}");
        let mut ref_args = vec!["-C", &repo_s];
        ref_args.extend(safe);
        ref_args.extend(["update-ref", &ref_name, &new_sha]);
        let out = exec::run("git", &ref_args, None, Duration::from_secs(30), 64 * 1024)?;
        if out.timed_out || out.code != 0 {
            return Err(format!(
                "Failed to update branch factory/{slug}: {}",
                out.stderr_str().trim()
            ));
        }
        Ok(new_sha)
    })();

    // Always remove the temporary worktree
    let mut rm_args = vec!["-C", &repo_s];
    rm_args.extend(safe);
    rm_args.extend(["worktree", "remove", "--force", &wt_s]);
    let _ = exec::run("git", &rm_args, None, Duration::from_secs(30), 64 * 1024);
    let _ = fs::remove_dir_all(&tmp);

    let new_sha = res?;

    // Exception: for a fix of a Factory-made product (source under ~/Projects/factory/),
    // also fast-forward its main if its tree is clean.
    if is_factory_fix && is_factory_product_source(source_repo) {
        let mut st_args = vec!["-C", &repo_s];
        st_args.extend(safe);
        st_args.extend(["status", "--porcelain"]);
        let st_out = exec::run("git", &st_args, None, Duration::from_secs(15), 64 * 1024)?;
        let mut br_args = vec!["-C", &repo_s];
        br_args.extend(safe);
        br_args.extend(["rev-parse", "--abbrev-ref", "HEAD"]);
        let br_out = exec::run("git", &br_args, None, Duration::from_secs(15), 4096)?;
        if !st_out.timed_out
            && st_out.code == 0
            && String::from_utf8_lossy(&st_out.stdout).trim().is_empty()
            && !br_out.timed_out
            && br_out.code == 0
            && String::from_utf8_lossy(&br_out.stdout).trim() == "main"
        {
            let mut ff_args = vec!["-C", &repo_s];
            ff_args.extend(safe);
            ff_args.extend(["merge", "--ff-only", &new_sha]);
            let _ = exec::run("git", &ff_args, None, Duration::from_secs(30), 64 * 1024);
        }
    }

    Ok(touched)
}

/// Find git repos under ~/Projects (depth <= 3) that are not yet connected.
pub fn discover_unconnected_repos(world: &World) -> Vec<PathBuf> {
    let Ok(home_dir) = std::env::var("HOME") else {
        return Vec::new();
    };
    let projects_dir = PathBuf::from(home_dir).join("Projects");
    if !projects_dir.is_dir() {
        return Vec::new();
    }
    let connected: BTreeSet<PathBuf> = world
        .apps
        .values()
        .filter_map(|p| fs::canonicalize(p).ok())
        .collect();
    let mut found = Vec::new();
    walk_git_repos(&projects_dir, 0, 3, &connected, &mut found);
    found.sort();
    found
}

fn walk_git_repos(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    connected: &BTreeSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    if depth > max_depth {
        return;
    }
    if depth > 0 && dir.join(".git").exists() {
        if let Ok(canon) = fs::canonicalize(dir)
            && !connected.contains(&canon)
        {
            out.push(canon);
        }
        return;
    }
    if depth == max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with('.')
        {
            continue;
        }
        walk_git_repos(&path, depth + 1, max_depth, connected, out);
    }
}

pub fn read_source_record(home: &Home, slug: &Slug) -> Option<SourceRecord> {
    let path = home.project_dir(slug).join("source.json");
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_source_record(home: &Home, slug: &Slug, rec: &SourceRecord) -> Result<(), String> {
    let dir = home.project_dir(slug);
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create project dir: {e}"))?;
    let path = dir.join("source.json");
    let json = serde_json::to_string_pretty(rec).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("failed to write source.json: {e}"))
}
