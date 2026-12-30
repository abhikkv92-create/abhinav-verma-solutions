use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::engine::card_finding;
use crate::exec;
use crate::server::sanitize_data_block;
use crate::store::{Card, Home, Project, World, now};
use crate::words::{lookup_session_cost, parse_session_id};

pub const BRIEF_IDEA: &str = include_str!("briefs/brain-idea.md");
pub const BRIEF_FAILED: &str = include_str!("briefs/brain-failed.md");
pub const BRIEF_DECISION: &str = include_str!("briefs/brain-decision.md");
pub const BRIEF_ENDED: &str = include_str!("briefs/brain-ended.md");

const MAX_BRIEF_BYTES: usize = 40 * 1024;
const FALLBACK_THOUGHT_USD: f64 = 0.05;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum BrainAnswer {
    Idea {
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        direction: Vec<String>,
        #[serde(default)]
        question: Option<String>,
    },
    Retry {
        note: String,
    },
    Ask {
        cause: String,
        advice: String,
    },
    Advice {
        stance: String,
        reason: String,
    },
    Lessons {
        lines: Vec<String>,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ThoughtOutput {
    pub ok: bool,
    #[serde(default)]
    pub answer: Option<BrainAnswer>,
    #[serde(default)]
    pub usd: f64,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub reason: String,
}

pub fn thought_dir(home: &Home, key: &str) -> PathBuf {
    let safe = key.replace(':', "_");
    home.root().join("thoughts").join(safe)
}

pub fn read_thought_output(home: &Home, key: &str) -> Option<ThoughtOutput> {
    let text = fs::read_to_string(thought_dir(home, key).join("result.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Remove control characters; if longer than `max_chars`, cut at the last space and add "...".
pub fn cut_at_word(s: &str, max_chars: usize) -> String {
    let clean: String = s.chars().filter(|c| !c.is_control()).collect();
    let trimmed = clean.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        return trimmed.to_string();
    }
    let limit = max_chars.saturating_sub(3);
    let prefix: String = trimmed.chars().take(limit).collect();
    if let Some(pos) = prefix.rfind(' ')
        && pos > 0
    {
        return format!("{}...", prefix[..pos].trim_end());
    }
    format!("{prefix}...")
}

/// Truncate UTF-8 string safely at a character boundary to at most `max_bytes` bytes.
fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn strip_single_fence(raw: &str) -> &str {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("```json").or_else(|| t.strip_prefix("```"))
        && let Some(inner) = rest.strip_suffix("```")
    {
        return inner.trim();
    }
    t
}

pub fn parse_answer(raw: &str, occasion: &str) -> Result<BrainAnswer, String> {
    let inner = strip_single_fence(raw);
    if inner.len() > 8192 {
        return Err("brain answer too long".to_string());
    }
    let ans: BrainAnswer =
        serde_json::from_str(inner).map_err(|e| format!("invalid brain JSON: {e}"))?;

    match (&ans, occasion) {
        (
            BrainAnswer::Idea {
                kind,
                title,
                direction,
                question,
            },
            "idea",
        ) => {
            if let Some(k) = kind
                && k != "idea"
                && k != "experiment"
            {
                return Err(format!("invalid kind: {k}"));
            }
            if direction.len() > 5 {
                return Err("direction exceeds 5 lines".to_string());
            }
            Ok(BrainAnswer::Idea {
                kind: kind.clone(),
                title: title.as_ref().map(|t| cut_at_word(t, 80)),
                direction: direction.iter().map(|d| cut_at_word(d, 160)).collect(),
                question: question.as_ref().map(|q| cut_at_word(q, 120)),
            })
        }
        (BrainAnswer::Retry { note }, "failed") => {
            let clean = cut_at_word(note, 160);
            if clean.is_empty() {
                return Err("empty retry note".to_string());
            }
            Ok(BrainAnswer::Retry { note: clean })
        }
        (BrainAnswer::Ask { cause, advice }, "failed") => Ok(BrainAnswer::Ask {
            cause: cut_at_word(cause, 160),
            advice: cut_at_word(advice, 160),
        }),
        (BrainAnswer::Advice { stance, reason }, "decision") => {
            if !matches!(stance.as_str(), "go" | "change" | "stop") {
                return Err(format!("invalid stance: {stance}"));
            }
            let clean = cut_at_word(reason, 160);
            if clean.is_empty() {
                return Err("empty advice reason".to_string());
            }
            Ok(BrainAnswer::Advice {
                stance: stance.clone(),
                reason: clean,
            })
        }
        (BrainAnswer::Lessons { lines }, "ended") => {
            if lines.len() > 3 {
                return Err("lessons exceed 3 lines".to_string());
            }
            Ok(BrainAnswer::Lessons {
                lines: lines.iter().map(|l| cut_at_word(l, 160)).collect(),
            })
        }
        _ => Err(format!("answer action does not match occasion {occasion}")),
    }
}

/// Build and write `brief.txt` with real situation data inside `<data>` markers.
/// Cuts `data` at a UTF-8 character boundary BEFORE wrapping so `</data>` is never cut off.
pub fn write_brief(
    home: &Home,
    world: &World,
    proj: &Project,
    key: &str,
    occasion: &str,
    card: Option<&Card>,
) -> Result<(), String> {
    let dir = thought_dir(home, key);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let (tmpl, raw_data) = match occasion {
        "idea" => {
            let open_titles: Vec<&str> = world
                .projects
                .values()
                .filter(|p| p.closed.is_none())
                .map(|p| p.title.as_str())
                .collect();
            let lessons = fs::read_to_string(home.root().join("lessons.md")).unwrap_or_default();
            let last_lessons: Vec<&str> = lessons.lines().rev().take(20).collect();
            (
                BRIEF_IDEA,
                format!(
                    "Idea: {}\nOpen projects: {}\nRecent lessons:\n{}",
                    proj.text,
                    open_titles.join(", "),
                    last_lessons
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                        .join("\n")
                ),
            )
        }
        "failed" => {
            let step_name = card.map(|c| c.step.as_str()).unwrap_or("unknown");
            let reasons: Vec<&str> = card
                .map(|c| {
                    c.results
                        .iter()
                        .filter(|r| !r.ok && !r.quota)
                        .map(|r| r.reason.as_str())
                        .collect()
                })
                .unwrap_or_default();
            let reports = card
                .and_then(|c| c.latest_result().map(|r| (c, r.run)))
                .and_then(|(c, run)| {
                    fs::read_to_string(home.run_dir(&c.id, run).join("REPORTS.json")).ok()
                })
                .unwrap_or_default();
            (
                BRIEF_FAILED,
                format!(
                    "Project: {}\nOriginal idea: {}\nStep: {}\nFailure reasons: {}\nReports: {}\nNotes: {}",
                    proj.title,
                    proj.text,
                    step_name,
                    reasons.join(" | "),
                    reports,
                    proj.notes.join(" ; ")
                ),
            )
        }
        "decision" => {
            let (q, touches, undo, finding) = card
                .map(|c| {
                    (
                        c.title.as_str(),
                        c.fields.touches.as_str(),
                        c.fields.undo.as_str(),
                        card_finding(home, c),
                    )
                })
                .unwrap_or(("", "", "", String::new()));
            let earlier: Vec<String> = proj
                .cards
                .iter()
                .filter_map(|cid| world.cards.get(cid))
                .filter(|c| c.is_decision())
                .filter_map(|c| {
                    let dec = c.decided_by_round.values().next()?;
                    Some(format!(
                        "{}: {} ({})",
                        c.step,
                        dec.choice.as_str(),
                        dec.note
                    ))
                })
                .collect();
            let usd = world.project_usd(&proj.slug);
            (
                BRIEF_DECISION,
                format!(
                    "Project: {}\nOriginal idea: {}\nQuestion: {}\nTouches: {}\nUndo: {}\nCost: ${:.2} / ${:.2}\nIn short: {}\nEarlier decisions: {}\nNotes: {}",
                    proj.title,
                    proj.text,
                    q,
                    touches,
                    undo,
                    usd,
                    proj.limit_usd,
                    finding,
                    earlier.join(" ; "),
                    proj.notes.join(" ; ")
                ),
            )
        }
        _ => {
            let (how, closed_at) = proj
                .closed
                .map(|(h, at)| (h.as_str(), at))
                .unwrap_or(("closed", now()));
            let days = ((closed_at - proj.created_at).max(0) as f64) / 86400.0;
            let mut fail_reasons = Vec::new();
            for cid in &proj.cards {
                if let Some(c) = world.cards.get(cid) {
                    for r in &c.results {
                        if !r.ok && !r.quota {
                            fail_reasons.push(format!("{}: {}", c.step, r.reason));
                        }
                    }
                }
            }
            let usd = world.project_usd(&proj.slug);
            (
                BRIEF_ENDED,
                format!(
                    "Project: {}\nOutcome: {}\nDays: {:.1}\nCost: ${:.2}\nFailures ({}): {}\nNotes: {}",
                    proj.title,
                    how,
                    days,
                    usd,
                    fail_reasons.len(),
                    fail_reasons.join(" | "),
                    proj.notes.join(" ; ")
                ),
            )
        }
    };

    let sanitized = sanitize_data_block(&raw_data);
    let wrapper_overhead = tmpl.len() + "\n<data>\n\n</data>\n".len();
    let budget = MAX_BRIEF_BYTES.saturating_sub(wrapper_overhead);
    let safe_data = truncate_utf8_bytes(&sanitized, budget);
    let brief = format!("{tmpl}\n<data>\n{safe_data}\n</data>\n");
    fs::write(dir.join("brief.txt"), brief).map_err(|e| e.to_string())
}

/// Entry point for `factory _think <key>` (runs inside `factory-thought-<key>` unit).
pub fn run_thought_unit(home: &Home, key: &str) -> Result<(), String> {
    let dir = thought_dir(home, key);
    let occasion = key.split(':').next().unwrap_or("decision");
    let brief_path = dir.join("brief.txt");

    let output = match exec::hermes_words(&brief_path, "low", Duration::from_secs(300)) {
        Ok(out) if !out.timed_out && out.code == 0 => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let session = parse_session_id(&stdout, &stderr);
            let (looked_usd, _) = if session.is_empty() {
                (0.0, String::new())
            } else {
                lookup_session_cost(&session)
            };
            let usd = if looked_usd > 0.0 {
                looked_usd
            } else {
                FALLBACK_THOUGHT_USD
            };
            match parse_answer(&stdout, occasion) {
                Ok(ans) => ThoughtOutput {
                    ok: true,
                    answer: Some(ans),
                    usd,
                    session,
                    reason: String::new(),
                },
                Err(reason) => ThoughtOutput {
                    ok: false,
                    usd,
                    session,
                    reason,
                    ..Default::default()
                },
            }
        }
        _ => ThoughtOutput {
            ok: false,
            reason: "Hermes was not available".to_string(),
            ..Default::default()
        },
    };

    let target = dir.join("result.json");
    let tmp = dir.join("result.json.tmp");
    let data = serde_json::to_string_pretty(&output).map_err(|e| e.to_string())?;
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(())
}
