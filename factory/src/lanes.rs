use std::collections::BTreeMap;
use std::fs;

use serde::{Deserialize, Serialize};

use crate::store::{CardId, Home, ProjectKind, Slug};
use crate::{sell, server, upkeep, words};

const MAX_FILE_BYTES: usize = 300 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StepResult {
    pub ok: bool,
    #[serde(default)]
    pub quota: bool,
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub usd: f64,
    #[serde(default)]
    pub session: String,
}

pub fn run(home: &Home, card: &CardId, run_num: u32) -> Result<StepResult, String> {
    let step = card.as_str().split_once('.').map(|(_, s)| s).unwrap_or("");
    let slug = card.slug();
    let done = StepResult {
        ok: true,
        ..StepResult::default()
    };
    match step {
        "u-list" => upkeep::list(home, &slug).map(|()| done),
        "u-apply" => upkeep::apply(home, &slug).map(|()| done),
        "build" | "check" | "smoke" => server::run(home, card, run_num, step),
        "sell" => sell::run(home, card, run_num),
        _ => words::run(home, card, run_num, step),
    }
}

pub fn cleanup(home: &Home, slug: &Slug, rejected: bool) -> Result<(), String> {
    let cleaned = server::cleanup(home, slug, rejected);
    // Clean-up also runs after a successful sales start: only stop what was started and is not wanted.
    let world = home.load_world()?;
    let must_pause = world.projects.get(slug).is_some_and(|p| {
        p.kind == ProjectKind::Sell
            && !p.sales_on
            && p.cards
                .iter()
                .filter_map(|id| world.cards.get(id))
                .any(|c| c.step == "sell" && !c.launches.is_empty())
    });
    // Both are tried: an unreachable builder box must not keep the emails running.
    let paused = if must_pause {
        sell::pause_sending()
    } else {
        Ok(())
    };
    paused.and(cleaned)
}

/// Parse `=== FILE: <name> ===` ... `=== END ===` blocks (design section 5).
/// Allowed names only, max 300 KB each, missing allowed name = error, last complete block wins.
pub fn parse_files(text: &str, allowed: &[&str]) -> Result<Vec<(String, String)>, String> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    let mut current_name: Option<String> = None;
    let mut current_lines: Vec<&str> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("=== FILE:")
            .and_then(|s| s.strip_suffix("==="))
        {
            if current_name.is_some() {
                return Err("nested FILE marker inside block".to_string());
            }
            let name = rest.trim();
            if name.is_empty()
                || name.contains('/')
                || name.contains('\\')
                || name.contains("..")
                || !allowed.contains(&name)
            {
                return Err(format!("disallowed file name: {name:?}"));
            }
            current_name = Some(name.to_string());
            current_lines.clear();
            continue;
        }
        if trimmed == "=== END ===" {
            let Some(name) = current_name.take() else {
                continue;
            };
            let content = current_lines.join("\n");
            if content.len() > MAX_FILE_BYTES {
                return Err(format!("file {name} exceeds 300 KB limit"));
            }
            found.insert(name, content);
            current_lines.clear();
            continue;
        }
        if current_name.is_some() {
            current_lines.push(line);
        }
    }

    if let Some(unclosed) = current_name {
        return Err(format!("missing === END === for {unclosed}"));
    }

    let mut out = Vec::with_capacity(allowed.len());
    for &req in allowed {
        let Some(content) = found.remove(req) else {
            return Err(format!("missing required file: {req}"));
        };
        out.push((req.to_string(), content));
    }
    Ok(out)
}

pub fn write_result_json(
    home: &Home,
    card: &CardId,
    run_num: u32,
    res: &StepResult,
) -> Result<(), String> {
    let dir = home.run_dir(card, run_num);
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create run dir: {e}"))?;
    let target = dir.join("result.json");
    let tmp = dir.join("result.json.tmp");
    let data = serde_json::to_string_pretty(res)
        .map_err(|e| format!("failed to serialize result.json: {e}"))?;
    fs::write(&tmp, data).map_err(|e| format!("failed to write result.json.tmp: {e}"))?;
    fs::rename(&tmp, &target).map_err(|e| format!("failed to rename result.json: {e}"))?;
    Ok(())
}

pub fn read_result_json(home: &Home, card: &CardId, run_num: u32) -> Option<StepResult> {
    let path = home.run_dir(card, run_num).join("result.json");
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}
