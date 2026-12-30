use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::exec;
use crate::sell::{self, SalesCounts};
use crate::store::{EventKind, Home, now};

/// Plain owner-facing names for watched things (section 11 / S4 A5).
pub const WATCHED_NAMES: &[(&str, &str)] = &[
    ("memory", "Memory"),
    ("builder", "Builder"),
    ("hermes", "Hermes"),
    ("status_panel", "Status Panel"),
    ("laptop_disk", "Laptop disk"),
    ("laptop_memory", "Laptop memory"),
];

pub fn watched_label(key: &str) -> &str {
    WATCHED_NAMES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or(key)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageFacts {
    pub this_week_usd: Option<f64>,
    pub last_week_usd: Option<f64>,
    pub factory_week_usd: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausedCard {
    pub title: String,
    pub board: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClockFacts {
    #[serde(default)]
    pub measured_at: i64,
    #[serde(default = "default_unknown")]
    pub builder: String,
    #[serde(default)]
    pub builder_at: Option<i64>,
    #[serde(default)]
    pub usage: Option<UsageFacts>,
    /// `None` = unknown (query failed or boards unreadable), `Some(vec)` = measured list.
    #[serde(default)]
    pub paused_earlier: Option<Vec<PausedCard>>,
    #[serde(default)]
    pub paused_earlier_at: Option<i64>,
    #[serde(default)]
    pub down_since: BTreeMap<String, i64>,
    /// Tracks consecutive high-memory (>95%) readings for Laptop memory threshold.
    #[serde(default)]
    pub high_mem_streak: u32,
    #[serde(default)]
    pub sales_counts: Option<SalesCounts>,
    #[serde(default)]
    pub sales_counts_at: Option<i64>,
    #[serde(default)]
    pub sales_counts_error: Option<String>,
}

fn default_unknown() -> String {
    "unknown".to_string()
}

impl Default for ClockFacts {
    fn default() -> Self {
        Self {
            measured_at: 0,
            builder: "unknown".to_string(),
            builder_at: None,
            usage: None,
            paused_earlier: None,
            paused_earlier_at: None,
            down_since: BTreeMap::new(),
            high_mem_streak: 0,
            sales_counts: None,
            sales_counts_at: None,
            sales_counts_error: None,
        }
    }
}

pub fn read_clock(home: &Home) -> ClockFacts {
    fs::read_to_string(home.clock_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn write_clock(home: &Home, facts: &ClockFacts) -> Result<(), String> {
    home.ensure_dirs()?;
    let path = home.clock_path();
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(facts)
        .map_err(|e| format!("failed to serialize clock.json: {e}"))?;
    fs::write(&tmp, data).map_err(|e| format!("failed to write clock.json.tmp: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("failed to rename clock.json: {e}"))?;
    Ok(())
}

/// Measured schema (S4 A1): `sessions(started_at REAL, estimated_cost_usd REAL, actual_cost_usd REAL)`.
/// Any missing table/column or SQL error exits non-zero -> `None` (never 0).
const USAGE_PY_QUERY: &str = r#"
import json, os, sqlite3, sys
db, now = sys.argv[1], float(sys.argv[2])
w1, w2 = now - 7*86400, now - 14*86400
if not os.path.exists(db): sys.exit(1)
con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
cur = con.cursor()
cost_expr = "CASE WHEN actual_cost_usd IS NOT NULL AND actual_cost_usd > 0 THEN actual_cost_usd ELSE COALESCE(estimated_cost_usd, 0.0) END"
this_w = cur.execute(f"SELECT COALESCE(SUM({cost_expr}), 0.0) FROM sessions WHERE started_at >= ?", (w1,)).fetchone()[0]
last_w = cur.execute(f"SELECT COALESCE(SUM({cost_expr}), 0.0) FROM sessions WHERE started_at >= ? AND started_at < ?", (w2, w1)).fetchone()[0]
print(json.dumps({"this_week_usd": float(this_w), "last_week_usd": float(last_w)}))
"#;

/// Measured schema (S4 A2): `~/.hermes/kanban/boards/<board>/kanban.db`, table `tasks(status, title)`.
/// Any SQL error on a board exits non-zero -> `None` (unknown).
const PAUSED_PY_QUERY: &str = r#"
import json, os, sqlite3, sys
boards_dir = sys.argv[1]
if not os.path.isdir(boards_dir): sys.exit(1)
out = []
for name in sorted(os.listdir(boards_dir)):
    if name.startswith("_"): continue
    db = os.path.join(boards_dir, name, "kanban.db")
    if not os.path.isfile(db): continue
    con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    rows = con.execute("SELECT title FROM tasks WHERE status = 'blocked' ORDER BY rowid LIMIT 50").fetchall()
    for r in rows:
        out.append({"title": str(r[0]), "board": name})
    con.close()
print(json.dumps(out))
"#;

fn hermes_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var("HOME").ok()?).join(".hermes"))
}

fn state_db_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("HERMES_STATE_DB")
        && !p.trim().is_empty()
    {
        return Some(PathBuf::from(p));
    }
    Some(hermes_dir()?.join("state.db"))
}

fn kanban_boards_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("HERMES_KANBAN_DIR")
        && !p.trim().is_empty()
    {
        return Some(PathBuf::from(p));
    }
    Some(hermes_dir()?.join("kanban").join("boards"))
}

/// Sum of `usd` in our own `result` events over the last 7 days.
pub fn factory_week_usd(home: &Home, ts: i64) -> f64 {
    let cutoff = ts - 7 * 86400;
    let Ok(events) = home.read_events() else {
        return 0.0;
    };
    events
        .iter()
        .filter(|e| e.t >= cutoff)
        .filter_map(|e| match &e.kind {
            EventKind::Result { usd, .. } | EventKind::Thought { usd, .. } => Some(*usd),
            _ => None,
        })
        // Not sum(): an empty sum is -0.0 and would show as "$-0.00".
        .fold(0.0, |total, usd| total + usd)
}

fn query_usage(home: &Home, ts: i64) -> Option<UsageFacts> {
    let db = state_db_path()?.to_string_lossy().to_string();
    let ts_str = ts.to_string();
    let out = exec::run(
        "python3",
        &["-c", USAGE_PY_QUERY, &db, &ts_str],
        None,
        Duration::from_secs(10),
        64 * 1024,
    )
    .ok()?;
    if out.timed_out || out.code != 0 {
        return None;
    }
    let val: Value = serde_json::from_slice(&out.stdout).ok()?;
    let this_week_usd = val.get("this_week_usd")?.as_f64()?;
    let last_week_usd = val.get("last_week_usd")?.as_f64()?;
    Some(UsageFacts {
        this_week_usd: Some(this_week_usd),
        last_week_usd: Some(last_week_usd),
        factory_week_usd: factory_week_usd(home, ts),
    })
}

fn query_paused_earlier() -> Option<Vec<PausedCard>> {
    let dir = kanban_boards_dir()?.to_string_lossy().to_string();
    let out = exec::run(
        "python3",
        &["-c", PAUSED_PY_QUERY, &dir],
        None,
        Duration::from_secs(10),
        64 * 1024,
    )
    .ok()?;
    if out.timed_out || out.code != 0 {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// S4 A3: fixed command `worker-ide --environment build-node status --json`.
/// Ok only when `result` says `runtime.reachable: true`.
fn check_builder() -> &'static str {
    let Ok(out) = exec::run(
        "worker-ide",
        &["--environment", "build-node", "status", "--json"],
        None,
        Duration::from_secs(15),
        64 * 1024,
    ) else {
        return "unknown";
    };
    if out.timed_out || out.code != 0 {
        return "unreachable";
    }
    let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) else {
        return "unknown";
    };
    // Measured 29 Dec 2026: {"result":{"runtime":{"reachable":true,...}}}
    match val
        .pointer("/result/runtime/reachable")
        .and_then(Value::as_bool)
    {
        Some(true) => "ok",
        Some(false) => "unreachable",
        None => "unknown",
    }
}

/// Check if laptop has a default route (`ip route show default`).
fn is_online() -> bool {
    match exec::run(
        "ip",
        &["route", "show", "default"],
        None,
        Duration::from_secs(5),
        4096,
    ) {
        Ok(out) if !out.timed_out && out.code == 0 => {
            !String::from_utf8_lossy(&out.stdout).trim().is_empty()
        }
        _ => false,
    }
}

fn http_get_json(url: &str) -> Option<Value> {
    let out = exec::run(
        "curl",
        &["-fsS", "--max-time", "5", url],
        None,
        Duration::from_secs(8),
        128 * 1024,
    )
    .ok()?;
    if out.timed_out || out.code != 0 {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

fn http_ok(url: &str) -> bool {
    matches!(
        exec::run("curl", &["-fsS", "--max-time", "5", url], None, Duration::from_secs(8), 4096),
        Ok(out) if !out.timed_out && out.code == 0
    )
}

fn update_down(down: &mut BTreeMap<String, i64>, key: &str, is_down: bool, ts: i64) {
    if is_down {
        down.entry(key.to_string()).or_insert(ts);
    } else {
        down.remove(key);
    }
}

/// Refresh slow facts (design 6.10, 11, 12, S4 A1-A5) into `clock.json`.
pub fn refresh(home: &Home) -> Result<ClockFacts, String> {
    let ts = now();
    let prev = read_clock(home);
    let usage = query_usage(home, ts);
    let online = is_online();
    let builder = if online {
        check_builder().to_string()
    } else {
        "unknown".to_string()
    };

    let mut down_since = prev.down_since;
    let mut high_mem_streak = prev.high_mem_streak;

    if online {
        update_down(&mut down_since, "builder", builder == "unreachable", ts);
        update_down(
            &mut down_since,
            "memory",
            !http_ok("http://203.0.113.63:8888/health"),
            ts,
        );
        let hermes_ok = exec::unit_is_alive("hermes-gateway");
        update_down(&mut down_since, "hermes", !hermes_ok, ts);

        if let Some(vc) = http_get_json("http://127.0.0.1:8901/api/state") {
            down_since.remove("status_panel");
            if let Some(disk_free) = vc
                .get("health")
                .and_then(|h| h.get("disk_free"))
                .and_then(|v| v.as_f64())
            {
                update_down(&mut down_since, "laptop_disk", disk_free < 10.0, ts);
            }
            if let Some(mem_pct) = vc
                .get("health")
                .and_then(|h| h.get("mem_pct"))
                .and_then(|v| v.as_f64())
            {
                if mem_pct > 95.0 {
                    high_mem_streak = high_mem_streak.saturating_add(1);
                } else {
                    high_mem_streak = 0;
                }
                update_down(&mut down_since, "laptop_memory", high_mem_streak >= 2, ts);
            }
        } else {
            update_down(&mut down_since, "status_panel", true, ts);
        }
    }

    let need_paused = prev
        .paused_earlier_at
        .map(|t| ts.saturating_sub(t) >= 3600)
        .unwrap_or(true);
    let (paused_earlier, paused_earlier_at) = if need_paused {
        (query_paused_earlier(), Some(ts))
    } else {
        (prev.paused_earlier, prev.paused_earlier_at)
    };

    let has_active_sales = home
        .load_world()
        .ok()
        .is_some_and(|w| w.projects.values().any(|p| p.sales_on));
    let need_sales = has_active_sales
        && prev
            .sales_counts_at
            .map(|t| ts.saturating_sub(t) >= 86400)
            .unwrap_or(true);
    let (sales_counts, sales_counts_at, sales_counts_error) = if need_sales {
        match sell::numbers() {
            Ok(counts) => (Some(counts), Some(ts), None),
            Err(_) => (
                prev.sales_counts,
                prev.sales_counts_at,
                Some("could not check".to_string()),
            ),
        }
    } else {
        (
            prev.sales_counts,
            prev.sales_counts_at,
            prev.sales_counts_error,
        )
    };

    let facts = ClockFacts {
        measured_at: ts,
        builder,
        builder_at: Some(ts),
        usage,
        paused_earlier,
        paused_earlier_at,
        down_since,
        high_mem_streak,
        sales_counts,
        sales_counts_at,
        sales_counts_error,
    };
    write_clock(home, &facts)?;
    Ok(facts)
}
