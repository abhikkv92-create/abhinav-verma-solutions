use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

pub fn run_inventory(home: &Home) -> Result<crate::inventory::Inventory, String> {
    crate::inventory::run_inventory(home)
}

use crate::store::{
    CardFields, CardId, Choice, CloseHow, Event, EventKind, Home, Slug, Via, local_date, now,
    sha256_hex,
};

const CLUTTER_THRESHOLD_BYTES: u64 = 200 * 1024 * 1024;
const THIRTY_DAYS: i64 = 30 * 86400;
const SEVEN_DAYS: i64 = 7 * 86400;
const MAX_DIR_ENTRIES: usize = 200_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClutterKind {
    Trash,
    EmergencyDb,
    DatedBak,
    Scratch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClutterItem {
    pub kind: ClutterKind,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashinfo: Option<String>,
    pub size: u64,
    pub mtime: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClutterList {
    pub created_at: i64,
    pub total_bytes: u64,
    pub items: Vec<ClutterItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub original_path: String,
    pub held_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashinfo_original: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashinfo_held: Option<String>,
    pub size: u64,
    pub status: String, // "moving" | "moved"
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub date: String,
    pub list_sha: String,
    pub entries: Vec<ManifestEntry>,
}

fn user_home() -> Result<PathBuf, String> {
    std::env::var("HOME")
        .map(PathBuf::from)
        .map_err(|_| "HOME is not set".to_string())
}

fn file_mtime(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn is_live_file_name(name: &str) -> bool {
    matches!(
        name,
        "state.db"
            | "state.db-wal"
            | "state.db-shm"
            | "state.db.lock"
            | "kanban.db"
            | "kanban.db-wal"
            | "kanban.db-shm"
            | "kanban.db.lock"
    )
}

/// Real emergency pattern: `state.db.pre-update-emergency-<UTC>-<pid>.bak`
fn is_emergency_db_name(name: &str) -> bool {
    name.starts_with("state.db.pre-update-emergency-") && name.ends_with(".bak")
}

/// Real dated bak pattern: `<orig>.bak-<YYYYMMDD...>` (e.g. `config.yaml.bak-20261211T095132Z`).
/// Plain `<orig>.bak` without a date is never listed.
fn backup_original_key(name: &str) -> Option<(String, ClutterKind)> {
    if is_live_file_name(name) {
        return None;
    }
    if is_emergency_db_name(name) {
        return Some(("state.db".to_string(), ClutterKind::EmergencyDb));
    }
    let (orig, suffix) = name.split_once(".bak-")?;
    if orig.is_empty() || suffix.len() < 8 {
        return None;
    }
    let date_prefix = &suffix.as_bytes()[..8];
    if date_prefix[0] == b'2'
        && date_prefix[1] == b'0'
        && date_prefix.iter().all(|b| b.is_ascii_digit())
    {
        return Some((orig.to_string(), ClutterKind::DatedBak));
    }
    None
}

fn has_parent_dir(p: &Path) -> bool {
    p.components().any(|c| matches!(c, Component::ParentDir))
}

fn has_symlink_below(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return true;
    };
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    false
}

/// Recursive size (sum) and mtime (newest) without following links; refuses links,
/// other owners, other filesystems, or > 200,000 entries.
fn entry_stats(path: &Path, uid: u32, dev: u64) -> Result<(u64, i64, bool), String> {
    let meta =
        fs::symlink_metadata(path).map_err(|_| "refused: unreadable metadata".to_string())?;
    if meta.file_type().is_symlink() {
        return Err("refused: symlink".to_string());
    }
    if meta.uid() != uid {
        return Err("refused: owned by another user".to_string());
    }
    if meta.dev() != dev {
        return Err("refused: on another filesystem".to_string());
    }
    if !meta.is_dir() {
        return Ok((meta.len(), file_mtime(&meta), false));
    }

    let mut total_size = 0u64;
    let mut newest_mtime = file_mtime(&meta);
    let mut count = 0usize;
    let mut stack = vec![path.to_path_buf()];
    let mut is_empty = true;

    while let Some(dir) = stack.pop() {
        let rd = fs::read_dir(&dir).map_err(|_| "refused: unreadable directory".to_string())?;
        for entry in rd {
            let entry = entry.map_err(|_| "refused: unreadable dir entry".to_string())?;
            is_empty = false;
            count += 1;
            if count > MAX_DIR_ENTRIES {
                return Err("refused: directory exceeds 200000 entries".to_string());
            }
            let p = entry.path();
            let m =
                fs::symlink_metadata(&p).map_err(|_| "refused: unreadable entry".to_string())?;
            if m.file_type().is_symlink() {
                return Err("refused: directory contains symlink".to_string());
            }
            if m.uid() != uid {
                return Err("refused: directory contains other owner".to_string());
            }
            if m.dev() != dev {
                return Err("refused: directory crosses filesystem".to_string());
            }
            let mt = file_mtime(&m);
            if mt > newest_mtime {
                newest_mtime = mt;
            }
            if m.is_dir() {
                stack.push(p);
            } else {
                total_size = total_size.saturating_add(m.len());
            }
        }
    }
    Ok((total_size, newest_mtime, is_empty))
}

/// Skip an entry if any running process of our user has its cwd or an open fd in it.
fn is_in_use(target: &Path) -> bool {
    let Ok(rd) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let proc_dir = entry.path();
        if let Ok(cwd) = fs::read_link(proc_dir.join("cwd"))
            && (cwd == target || cwd.starts_with(target))
        {
            return true;
        }
        if let Ok(fds) = fs::read_dir(proc_dir.join("fd")) {
            for fd in fds.flatten() {
                if let Ok(link) = fs::read_link(fd.path())
                    && (link == target || link.starts_with(target))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Map of original file key -> newest backup path (must always be kept).
fn find_newest_backups(home_dir: &Path) -> HashSet<PathBuf> {
    let hermes = home_dir.join(".hermes");
    let mut best: BTreeMap<String, (i64, PathBuf)> = BTreeMap::new();
    let Ok(rd) = fs::read_dir(&hermes) else {
        return HashSet::new();
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((orig, _)) = backup_original_key(name) else {
            continue;
        };
        if let Ok(m) = fs::symlink_metadata(&p)
            && !m.file_type().is_symlink()
            && let Ok(c) = fs::canonicalize(&p)
        {
            let mt = file_mtime(&m);
            let replace = best.get(&orig).is_none_or(|(b, _)| mt > *b);
            if replace {
                best.insert(orig, (mt, c));
            }
        }
    }
    best.into_values().map(|(_, p)| p).collect()
}

fn fixed_roots(home_canon: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let trash_root = home_canon.join(".local/share/Trash/files");
    let hermes_root = home_canon.join(".hermes");
    let scratch_root = hermes_root.join("cache/scratch");
    (trash_root, scratch_root, hermes_root)
}

/// One pure safety gate used by BOTH `list` and `apply` (S4 & S4b).
pub fn allowed(
    home_dir: &Path,
    path: &Path,
    newest_backups: &HashSet<PathBuf>,
    now_ts: i64,
) -> Result<(ClutterKind, u64, i64), String> {
    if has_parent_dir(path) {
        return Err("refused: path contains '..'".to_string());
    }
    let home_canon = fs::canonicalize(home_dir).map_err(|_| "refused: invalid home".to_string())?;
    let home_meta =
        fs::metadata(&home_canon).map_err(|_| "refused: unreadable home".to_string())?;
    let (trash_root, scratch_root, hermes_root) = fixed_roots(&home_canon);

    for forbidden in [
        home_canon.join("Projects"),
        hermes_root.join("backups"),
        home_canon.join("Documents"),
    ] {
        if path.starts_with(&forbidden) {
            return Err("refused: path is on the never-list".to_string());
        }
    }

    let (root, is_trash, is_scratch) = if path.starts_with(&trash_root) {
        (&trash_root, true, false)
    } else if path.starts_with(&scratch_root) {
        (&scratch_root, false, true)
    } else if path.starts_with(&hermes_root) {
        (&hermes_root, false, false)
    } else {
        return Err("refused: outside fixed clutter roots".to_string());
    };

    if path == root {
        return Err("refused: cannot remove root folder".to_string());
    }
    if has_symlink_below(root, path) {
        return Err("refused: symlink in path".to_string());
    }

    let canon = fs::canonicalize(path).map_err(|_| "refused: path does not exist".to_string())?;
    let root_canon = fs::canonicalize(root).map_err(|_| "refused: root missing".to_string())?;
    if !canon.starts_with(&root_canon) {
        return Err("refused: resolved path escapes root".to_string());
    }

    let (size, mtime, is_empty_dir) = entry_stats(&canon, home_meta.uid(), home_meta.dev())?;
    let name = canon
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "refused: non-utf8 name".to_string())?;
    if is_live_file_name(name) {
        return Err("refused: live database or lock file".to_string());
    }
    if newest_backups.contains(&canon) {
        return Err("refused: newest backup of this file must be kept".to_string());
    }
    if is_in_use(&canon) {
        return Err("refused: currently in use by a running process".to_string());
    }

    if is_trash {
        return Ok((ClutterKind::Trash, size, mtime));
    }
    if is_scratch {
        if is_empty_dir || now_ts - mtime >= SEVEN_DAYS {
            return Ok((ClutterKind::Scratch, size, mtime));
        }
        return Err("refused: scratch entry is newer than 7 days".to_string());
    }

    if canon.parent() != Some(root_canon.as_path()) {
        return Err("refused: nested file in ~/.hermes".to_string());
    }
    if now_ts - mtime < THIRTY_DAYS {
        return Err("refused: used within last 30 days".to_string());
    }
    if let Some((_, kind)) = backup_original_key(name) {
        return Ok((kind, size, mtime));
    }
    Err("refused: not a known clutter pattern".to_string())
}

pub fn collect_clutter(home_dir: &Path, now_ts: i64) -> ClutterList {
    let newest = find_newest_backups(home_dir);
    let mut items = Vec::new();
    let mut total_bytes = 0u64;

    let roots = [
        home_dir.join(".local/share/Trash/files"),
        home_dir.join(".hermes/cache/scratch"),
        home_dir.join(".hermes"),
    ];
    for root in roots {
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if let Ok((kind, size, mtime)) = allowed(home_dir, &p, &newest, now_ts) {
                let trashinfo = if kind == ClutterKind::Trash {
                    p.file_name().and_then(|n| n.to_str()).and_then(|name| {
                        let ti = home_dir
                            .join(".local/share/Trash/info")
                            .join(format!("{name}.trashinfo"));
                        if ti.exists() {
                            Some(ti.to_string_lossy().to_string())
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };
                total_bytes = total_bytes.saturating_add(size);
                items.push(ClutterItem {
                    kind,
                    path: p.to_string_lossy().to_string(),
                    trashinfo,
                    size,
                    mtime,
                });
            }
        }
    }

    items.sort_by(|a, b| a.path.cmp(&b.path));
    ClutterList {
        created_at: now_ts,
        total_bytes,
        items,
    }
}

/// Weekly `u-list` step (section 9, 11, S4b items 8-12, S4c items 1-8).
pub fn list(home: &Home, slug: &Slug) -> Result<(), String> {
    let ts = now();
    let home_dir = user_home()?;
    let inv = crate::inventory::run_inventory_no_scans(home).unwrap_or_default();
    let _ = final_delete_expired(home, ts);

    let clutter = collect_clutter(&home_dir, ts);
    let world = home.load_world()?;
    let safety = crate::inventory::run_weekly_safety_and_updates(home, &inv, &world)?;

    // Step stats after 3 finished primary projects (item 11).
    let mut step_notes = Vec::new();
    if world.finished_project_count() >= 3 {
        let mut failures_by_step: BTreeMap<String, usize> = BTreeMap::new();
        for c in world.cards.values() {
            let fails = c.results.iter().filter(|r| !r.ok && !r.quota).count();
            *failures_by_step.entry(c.step.clone()).or_insert(0) += fails;
        }
        for (step, fails) in failures_by_step {
            if fails == 0 && matches!(step.as_str(), "check" | "strategy") {
                step_notes.push(format!("Step {step} caught no issues in 3 projects."));
            }
        }
    }

    let proj_dir = home.project_dir(slug);
    fs::create_dir_all(&proj_dir).map_err(|e| e.to_string())?;
    let list_bytes = serde_json::to_vec_pretty(&clutter).map_err(|e| e.to_string())?;
    let list_sha = sha256_hex(&list_bytes);
    fs::write(proj_dir.join("list.json"), &list_bytes).map_err(|e| e.to_string())?;

    let finding_lines: Vec<String> = safety.findings.iter().map(|f| f.line.clone()).collect();
    let safety_text = if finding_lines.is_empty() {
        if safety.review_cost_usd > 0.0 {
            format!(
                "No issues found (review cost ${:.4})",
                safety.review_cost_usd
            )
        } else {
            "No issues found".to_string()
        }
    } else if safety.review_cost_usd > 0.0 {
        format!(
            "{} (review cost ${:.4})",
            finding_lines.join("; "),
            safety.review_cost_usd
        )
    } else {
        finding_lines.join("; ")
    };
    let gb = clutter.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let mut lines = vec![
        serde_json::json!({"name": "Clutter", "level": if clutter.total_bytes >= CLUTTER_THRESHOLD_BYTES { "warn" } else { "ok" }, "text": format!("{:.2} GB in {} items", gb, clutter.items.len())}),
        serde_json::json!({"name": "Tool safety", "level": if finding_lines.is_empty() { "ok" } else { "warn" }, "text": safety_text}),
        serde_json::json!({"name": "Updates waiting", "level": if safety.scanner_update.is_some() || safety.cloudflare_warn { "warn" } else { "ok" }, "text": safety.updates_line}),
    ];
    if safety.baseline_hint_count > 0 {
        lines.push(serde_json::json!({
            "name": "Baseline hints",
            "level": "ok",
            "text": format!("{} skills have scanner hints, not reviewed", safety.baseline_hint_count),
        }));
    }
    if !safety.not_reviewed.is_empty() {
        lines.push(serde_json::json!({"name": "Not reviewed", "level": "warn", "text": safety.not_reviewed.join("; ")}));
    }
    if !safety.not_checked.is_empty() {
        lines.push(serde_json::json!({"name": "Not checked", "level": "warn", "text": safety.not_checked.join("; ")}));
    }
    fs::write(
        proj_dir.join("upkeep.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "at": ts,
            "total_bytes": clutter.total_bytes,
            "item_count": clutter.items.len(),
            "list_sha": list_sha,
            "safety_findings": finding_lines,
            "baseline_hint_count": safety.baseline_hint_count,
            "not_reviewed": safety.not_reviewed,
            "not_checked": safety.not_checked,
            "scanner_version": safety.scanner_version,
            "scanner_update": safety.scanner_update,
            "updates_waiting": safety.updates_line,
            "step_notes": step_notes,
            "lines": lines,
        }))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let has_clutter = clutter.total_bytes >= CLUTTER_THRESHOLD_BYTES;
    let has_findings = !safety.findings.is_empty();
    if !has_clutter && !has_findings {
        if world.projects.get(slug).is_some_and(|p| p.closed.is_none()) {
            home.append_events(&[Event {
                t: ts,
                kind: EventKind::Closed {
                    project: slug.clone(),
                    how: CloseHow::Finished,
                },
            }])?;
        }
        return Ok(());
    }

    let u_list = CardId::new(slug, "u-list")?;
    let shown_count = safety.findings.len().min(4);
    let shown_slice = &safety.findings[..shown_count];
    let overflow = safety.findings.len().saturating_sub(4);

    // Item 5: findings only -> ordinary `d-safety` card, no `list_sha`, no `u-apply`.
    if !has_clutter {
        let d_safety = CardId::new(slug, "d-safety")?;
        if world.cards.contains_key(&d_safety) {
            return Ok(());
        }
        crate::inventory::save_shown_findings(home, &d_safety, shown_slice)?;
        let mut advice_lines: Vec<String> = shown_slice.iter().map(|f| f.line.clone()).collect();
        if overflow > 0 {
            advice_lines.push(format!("and {overflow} more next week"));
        }
        if let Some(su) = &safety.scanner_update {
            advice_lines.push(su.clone());
        }
        home.append_events(&[Event {
            t: ts,
            kind: EventKind::Created {
                card: d_safety,
                project: slug.clone(),
                step: "d-safety".to_string(),
                lane: "owner".to_string(),
                reserved: false,
                title: "Look at these skills with Hermes?".to_string(),
                fields: CardFields {
                    advice: advice_lines.join(" "),
                    touches: "Nothing changes by itself; Hermes reviews with you in chat."
                        .to_string(),
                    undo: "No files are touched.".to_string(),
                    cost: "No AI cost.".to_string(),
                },
                after: vec![u_list],
                before: None,
                ask: None,
                list_sha: None,
            },
        }])?;
        return Ok(());
    }

    // With clutter: reserved `d-clean` + `u-apply`, with findings as extra lines.
    let d_clean = CardId::new(slug, "d-clean")?;
    if world.cards.contains_key(&d_clean) {
        return Ok(());
    }
    if !shown_slice.is_empty() {
        crate::inventory::save_shown_findings(home, &d_clean, shown_slice)?;
    }

    let u_apply = CardId::new(slug, "u-apply")?;
    let mut summary_lines = vec![format!(
        "Clutter: {:.2} GB ({} items).",
        gb,
        clutter.items.len()
    )];
    for f in shown_slice {
        summary_lines.push(f.line.clone());
    }
    if overflow > 0 {
        summary_lines.push(format!("and {overflow} more next week"));
    }
    if let Some(su) = &safety.scanner_update {
        summary_lines.push(su.clone());
    }
    home.append_events(&[
        Event {
            t: ts,
            kind: EventKind::Created {
                card: d_clean.clone(),
                project: slug.clone(),
                step: "d-clean".to_string(),
                lane: "owner".to_string(),
                reserved: true,
                title: "Move these old files to holding?".to_string(),
                fields: CardFields {
                    advice: summary_lines.join(" "),
                    touches: "Moves listed clutter to holding for 14 days.".to_string(),
                    undo: "Restore anytime within 14 days.".to_string(),
                    cost: "No AI cost.".to_string(),
                },
                after: vec![u_list],
                before: None,
                ask: None,
                list_sha: Some(list_sha),
            },
        },
        Event {
            t: ts,
            kind: EventKind::Created {
                card: u_apply,
                project: slug.clone(),
                step: "u-apply".to_string(),
                lane: "upkeep".to_string(),
                reserved: false,
                title: "Tidying up".to_string(),
                fields: CardFields::default(),
                after: vec![d_clean],
                before: None,
                ask: None,
                list_sha: None,
            },
        },
    ])?;
    Ok(())
}

/// Item 5: approval must be for THIS project's `d-clean` with this exact `list_sha`.
fn has_chat_approval_for_project(home: &Home, slug: &Slug, list_sha: &str) -> Result<bool, String> {
    let target_card = CardId::new(slug, "d-clean")?;
    let events = home.read_events()?;
    Ok(events.iter().any(|e| match &e.kind {
        EventKind::Applied {
            card,
            choice: Choice::Approve,
            via: Via::Chat,
            list_sha: Some(sha),
            ..
        } => card == &target_card && sha == list_sha,
        _ => false,
    }))
}

fn has_any_chat_approval_for_sha(home: &Home, list_sha: &str) -> Result<bool, String> {
    let events = home.read_events()?;
    Ok(events.iter().any(|e| match &e.kind {
        EventKind::Applied {
            card,
            choice: Choice::Approve,
            via: Via::Chat,
            list_sha: Some(sha),
            ..
        } => card.as_str().ends_with(".d-clean") && sha == list_sha,
        _ => false,
    }))
}

fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<(), String> {
    let target = dir.join("manifest.json");
    let tmp = dir.join("manifest.json.tmp");
    let data = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(())
}

/// Weekly `u-apply` step (section 9 & S4b items 3-7).
pub fn apply(home: &Home, slug: &Slug) -> Result<(), String> {
    let ts = now();
    let home_dir = user_home()?;
    let list_path = home.project_dir(slug).join("list.json");
    let list_bytes = fs::read(&list_path).map_err(|_| "list.json not found".to_string())?;
    let current_sha = sha256_hex(&list_bytes);

    if !has_chat_approval_for_project(home, slug, &current_sha)? {
        return Err(
            "refused: d-clean was not approved in chat for this project and list".to_string(),
        );
    }

    let clutter: ClutterList =
        serde_json::from_slice(&list_bytes).map_err(|e| format!("invalid list.json: {e}"))?;
    let date = local_date(ts);
    // Item 7: `<date>-<first 8 of sha>` so two lists on one day never collide.
    let folder_name = format!("{date}-{}", &current_sha[..8]);
    let hold_dir = home
        .root()
        .join("holding")
        .join("upkeep")
        .join(&folder_name);
    fs::create_dir_all(&hold_dir).map_err(|e| e.to_string())?;

    let mut manifest = fs::read_to_string(hold_dir.join("manifest.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Manifest>(&s).ok())
        .unwrap_or(Manifest {
            date: date.clone(),
            list_sha: current_sha.clone(),
            entries: Vec::new(),
        });

    // Item 6: recover any entry left in "moving" state from a prior crash.
    let mut recovered = false;
    for entry in &mut manifest.entries {
        if entry.status == "moving" && hold_dir.join(&entry.held_name).exists() {
            if let (Some(ti_src), Some(ti_dst)) = (&entry.trashinfo_original, &entry.trashinfo_held)
                && Path::new(ti_src).exists()
            {
                let _ = fs::rename(ti_src, hold_dir.join(ti_dst));
            }
            entry.status = "moved".to_string();
            recovered = true;
        }
    }
    if recovered {
        write_manifest(&hold_dir, &manifest)?;
    }

    let already_done: HashSet<String> = manifest
        .entries
        .iter()
        .filter(|e| e.status == "moved")
        .map(|e| e.original_path.clone())
        .collect();

    let newest = find_newest_backups(&home_dir);
    let mut skipped = Vec::new();

    for (idx, item) in clutter.items.iter().enumerate() {
        if already_done.contains(&item.path) {
            continue;
        }
        let src = PathBuf::from(&item.path);
        if !src.exists() {
            continue;
        }
        let Ok((_, cur_size, cur_mtime)) = allowed(&home_dir, &src, &newest, ts) else {
            skipped.push(item.path.clone());
            continue;
        };
        if cur_size != item.size || cur_mtime != item.mtime {
            skipped.push(item.path.clone());
            continue;
        }

        let base = src.file_name().and_then(|n| n.to_str()).unwrap_or("item");
        let held_name = format!("{idx:04}-{base}");
        let ti_held = item
            .trashinfo
            .as_ref()
            .map(|_| format!("{idx:04}-{base}.trashinfo"));

        let entry_idx = manifest.entries.len();
        manifest.entries.push(ManifestEntry {
            original_path: item.path.clone(),
            held_name: held_name.clone(),
            trashinfo_original: item.trashinfo.clone(),
            trashinfo_held: ti_held.clone(),
            size: item.size,
            status: "moving".to_string(),
        });
        write_manifest(&hold_dir, &manifest)?;

        fs::rename(&src, hold_dir.join(&held_name))
            .map_err(|e| format!("failed to move {}: {e}", item.path))?;
        if let (Some(ti_src), Some(ti_dst)) = (&item.trashinfo, &ti_held)
            && Path::new(ti_src).exists()
        {
            let _ = fs::rename(ti_src, hold_dir.join(ti_dst));
        }

        manifest.entries[entry_idx].status = "moved".to_string();
        write_manifest(&hold_dir, &manifest)?;
    }

    if !skipped.is_empty() {
        let _ = fs::write(
            home.project_dir(slug).join("skipped.txt"),
            skipped.join("\n"),
        );
    }
    Ok(())
}

/// Item 7: validate `YYYY-MM-DD` before building a path, restore all `<date>-*` folders,
/// and refuse any `original_path` outside the fixed clutter roots.
pub fn restore(home: &Home, date: &str) -> Result<Vec<String>, String> {
    if date.len() != 10 || NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
        return Err(format!(
            "invalid date format (expected YYYY-MM-DD): {date:?}"
        ));
    }
    let home_dir = user_home()?;
    let home_canon = fs::canonicalize(&home_dir).map_err(|_| "invalid HOME".to_string())?;
    let (trash_root, scratch_root, hermes_root) = fixed_roots(&home_canon);

    let base = home.root().join("holding").join("upkeep");
    let mut folders = Vec::new();
    if let Ok(rd) = fs::read_dir(&base) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name == date || name.starts_with(&format!("{date}-")) {
                folders.push(e.path());
            }
        }
    }
    if folders.is_empty() {
        return Err(format!("no holding folder for {date}"));
    }
    folders.sort();

    let mut conflicts = Vec::new();
    for hold_dir in folders {
        let Ok(manifest_text) = fs::read_to_string(hold_dir.join("manifest.json")) else {
            continue;
        };
        let manifest: Manifest =
            serde_json::from_str(&manifest_text).map_err(|e| format!("invalid manifest: {e}"))?;

        for entry in &manifest.entries {
            let orig = Path::new(&entry.original_path);
            if has_parent_dir(orig)
                || !(orig.starts_with(&trash_root)
                    || orig.starts_with(&scratch_root)
                    || orig.starts_with(&hermes_root))
            {
                return Err(format!(
                    "refused: original_path outside fixed roots: {}",
                    entry.original_path
                ));
            }
            let held = hold_dir.join(&entry.held_name);
            if !held.exists() {
                continue;
            }
            if orig.exists() {
                conflicts.push(entry.original_path.clone());
                continue;
            }
            if let Some(parent) = orig.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::rename(&held, orig)
                .map_err(|e| format!("failed to restore {}: {e}", entry.original_path))?;

            if let (Some(ti_held), Some(ti_orig)) =
                (&entry.trashinfo_held, &entry.trashinfo_original)
            {
                let ti_src = hold_dir.join(ti_held);
                let ti_dst = Path::new(ti_orig);
                if ti_src.exists() && !ti_dst.exists() {
                    let _ = fs::rename(&ti_src, ti_dst);
                }
            }
        }
    }
    Ok(conflicts)
}

/// Final delete of holding/upkeep/<date>[-<sha8>]/ folders >= 14 days old.
pub fn final_delete_expired(home: &Home, now_ts: i64) -> Result<usize, String> {
    let base = home.root().join("holding").join("upkeep");
    let Ok(rd) = fs::read_dir(&base) else {
        return Ok(0);
    };
    let today =
        NaiveDate::parse_from_str(&local_date(now_ts), "%Y-%m-%d").map_err(|e| e.to_string())?;
    let mut deleted = 0usize;

    for entry in rd.flatten() {
        let dir = entry.path();
        let Ok(dmeta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if dmeta.file_type().is_symlink() || !dmeta.is_dir() {
            continue;
        }
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let date_part = if name.len() >= 10 { &name[..10] } else { name };
        let Ok(folder_date) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") else {
            continue;
        };
        if (today - folder_date).num_days() < 14 {
            continue;
        }
        let Ok(m_text) = fs::read_to_string(dir.join("manifest.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<Manifest>(&m_text) else {
            continue;
        };
        if !has_any_chat_approval_for_sha(home, &manifest.list_sha)? {
            continue;
        }

        for item in &manifest.entries {
            for rel in [Some(&item.held_name), item.trashinfo_held.as_ref()]
                .into_iter()
                .flatten()
            {
                if rel.contains('/') || rel.contains("..") {
                    continue;
                }
                let p = dir.join(rel);
                if let Ok(meta) = fs::symlink_metadata(&p) {
                    if meta.file_type().is_symlink() {
                        continue;
                    }
                    let res = if meta.is_dir() {
                        fs::remove_dir_all(&p)
                    } else {
                        fs::remove_file(&p)
                    };
                    if res.is_ok() {
                        deleted += 1;
                    }
                }
            }
        }
    }
    Ok(deleted)
}
