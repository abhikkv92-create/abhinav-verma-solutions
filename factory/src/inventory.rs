use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::exec;
use crate::store::{Choice, Home, World, now, sha256_hex};

const MAX_SCANS_PER_DAY: usize = 60;
const MAX_SCAN_DURATION_SECS: u64 = 8 * 60;
const MAX_REVIEWS_PER_WEEK: usize = 3;
const MAX_REVIEW_BYTES: usize = 60 * 1024;
const BRIEF_SCAN_REVIEW: &str = include_str!("briefs/scan-review.md");

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BoxInfo {
    pub id: String,
    pub label: String,
    pub host: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VcUpdates {
    pub updatable: u64,
    pub behind: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Inventory {
    pub at: i64,
    pub skills: BTreeMap<String, String>,
    pub bin_scripts: Vec<String>,
    pub services: Vec<String>,
    pub timers: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub listening_ports: Vec<String>,
    pub ssh_keys: Vec<String>,
    pub env_names: Vec<String>,
    #[serde(default)]
    pub boxes: Vec<BoxInfo>,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub vc_updates: Option<VcUpdates>,
    pub diff_new: Vec<String>,
    pub diff_gone: Vec<String>,
    pub diff_changed: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanIssue {
    pub severity: String,
    pub finding: String,
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanReport {
    pub execution_successful: bool,
    pub is_complete: bool,
    pub version: String,
    pub issues: Vec<ScanIssue>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkillScanRecord {
    pub name: String,
    pub hash: String,
    pub version: String,
    pub result: String, // "clean" | "findings" | "error"
    #[serde(default)]
    pub issues: Vec<ScanIssue>,
    pub time: i64,
    #[serde(default = "default_true")]
    pub baseline: bool,
    #[serde(default)]
    pub prev_issues: Vec<ScanIssue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_verdict: Option<String>, // "SAFE" | "BLOCK" | "not reviewed"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_hash: Option<String>,
    #[serde(default)]
    pub review_usd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_hash: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScansStore {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_skills: Option<Vec<String>>,
    pub skills: BTreeMap<String, SkillScanRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownFinding {
    pub skill: String,
    pub hash: String,
    pub line: String,
}

#[derive(Clone, Debug, Default)]
pub struct WeeklySafetySummary {
    pub findings: Vec<ShownFinding>,
    pub baseline_hint_count: usize,
    pub not_reviewed: Vec<String>,
    pub not_checked: Vec<String>,
    pub scanner_update: Option<String>,
    pub scanner_version: Option<String>,
    pub cloudflare_line: String,
    pub cloudflare_warn: bool,
    pub review_cost_usd: f64,
    pub updates_line: String,
}

fn user_home() -> Result<PathBuf, String> {
    std::env::var("HOME")
        .map(PathBuf::from)
        .map_err(|_| "HOME is not set".to_string())
}

/// Read a SkillSpector JSON report file (measured on 2.11.1).
/// Used by both daily inventory scans and `words.rs`.
pub fn read_scan(path: &Path) -> Result<ScanReport, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("failed to read scan file: {e}"))?;
    let val: Value =
        serde_json::from_str(&text).map_err(|e| format!("invalid scan report JSON: {e}"))?;
    let execution_successful = val
        .get("execution_successful")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| "scan report missing execution_successful".to_string())?;
    let is_complete = val
        .pointer("/analysis_completeness/is_complete")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| "scan report missing is_complete".to_string())?;
    let version = val
        .pointer("/metadata/skillspector_version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut issues = Vec::new();
    let arr = val
        .get("issues")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "scan report missing issues".to_string())?;
    for item in arr {
        let severity = item
            .get("severity")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_uppercase();
        let finding = item
            .get("finding")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let file = item
            .pointer("/location/file")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if !severity.is_empty() || !finding.is_empty() {
            issues.push(ScanIssue {
                severity,
                finding,
                file,
            });
        }
    }
    Ok(ScanReport {
        execution_successful,
        is_complete,
        version,
        issues,
    })
}

fn is_ignored_dir_name(name: &str) -> bool {
    matches!(name, "__pycache__" | ".git" | "node_modules")
}

/// Hash a skill directory, ignoring `__pycache__`, `.git`, `node_modules`, and any nested inner skills.
fn hash_skill_dir(dir: &Path) -> String {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name();
                let name_str = name.to_string_lossy();
                if let Ok(m) = fs::symlink_metadata(&p) {
                    if m.file_type().is_symlink() {
                        continue;
                    }
                    if m.is_dir() {
                        if is_ignored_dir_name(&name_str) {
                            continue;
                        }
                        // Item 5: leave inner skills out of the outer skill's hash.
                        if p.join("SKILL.md").is_file() {
                            continue;
                        }
                        stack.push(p);
                    } else {
                        files.push(p);
                    }
                }
            }
        }
    }
    files.sort();
    let mut buf = Vec::new();
    for f in files {
        if let Ok(rel) = f.strip_prefix(dir) {
            buf.extend_from_slice(rel.to_string_lossy().as_bytes());
            buf.push(0);
            if let Ok(bytes) = fs::read(&f) {
                buf.extend_from_slice(&bytes);
            }
            buf.push(0);
        }
    }
    sha256_hex(&buf)
}

/// Collect skills from `~/.hermes/skills`.
/// Item 4: follows first-level symlinks whose target is a directory inside `home_dir`,
/// guarding against loops and never listing the same canonical target twice.
fn collect_skills_tree(
    home_dir: &Path,
    skills_root: &Path,
) -> Option<(BTreeMap<String, String>, BTreeMap<String, PathBuf>)> {
    if !skills_root.is_dir() {
        return None;
    }
    let home_canon = fs::canonicalize(home_dir).ok()?;
    let mut hashes = BTreeMap::new();
    let mut paths = BTreeMap::new();
    let mut seen_targets: HashSet<PathBuf> = HashSet::new();
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();

    // First level: allow symlinks pointing to directories inside home_dir.
    let rd = fs::read_dir(skills_root).ok()?;
    let mut first_level: Vec<(String, PathBuf)> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if is_ignored_dir_name(&name) {
            continue;
        }
        let Ok(m) = fs::symlink_metadata(&p) else {
            continue;
        };
        if m.file_type().is_symlink() {
            if let Ok(target) = fs::canonicalize(&p)
                && target.is_dir()
                && target.starts_with(&home_canon)
            {
                first_level.push((name, target));
            }
        } else if m.is_dir()
            && let Ok(canon) = fs::canonicalize(&p)
        {
            first_level.push((name, canon));
        }
    }
    first_level.sort_by(|a, b| a.0.cmp(&b.0));

    let mut stack: Vec<(String, PathBuf)> = first_level;
    while let Some((rel_name, dir_canon)) = stack.pop() {
        if !visited_dirs.insert(dir_canon.clone()) {
            continue;
        }
        if dir_canon.join("SKILL.md").is_file() && seen_targets.insert(dir_canon.clone()) {
            hashes.insert(rel_name.clone(), hash_skill_dir(&dir_canon));
            paths.insert(rel_name.clone(), dir_canon.clone());
        }
        if let Ok(rd) = fs::read_dir(&dir_canon) {
            for e in rd.flatten() {
                let p = e.path();
                let child_name = e.file_name().to_string_lossy().to_string();
                if is_ignored_dir_name(&child_name) {
                    continue;
                }
                if let Ok(m) = fs::symlink_metadata(&p)
                    && !m.file_type().is_symlink()
                    && m.is_dir()
                    && let Ok(child_canon) = fs::canonicalize(&p)
                {
                    stack.push((format!("{rel_name}/{child_name}"), child_canon));
                }
            }
        }
    }
    Some((hashes, paths))
}

/// Extract MCP server names from `~/.hermes/config.yaml` (names only, never values).
fn collect_mcp_names(config_path: &Path) -> Option<Vec<String>> {
    let text = fs::read_to_string(config_path).ok()?;
    let mut in_mcp = false;
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            in_mcp = trimmed.starts_with("mcp_servers:");
            continue;
        }
        if in_mcp {
            let indent = line.len() - line.trim_start().len();
            if indent == 2
                && let Some((k, _)) = trimmed.split_once(':')
            {
                let k = k.trim();
                if !k.is_empty() {
                    names.push(k.to_string());
                }
            }
        }
    }
    names.sort();
    names.dedup();
    Some(names)
}

/// Extract variable names from `~/.hermes/.env` (names only, NEVER values!).
fn collect_env_names(env_path: &Path) -> Option<Vec<String>> {
    let text = fs::read_to_string(env_path).ok()?;
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cleaned = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        if let Some((k, _)) = cleaned.split_once('=') {
            let k = k.trim();
            if !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                names.push(k.to_string());
            }
        }
    }
    names.sort();
    names.dedup();
    Some(names)
}

/// Item 9: list each SSH key once, without `.pub`, covering keys with a `.pub` partner or `id_*`.
fn collect_ssh_keys(ssh_dir: &Path) -> Option<Vec<String>> {
    let rd = fs::read_dir(ssh_dir).ok()?;
    let mut all_names: HashSet<String> = HashSet::new();
    for e in rd.flatten() {
        all_names.insert(e.file_name().to_string_lossy().to_string());
    }
    let mut keys: BTreeSet<String> = BTreeSet::new();
    for n in &all_names {
        if let Some(stem) = n.strip_suffix(".pub") {
            if !stem.is_empty() {
                keys.insert(stem.to_string());
            }
        } else if n.starts_with("id_") || all_names.contains(&format!("{n}.pub")) {
            keys.insert(n.clone());
        }
    }
    Some(keys.into_iter().collect())
}

/// Item 8: skip noisy transient services.
fn parse_unit_names(stdout: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in stdout.lines() {
        if let Some(unit) = line.split_whitespace().next()
            && !unit.is_empty()
            && !unit.starts_with("dbus-")
            && !unit.starts_with("app-")
            && !unit.starts_with("run-")
            && !unit.starts_with("factory-step-")
            && !unit.starts_with("factory-thought-")
        {
            names.push(unit.to_string());
        }
    }
    names.sort();
    names.dedup();
    names
}

fn parse_timer_names(stdout: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in stdout.lines() {
        for tok in line.split_whitespace() {
            if tok.ends_with(".timer") {
                names.push(tok.to_string());
                break;
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

fn parse_listening_ports(stdout: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let local = parts[3];
        let port = local.rsplit(':').next().unwrap_or("");
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let prog = line
            .split("users:((\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or("");
        let entry = if prog.is_empty() {
            port.to_string()
        } else {
            format!("{port} {prog}")
        };
        out.push(entry);
    }
    out.sort();
    out.dedup();
    out
}

fn is_ephemeral_port_entry(entry: &str) -> bool {
    entry
        .split_whitespace()
        .next()
        .and_then(|p| p.parse::<u16>().ok())
        .is_some_and(|n| n >= 32768)
}

/// Item 1: real Status Panel shape: `"boxes": {"100": {"label":..., "host":...}, ...}` (object keyed by id).
/// `nodes` = distinct `host` values. Wrong or empty shape -> None ("servers: could not check").
fn parse_status_panel(raw: &[u8]) -> Option<(Vec<BoxInfo>, Vec<String>, Option<VcUpdates>)> {
    let val: Value = serde_json::from_slice(raw).ok()?;
    let boxes_obj = val.get("boxes")?.as_object()?;
    if boxes_obj.is_empty() {
        return None;
    }
    let mut boxes = Vec::new();
    let mut hosts: BTreeSet<String> = BTreeSet::new();
    for (id, b) in boxes_obj {
        let Some(obj) = b.as_object() else {
            continue;
        };
        let label = obj
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let host = obj
            .get("host")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !host.is_empty() {
            hosts.insert(host.clone());
        }
        boxes.push(BoxInfo {
            id: id.clone(),
            label,
            host,
        });
    }
    if boxes.is_empty() {
        return None;
    }
    boxes.sort();
    let nodes: Vec<String> = hosts.into_iter().collect();

    let updates = val.get("ext").and_then(|ext| {
        let obj = ext.as_object()?;
        Some(VcUpdates {
            updatable: obj.get("updatable").and_then(|v| v.as_u64()).unwrap_or(0),
            behind: obj.get("behind").and_then(|v| v.as_u64()).unwrap_or(0),
        })
    });

    Some((boxes, nodes, updates))
}

fn diff_vec(
    kind: &str,
    old: &[String],
    new: &[String],
    diff_new: &mut Vec<String>,
    diff_gone: &mut Vec<String>,
) {
    let old_set: BTreeSet<&String> = old.iter().collect();
    let new_set: BTreeSet<&String> = new.iter().collect();
    for item in &new_set {
        if !old_set.contains(item) {
            diff_new.push(format!("{kind} {item}"));
        }
    }
    for item in &old_set {
        if !new_set.contains(item) {
            diff_gone.push(format!("{kind} {item}"));
        }
    }
}

fn save_scans_store(home: &Home, store: &ScansStore) -> Result<(), String> {
    let path = home.root().join("scans.json");
    let tmp = home.root().join("scans.json.tmp");
    let data = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

/// Item 3: Daily scans inside `run_inventory` — up to 60/day, stop starting after 8 min,
/// save `scans.json` after every scan, new/changed first then never-scanned by name.
fn run_daily_scans(home: &Home, inv: &Inventory, skill_paths: &BTreeMap<String, PathBuf>, ts: i64) {
    let scans_path = home.root().join("scans.json");
    let mut store: ScansStore = fs::read_to_string(&scans_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    // Item 1: record baseline skill names on the very first inventory day.
    if store.baseline_skills.is_none() {
        store.baseline_skills = Some(inv.skills.keys().cloned().collect());
        let _ = save_scans_store(home, &store);
    }

    // Order: priority 0 = changed (existing record with different hash), priority 1 = never scanned, by name.
    let mut queue: Vec<(u8, String, String)> = Vec::new();
    for (name, hash) in &inv.skills {
        match store.skills.get(name) {
            Some(rec) if rec.hash == *hash && rec.result != "error" => {}
            Some(_) => queue.push((0, name.clone(), hash.clone())),
            None => queue.push((1, name.clone(), hash.clone())),
        }
    }
    queue.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let started = Instant::now();
    let deadline = Duration::from_secs(MAX_SCAN_DURATION_SECS);
    let scan_tmp_dir = home.root().join("scan_tmp");
    let _ = fs::create_dir_all(&scan_tmp_dir);

    for (idx, (_, name, hash)) in queue.into_iter().take(MAX_SCANS_PER_DAY).enumerate() {
        if started.elapsed() >= deadline {
            break;
        }
        let Some(dir) = skill_paths.get(&name) else {
            continue;
        };
        let dir_str = dir.to_string_lossy().to_string();
        let out_file = scan_tmp_dir.join(format!("scan-{idx}.json"));
        let out_str = out_file.to_string_lossy().to_string();
        let _ = fs::remove_file(&out_file);

        let prev_rec = store.skills.get(&name).cloned();
        let in_baseline_list = store
            .baseline_skills
            .as_ref()
            .is_some_and(|list| list.contains(&name));
        let is_baseline = prev_rec.is_none() && in_baseline_list;
        let prev_issues = prev_rec
            .as_ref()
            .map(|r| r.issues.clone())
            .unwrap_or_default();

        let run_res = exec::run(
            "skillspector",
            &[
                "scan", &dir_str, "--no-llm", "--format", "json", "--output", &out_str,
            ],
            None,
            Duration::from_secs(60),
            64 * 1024,
        );

        let record = match run_res {
            Ok(o) if !o.timed_out && o.code == 0 => match read_scan(&out_file) {
                Ok(rep) if rep.execution_successful => {
                    let severe: Vec<ScanIssue> = rep
                        .issues
                        .into_iter()
                        .filter(|i| i.severity == "HIGH" || i.severity == "CRITICAL")
                        .collect();
                    let result = if severe.is_empty() {
                        "clean".to_string()
                    } else {
                        "findings".to_string()
                    };
                    SkillScanRecord {
                        name: name.clone(),
                        hash,
                        version: rep.version,
                        result,
                        issues: severe,
                        time: ts,
                        baseline: is_baseline,
                        prev_issues,
                        review_verdict: None,
                        review_hash: None,
                        review_usd: 0.0,
                        approved_hash: None,
                    }
                }
                _ => SkillScanRecord {
                    name: name.clone(),
                    hash,
                    version: String::new(),
                    result: "error".to_string(),
                    issues: Vec::new(),
                    time: ts,
                    baseline: is_baseline,
                    prev_issues,
                    review_verdict: None,
                    review_hash: None,
                    review_usd: 0.0,
                    approved_hash: None,
                },
            },
            _ => SkillScanRecord {
                name: name.clone(),
                hash,
                version: String::new(),
                result: "error".to_string(),
                issues: Vec::new(),
                time: ts,
                baseline: is_baseline,
                prev_issues,
                review_verdict: None,
                review_hash: None,
                review_usd: 0.0,
                approved_hash: None,
            },
        };
        let _ = fs::remove_file(&out_file);
        store.skills.insert(name, record);
        let _ = save_scans_store(home, &store);
    }
}

/// Daily live inventory + daily safety scans (design sections 11 & 14 / S4d-S4e).
pub fn run_inventory(home: &Home) -> Result<Inventory, String> {
    run_inventory_inner(home, true)
}

/// Inventory without running daily SkillSpector scans (used by weekly `u-list`).
pub fn run_inventory_no_scans(home: &Home) -> Result<Inventory, String> {
    run_inventory_inner(home, false)
}

fn run_inventory_inner(home: &Home, with_scans: bool) -> Result<Inventory, String> {
    let ts = now();
    let home_dir = user_home()?;
    let prev: Option<Inventory> = fs::read_to_string(home.root().join("inventory.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());

    let mut inv = Inventory {
        at: ts,
        ..Default::default()
    };

    // 1. Skills (following first-level symlinks inside home_dir)
    let mut skill_paths = BTreeMap::new();
    if let Some((skills, paths)) = collect_skills_tree(&home_dir, &home_dir.join(".hermes/skills"))
    {
        inv.skills = skills;
        skill_paths = paths;
    } else {
        if let Some(p) = &prev {
            inv.skills = p.skills.clone();
        }
        inv.notes.push("skills: could not check".to_string());
    }

    // 2. Scripts in ~/.hermes/bin
    if let Ok(rd) = fs::read_dir(home_dir.join(".hermes/bin")) {
        for e in rd.flatten() {
            inv.bin_scripts
                .push(e.file_name().to_string_lossy().to_string());
        }
        inv.bin_scripts.sort();
    } else {
        if let Some(p) = &prev {
            inv.bin_scripts = p.bin_scripts.clone();
        }
        inv.notes.push("scripts: could not check".to_string());
    }

    // 3. MCP servers
    if let Some(mcps) = collect_mcp_names(&home_dir.join(".hermes/config.yaml")) {
        inv.mcp_servers = mcps;
    } else {
        if let Some(p) = &prev {
            inv.mcp_servers = p.mcp_servers.clone();
        }
        inv.notes.push("mcp: could not check".to_string());
    }

    // 4. Env variable names
    if let Some(envs) = collect_env_names(&home_dir.join(".hermes/.env")) {
        inv.env_names = envs;
    } else {
        if let Some(p) = &prev {
            inv.env_names = p.env_names.clone();
        }
        inv.notes.push("env: could not check".to_string());
    }

    // 5. SSH key names (deduplicated, without .pub)
    if let Some(keys) = collect_ssh_keys(&home_dir.join(".ssh")) {
        inv.ssh_keys = keys;
    } else {
        if let Some(p) = &prev {
            inv.ssh_keys = p.ssh_keys.clone();
        }
        inv.notes.push("ssh_keys: could not check".to_string());
    }

    // 6. User services (unit names only, noisy prefixes filtered)
    match exec::run(
        "systemctl",
        &[
            "--user",
            "list-units",
            "--type=service",
            "--all",
            "--no-legend",
            "--plain",
        ],
        None,
        Duration::from_secs(10),
        64 * 1024,
    ) {
        Ok(o) if !o.timed_out && o.code == 0 => {
            inv.services = parse_unit_names(&String::from_utf8_lossy(&o.stdout));
        }
        _ => {
            if let Some(p) = &prev {
                inv.services = p.services.clone();
            }
            inv.notes.push("services: could not check".to_string());
        }
    }

    // 7. User timers (names only)
    match exec::run(
        "systemctl",
        &["--user", "list-timers", "--all", "--no-legend", "--plain"],
        None,
        Duration::from_secs(10),
        64 * 1024,
    ) {
        Ok(o) if !o.timed_out && o.code == 0 => {
            inv.timers = parse_timer_names(&String::from_utf8_lossy(&o.stdout));
        }
        _ => {
            if let Some(p) = &prev {
                inv.timers = p.timers.clone();
            }
            inv.notes.push("timers: could not check".to_string());
        }
    }

    // 8. Listening ports (port and program name only)
    match exec::run("ss", &["-ltnpH"], None, Duration::from_secs(5), 32 * 1024) {
        Ok(o) if !o.timed_out && o.code == 0 => {
            inv.listening_ports = parse_listening_ports(&String::from_utf8_lossy(&o.stdout));
        }
        _ => {
            if let Some(p) = &prev {
                inv.listening_ports = p.listening_ports.clone();
            }
            inv.notes.push("ports: could not check".to_string());
        }
    }

    // 9. Status Panel (object keyed by id, nodes = distinct hosts, ext.updatable/behind)
    match exec::run(
        "curl",
        &["-fsS", "--max-time", "5", "http://127.0.0.1:8901/api/state"],
        None,
        Duration::from_secs(8),
        512 * 1024,
    ) {
        Ok(o) if !o.timed_out && o.code == 0 => {
            if let Some((boxes, nodes, updates)) = parse_status_panel(&o.stdout) {
                inv.boxes = boxes;
                inv.nodes = nodes;
                inv.vc_updates = updates;
            } else {
                if let Some(p) = &prev {
                    inv.boxes = p.boxes.clone();
                    inv.nodes = p.nodes.clone();
                    inv.vc_updates = p.vc_updates.clone();
                }
                inv.notes.push("servers: could not check".to_string());
            }
        }
        _ => {
            if let Some(p) = &prev {
                inv.boxes = p.boxes.clone();
                inv.nodes = p.nodes.clone();
                inv.vc_updates = p.vc_updates.clone();
            }
            inv.notes.push("servers: could not check".to_string());
        }
    }

    // Diff everything against previous inventory (unreadable sources kept prev -> never "gone").
    if let Some(p) = &prev {
        for (k, v) in &inv.skills {
            match p.skills.get(k) {
                None => inv.diff_new.push(format!("skill {k}")),
                Some(old) if old != v => inv.diff_changed.push(format!("skill {k}")),
                _ => {}
            }
        }
        for k in p.skills.keys() {
            if !inv.skills.contains_key(k) {
                inv.diff_gone.push(format!("skill {k}"));
            }
        }
        diff_vec(
            "script",
            &p.bin_scripts,
            &inv.bin_scripts,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
        diff_vec(
            "service",
            &p.services,
            &inv.services,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
        diff_vec(
            "timer",
            &p.timers,
            &inv.timers,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
        diff_vec(
            "mcp",
            &p.mcp_servers,
            &inv.mcp_servers,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
        // Item 8: list ports >= 32768 without diffing them.
        let old_ports: Vec<String> = p
            .listening_ports
            .iter()
            .filter(|e| !is_ephemeral_port_entry(e))
            .cloned()
            .collect();
        let new_ports: Vec<String> = inv
            .listening_ports
            .iter()
            .filter(|e| !is_ephemeral_port_entry(e))
            .cloned()
            .collect();
        diff_vec(
            "port",
            &old_ports,
            &new_ports,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
        diff_vec(
            "ssh_key",
            &p.ssh_keys,
            &inv.ssh_keys,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
        diff_vec(
            "env",
            &p.env_names,
            &inv.env_names,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
        diff_vec(
            "node",
            &p.nodes,
            &inv.nodes,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );

        let old_boxes: Vec<String> = p
            .boxes
            .iter()
            .map(|b| format!("{}:{}:{}", b.id, b.label, b.host))
            .collect();
        let new_boxes: Vec<String> = inv
            .boxes
            .iter()
            .map(|b| format!("{}:{}:{}", b.id, b.label, b.host))
            .collect();
        diff_vec(
            "box",
            &old_boxes,
            &new_boxes,
            &mut inv.diff_new,
            &mut inv.diff_gone,
        );
    }

    home.ensure_dirs()?;
    let path = home.root().join("inventory.json");
    let tmp = home.root().join("inventory.json.tmp");
    let data = serde_json::to_string_pretty(&inv).map_err(|e| e.to_string())?;
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;

    // Run daily safety scans (up to 60/day, 8 min cap, saved one by one).
    if with_scans && !skill_paths.is_empty() {
        run_daily_scans(home, &inv, &skill_paths, ts);
    }

    Ok(inv)
}

fn fetch_latest_skillspector_version() -> Option<String> {
    let out = exec::run(
        "curl",
        &[
            "-fsS",
            "--max-time",
            "5",
            "https://api.github.com/repos/NVIDIA/SkillSpector/releases/latest",
        ],
        None,
        Duration::from_secs(8),
        64 * 1024,
    )
    .ok()?;
    if out.timed_out || out.code != 0 {
        return None;
    }
    let val: Value = serde_json::from_slice(&out.stdout).ok()?;
    let tag = val.get("tag_name")?.as_str()?.trim();
    let ver = tag.strip_prefix('v').unwrap_or(tag);
    if ver.is_empty() {
        None
    } else {
        Some(ver.to_string())
    }
}

fn installed_skillspector_version() -> Option<String> {
    let out = exec::run(
        "skillspector",
        &["--version"],
        None,
        Duration::from_secs(5),
        4096,
    )
    .ok()?;
    if out.timed_out || out.code != 0 {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    for tok in s.split_whitespace() {
        let t = tok.trim_start_matches('v');
        if t.contains('.') && t.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return Some(t.to_string());
        }
    }
    None
}

fn version_is_older(cur: &str, latest: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    parse(cur) < parse(latest)
}

/// Item 7: Cloudflare skill at `~/.hermes/skills/cloudflare/security-audit`.
fn check_cloudflare_skill(skills_root: &Path) -> (String, bool) {
    let cf_dir = skills_root.join("cloudflare").join("security-audit");
    if !cf_dir.is_dir() {
        return ("Cloudflare safety skill: not installed".to_string(), false);
    }
    if let Ok(src) = fs::read_to_string(cf_dir.join(".source"))
        .or_else(|_| fs::read_to_string(cf_dir.join("SOURCE")))
    {
        let mut url = String::new();
        let mut local_sha = String::new();
        for line in src.lines() {
            let t = line.trim();
            if let Some(u) = t.strip_prefix("url:") {
                url = u.trim().to_string();
            } else if let Some(c) = t.strip_prefix("commit:") {
                local_sha = c.trim().to_string();
            }
        }
        if !url.is_empty()
            && !local_sha.is_empty()
            && let Ok(out) = exec::run(
                "curl",
                &["-fsS", "--max-time", "5", &url],
                None,
                Duration::from_secs(8),
                64 * 1024,
            )
            && !out.timed_out
            && out.code == 0
            && let Ok(v) = serde_json::from_slice::<Value>(&out.stdout)
            && let Some(remote_sha) = v.get("sha").and_then(|s| s.as_str())
        {
            if remote_sha == local_sha {
                return ("Cloudflare safety skill: up to date".to_string(), false);
            }
            return (
                "Cloudflare safety skill: update available".to_string(),
                true,
            );
        }
    }
    // No source recorded: find oldest file date.
    let mut oldest: Option<i64> = None;
    let mut stack = vec![cf_dir];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                if let Ok(m) = fs::symlink_metadata(&p) {
                    if m.file_type().is_symlink() {
                        continue;
                    }
                    if m.is_dir() {
                        stack.push(p);
                    } else if let Ok(mod_t) = m.modified()
                        && let Ok(dur) = mod_t.duration_since(UNIX_EPOCH)
                    {
                        let secs = dur.as_secs() as i64;
                        if oldest.is_none_or(|o| secs < o) {
                            oldest = Some(secs);
                        }
                    }
                }
            }
        }
    }
    let date_str = oldest
        .and_then(|s| Local.timestamp_opt(s, 0).single())
        .map(|dt| dt.format("%-d %b").to_string())
        .unwrap_or_else(|| "unknown date".to_string());
    (
        format!("Cloudflare safety skill: installed {date_str}, source not recorded"),
        true,
    )
}

fn looks_like_secret_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("api_key")
        || lower.contains("apikey")
        || lower.contains("secret")
        || lower.contains("password")
        || lower.contains("token=")
        || lower.contains("bearer ")
        || lower.contains("-----begin ")
}

fn collect_skill_files_for_review(dir: &Path) -> String {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if let Ok(m) = fs::symlink_metadata(&p) {
                    if m.file_type().is_symlink() {
                        continue;
                    }
                    if m.is_dir() {
                        if !is_ignored_dir_name(&name) && !p.join("SKILL.md").is_file() {
                            stack.push(p);
                        }
                    } else {
                        files.push(p);
                    }
                }
            }
        }
    }
    files.sort();
    let mut out = String::new();
    for f in files {
        if out.len() >= MAX_REVIEW_BYTES {
            break;
        }
        let Ok(bytes) = fs::read(&f) else {
            continue;
        };
        let rel = f.strip_prefix(dir).unwrap_or(&f).to_string_lossy();
        let header = format!("--- {rel} ---\n");
        if out.len() + header.len() > MAX_REVIEW_BYTES {
            break;
        }
        out.push_str(&header);
        for line in String::from_utf8_lossy(&bytes).lines() {
            if looks_like_secret_line(line) {
                continue;
            }
            if out.len() + line.len() + 1 > MAX_REVIEW_BYTES {
                break;
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    crate::server::sanitize_data_block(&out)
}

fn parse_scan_review_verdict(text: &str) -> Option<&'static str> {
    let mut verdict_count = 0usize;
    let mut last_non_empty = "";
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        last_non_empty = t;
        if t.starts_with("VERDICT:") {
            verdict_count += 1;
        }
    }
    if verdict_count != 1 {
        return None;
    }
    match last_non_empty.strip_prefix("VERDICT:").map(|s| s.trim()) {
        Some("SAFE") => Some("SAFE"),
        Some("BLOCK") => Some("BLOCK"),
        _ => None,
    }
}

fn review_changed_skill_with_hermes(
    home: &Home,
    skill_name: &str,
    skill_dir: &Path,
    new_issues: &[ScanIssue],
) -> (Option<&'static str>, f64) {
    let findings_text: String = new_issues
        .iter()
        .map(|i| format!("- [{}] {} ({})", i.severity, i.finding, i.file))
        .collect::<Vec<_>>()
        .join("\n");
    let files_text = collect_skill_files_for_review(skill_dir);
    let brief = BRIEF_SCAN_REVIEW
        .replace("{{SKILL}}", skill_name)
        .replace(
            "{{FINDINGS}}",
            &crate::server::sanitize_data_block(&findings_text),
        )
        .replace("{{FILES}}", &files_text);

    let tmp_dir = home.root().join("scan_tmp");
    let _ = fs::create_dir_all(&tmp_dir);
    let brief_path = tmp_dir.join("scan-review-brief.txt");
    if fs::write(&brief_path, brief).is_err() {
        return (None, 0.0);
    }

    let Ok(out) = exec::hermes_words(&brief_path, "low", Duration::from_secs(300)) else {
        let _ = fs::remove_file(&brief_path);
        return (None, 0.0);
    };
    let _ = fs::remove_file(&brief_path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let session = crate::words::parse_session_id(&stdout, &stderr);
    let (usd, _) = crate::words::lookup_session_cost(&session);
    if out.timed_out || out.code != 0 {
        return (None, usd);
    }
    (parse_scan_review_verdict(&stdout), usd)
}

/// Save the exact `(skill, hash)` pairs shown on a `d-safety` / `d-clean` card (item 2).
pub fn save_shown_findings(
    home: &Home,
    card: &crate::store::CardId,
    shown: &[ShownFinding],
) -> Result<(), String> {
    let dir = home.root().join("shown_safety");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.json", card.unit_safe()));
    let tmp = dir.join(format!("{}.json.tmp", card.unit_safe()));
    let data = serde_json::to_string_pretty(shown).map_err(|e| e.to_string())?;
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

/// Weekly safety review + updates summary (design section 14 & S4d items 2, 3, 7).
pub fn run_weekly_safety_and_updates(
    home: &Home,
    inv: &Inventory,
    world: &World,
) -> Result<WeeklySafetySummary, String> {
    let home_dir = user_home()?;
    let skills_root = home_dir.join(".hermes/skills");
    let (_, skill_paths) = collect_skills_tree(&home_dir, &skills_root).unwrap_or_default();

    let scans_path = home.root().join("scans.json");
    let mut store: ScansStore = fs::read_to_string(&scans_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    // Item 2: mark ONLY the exact hashes shown on approved d-safety / d-clean cards as approved!
    for card in world.cards.values() {
        if card.step != "d-safety" && card.step != "d-clean" {
            continue;
        }
        let approved = card
            .applied_by_round
            .values()
            .any(|a| a.choice == Choice::Approve);
        if !approved {
            continue;
        }
        let shown_path = home
            .root()
            .join("shown_safety")
            .join(format!("{}.json", card.id.unit_safe()));
        if let Ok(text) = fs::read_to_string(&shown_path)
            && let Ok(shown) = serde_json::from_str::<Vec<ShownFinding>>(&text)
        {
            for item in shown {
                if let Some(rec) = store.skills.get_mut(&item.skill)
                    && rec.hash == item.hash
                {
                    rec.approved_hash = Some(item.hash);
                }
            }
        }
    }

    let mut summary = WeeklySafetySummary::default();
    let mut reviews_done = 0usize;
    let mut store_dirty = false;

    for (name, hash) in &inv.skills {
        let Some(rec) = store.skills.get_mut(name) else {
            summary
                .not_checked
                .push(format!("Skill {name}: not checked"));
            continue;
        };
        if rec.hash != *hash || rec.result == "error" {
            summary
                .not_checked
                .push(format!("Skill {name}: not checked"));
            continue;
        }
        if rec.result != "findings" {
            continue;
        }
        // Baseline warnings: never a card, counted in one weekly line.
        if rec.baseline {
            summary.baseline_hint_count += 1;
            continue;
        }
        // Already approved for this exact hash -> skip.
        if rec.approved_hash.as_deref() == Some(hash.as_str()) {
            continue;
        }
        // Find new HIGH/CRITICAL issues not present in prev_issues.
        let new_issues: Vec<ScanIssue> = rec
            .issues
            .iter()
            .filter(|i| !rec.prev_issues.contains(i))
            .cloned()
            .collect();
        if new_issues.is_empty() {
            continue;
        }

        // Already reviewed for this exact hash?
        let verdict = if rec.review_hash.as_deref() == Some(hash.as_str())
            && matches!(rec.review_verdict.as_deref(), Some("SAFE") | Some("BLOCK"))
        {
            rec.review_verdict.clone()
        } else if reviews_done >= MAX_REVIEWS_PER_WEEK {
            summary
                .not_reviewed
                .push(format!("Skill {name}: queued for review next week"));
            None
        } else if let Some(dir) = skill_paths.get(name) {
            reviews_done += 1;
            store_dirty = true;
            rec.review_hash = Some(hash.clone());
            let (v_opt, usd) = review_changed_skill_with_hermes(home, name, dir, &new_issues);
            rec.review_usd = usd;
            summary.review_cost_usd += usd;
            match v_opt {
                Some(v) => {
                    rec.review_verdict = Some(v.to_string());
                    Some(v.to_string())
                }
                None => {
                    rec.review_verdict = Some("not reviewed".to_string());
                    summary
                        .not_reviewed
                        .push(format!("Skill {name}: not reviewed"));
                    None
                }
            }
        } else {
            summary
                .not_reviewed
                .push(format!("Skill {name}: not reviewed"));
            None
        };

        if verdict.as_deref() == Some("BLOCK") {
            let first = &new_issues[0];
            let file_part = if first.file.is_empty() {
                String::new()
            } else {
                format!(" ({})", first.file)
            };
            summary.findings.push(ShownFinding {
                skill: name.clone(),
                hash: hash.clone(),
                line: format!(
                    "Skill {name}{file_part}: {} [{}]",
                    first.finding, first.severity
                ),
            });
        }
    }

    if store_dirty {
        let _ = save_scans_store(home, &store);
    }

    // Scanner version check.
    let measured_ver = installed_skillspector_version().or_else(|| {
        store
            .skills
            .values()
            .find(|r| !r.version.is_empty())
            .map(|r| r.version.clone())
    });
    summary.scanner_version = measured_ver.clone();
    if let (Some(cur), Some(latest)) = (&measured_ver, fetch_latest_skillspector_version())
        && version_is_older(cur, &latest)
    {
        summary.scanner_update = Some(format!(
            "Your safety scanner has an update ({cur} -> {latest})"
        ));
    }

    let (cf_line, cf_warn) = check_cloudflare_skill(&skills_root);
    summary.cloudflare_line = cf_line.clone();
    summary.cloudflare_warn = cf_warn;

    let mut upd_parts = Vec::new();
    if let Some(vc) = &inv.vc_updates {
        upd_parts.push(format!(
            "packages updatable: {}, behind: {}",
            vc.updatable, vc.behind
        ));
    }
    if let Some(su) = &summary.scanner_update {
        upd_parts.push(su.clone());
    }
    upd_parts.push(cf_line);
    summary.updates_line = upd_parts.join("; ");

    Ok(summary)
}

#[cfg(test)]
mod scan_report_tests {
    use super::*;

    #[test]
    fn report_without_findings_list_is_an_error_not_clean() {
        let path = std::env::temp_dir().join(format!("scan-report-{}.json", std::process::id()));
        for (text, ok) in [
            (
                r#"{"execution_successful":true,"analysis_completeness":{"is_complete":false},"issues":[]}"#,
                true,
            ),
            (
                r#"{"execution_successful":true,"analysis_completeness":{"is_complete":true}}"#,
                false,
            ),
            (r#"{"execution_successful":true,"issues":[]}"#, false),
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(read_scan(&path).is_ok(), ok, "{text}");
        }
        let _ = fs::remove_file(&path);
    }
}
