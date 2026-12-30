use chrono::{Datelike, Local, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const DAMAGED_RECORD_MSG: &str =
    "The factory's record is damaged. Ask Hermes: check the factory record.";

// ---------------------------------------------------------------------------
// Time & local timezone (chrono::Local)
// ---------------------------------------------------------------------------

pub fn now() -> i64 {
    if let Ok(val) = std::env::var("FACTORY_NOW")
        && let Ok(ts) = val.trim().parse::<i64>()
    {
        return ts;
    }
    Utc::now().timestamp()
}

/// Timestamp and local date `YYYY-MM-DD` of the most recent Sunday 11:00 local time <= `ts`.
pub fn last_sunday_11(ts: i64) -> Option<(i64, String)> {
    let dt = Local.timestamp_opt(ts, 0).single()?;
    let days_back = match dt.weekday().num_days_from_sunday() {
        0 if dt.hour() >= 11 => 0,
        0 => 7,
        d => i64::from(d),
    };
    let target_date = dt.date_naive() - chrono::Duration::days(days_back);
    let target_naive = target_date.and_hms_opt(11, 0, 0)?;
    let target_dt = Local
        .from_local_datetime(&target_naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&target_naive).latest())?;
    Some((
        target_dt.timestamp(),
        target_date.format("%Y-%m-%d").to_string(),
    ))
}

/// Local calendar date `YYYY-MM-DD` for an epoch timestamp.
/// For the owner's eyes, e.g. "29 Dec, 20:07".
pub fn local_day_time(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%-d %b, %H:%M").to_string())
        .unwrap_or_default()
}

pub fn local_date(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "1970-01-01".to_string())
}

// ---------------------------------------------------------------------------
// Validated types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Slug(String);

impl Slug {
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.is_empty() || s.len() > 64 || s.starts_with('-') || s.ends_with('-') {
            return Err(format!("invalid slug: {s:?}"));
        }
        if !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!("invalid slug characters: {s:?}"));
        }
        Ok(Self(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Slug {
    type Error = String;
    fn try_from(v: String) -> Result<Self, Self::Error> {
        Self::parse(&v)
    }
}

impl From<Slug> for String {
    fn from(v: Slug) -> Self {
        v.0
    }
}

impl fmt::Display for Slug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CardId(String);

impl CardId {
    pub fn parse(s: &str) -> Result<Self, String> {
        let Some((slug_part, step_part)) = s.split_once('.') else {
            return Err(format!("card id missing '.': {s:?}"));
        };
        if step_part.contains('.') {
            return Err(format!("card id has extra '.': {s:?}"));
        }
        Slug::parse(slug_part)?;
        if step_part.is_empty()
            || step_part.len() > 32
            || step_part.starts_with('-')
            || step_part.ends_with('-')
            || !step_part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!("invalid step in card id: {s:?}"));
        }
        Ok(Self(s.to_string()))
    }

    pub fn new(slug: &Slug, step: &str) -> Result<Self, String> {
        Self::parse(&format!("{slug}.{step}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn slug(&self) -> Slug {
        let (s, _) = self.0.split_once('.').expect("validated CardId has '.'");
        Slug(s.to_string())
    }

    pub fn unit_safe(&self) -> String {
        self.0.replace('.', "_")
    }
}

impl TryFrom<String> for CardId {
    type Error = String;
    fn try_from(v: String) -> Result<Self, Self::Error> {
        Self::parse(&v)
    }
}

impl From<CardId> for String {
    fn from(v: CardId) -> Self {
        v.0
    }
}

impl fmt::Display for CardId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Validated `https://` live URL: host `[A-Za-z0-9.-]` with at least one dot,
/// not `localhost` or an IP address, optional path `[A-Za-z0-9/_.~-]`, no user/port/query/quotes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LiveUrl(String);

impl LiveUrl {
    pub fn parse(s: &str) -> Result<Self, String> {
        let Some(rest) = s.strip_prefix("https://") else {
            return Err("Live address must start with https://.".to_string());
        };
        if rest.is_empty()
            || rest.contains('@')
            || rest.contains(':')
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('"')
            || rest.contains('\'')
        {
            return Err("Live address contains disallowed characters.".to_string());
        }
        let (host, path) = match rest.find('/') {
            Some(idx) => (&rest[..idx], Some(&rest[idx..])),
            None => (rest, None),
        };
        if host.is_empty()
            || !host.contains('.')
            || host.eq_ignore_ascii_case("localhost")
            || host.starts_with('.')
            || host.ends_with('.')
            || host.contains("..")
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            return Err("Live address has an invalid host.".to_string());
        }
        // Reject IPv4 addresses (all labels are digits) and labels starting/ending with '-'.
        let labels: Vec<&str> = host.split('.').collect();
        if labels
            .iter()
            .any(|l| l.is_empty() || l.starts_with('-') || l.ends_with('-'))
        {
            return Err("Live address has an invalid host label.".to_string());
        }
        if labels.iter().all(|l| l.bytes().all(|b| b.is_ascii_digit())) {
            return Err("Live address cannot be an IP address.".to_string());
        }
        if let Some(p) = path
            && !p
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'.' | b'~' | b'-'))
        {
            return Err("Live address has an invalid path.".to_string());
        }
        Ok(Self(s.to_string()))
    }
}

impl TryFrom<String> for LiveUrl {
    type Error = String;
    fn try_from(v: String) -> Result<Self, Self::Error> {
        Self::parse(&v)
    }
}

impl From<LiveUrl> for String {
    fn from(v: LiveUrl) -> Self {
        v.0
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let mut out = String::with_capacity(64);
    for b in hasher.finalize() {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn slug_from_text(text: &str, date: &str) -> Slug {
    let words: Vec<String> = text
        .split_whitespace()
        .take(4)
        .map(|w| {
            w.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .map(|c| c.to_ascii_lowercase())
                .collect::<String>()
        })
        .map(|w| w.trim_matches('-').to_string())
        .filter(|w| !w.is_empty())
        .collect();

    let mut base = words.join("-");
    if base.len() > 32 {
        base.truncate(32);
    }
    base = base.trim_matches('-').to_string();
    if base.is_empty() {
        base = "idea".to_string();
    }

    let hex4 = &sha256_hex(format!("{text}{date}").as_bytes())[..4];
    Slug::parse(&format!("{base}-{hex4}")).expect("generated slug is valid")
}

pub fn slug_piece(s: &str, max_len: usize) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    if out.len() > max_len {
        out.truncate(max_len);
    }
    out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "item".to_string()
    } else {
        out
    }
}

pub fn sanitize_text(s: &str, max_chars: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect()
}

// ---------------------------------------------------------------------------
// Home directory & paths
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Home {
    root: PathBuf,
}

impl Home {
    pub fn from_env() -> Result<Self, String> {
        if let Ok(val) = std::env::var("FACTORY_HOME")
            && !val.trim().is_empty()
        {
            return Ok(Self {
                root: PathBuf::from(val),
            });
        }
        let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
        Ok(Self {
            root: PathBuf::from(home).join(".hermes").join("factory"),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn ensure_dirs(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("failed to create {}: {e}", self.root.display()))?;
        let _ = fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700));
        for sub in ["projects", "runs", "checks", "holding"] {
            fs::create_dir_all(self.root.join(sub))
                .map_err(|e| format!("failed to create {sub}: {e}"))?;
        }
        Ok(())
    }

    pub fn events_path(&self) -> PathBuf {
        self.root.join("events.jsonl")
    }

    pub fn lock_path(&self) -> PathBuf {
        self.root.join("lock")
    }

    pub fn tick_lock_path(&self) -> PathBuf {
        self.root.join("tick.lock")
    }

    pub fn clock_path(&self) -> PathBuf {
        self.root.join("clock.json")
    }

    pub fn project_dir(&self, slug: &Slug) -> PathBuf {
        self.root.join("projects").join(slug.as_str())
    }

    pub fn run_dir(&self, card: &CardId, run: u32) -> PathBuf {
        self.root
            .join("runs")
            .join(card.as_str())
            .join(run.to_string())
    }

    pub fn holding_projects_dir(&self, date: &str) -> PathBuf {
        self.root.join("holding").join("projects").join(date)
    }

    pub fn mirofish_marker_path(&self) -> PathBuf {
        self.root.join("mirofish_on")
    }

    pub fn lock_events(&self) -> Result<File, String> {
        self.ensure_dirs()?;
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(self.lock_path())
            .map_err(|e| format!("failed to open lock: {e}"))?;
        file.lock()
            .map_err(|e| format!("failed to lock events: {e}"))?;
        Ok(file)
    }

    pub fn try_lock_tick(&self) -> Result<Option<File>, String> {
        self.ensure_dirs()?;
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(self.tick_lock_path())
            .map_err(|e| format!("failed to open tick.lock: {e}"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(format!("failed to lock tick.lock: {e}")),
        }
    }

    /// One rule for reading and appending:
    /// - Bytes after the last `\n` are ignored on read and truncated on next append.
    /// - Every complete line (terminated by `\n`) must be valid UTF-8 and valid JSON;
    ///   unknown `type` values are ignored; any damaged complete line returns `DAMAGED_RECORD_MSG`.
    pub fn read_events(&self) -> Result<Vec<Event>, String> {
        let path = self.events_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&path).map_err(|e| format!("failed to read events.jsonl: {e}"))?;
        let complete_len = match bytes.iter().rposition(|&b| b == b'\n') {
            Some(pos) => pos + 1,
            None => return Ok(Vec::new()),
        };
        let complete = std::str::from_utf8(&bytes[..complete_len])
            .map_err(|_| DAMAGED_RECORD_MSG.to_string())?;

        let mut events = Vec::new();
        for line in complete.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match parse_event_line(trimmed) {
                ParsedLine::Known(ev) => events.push(*ev),
                ParsedLine::UnknownType => {}
                ParsedLine::Invalid => return Err(DAMAGED_RECORD_MSG.to_string()),
            }
        }
        Ok(events)
    }

    pub fn append_events(&self, events: &[Event]) -> Result<(), String> {
        if events.is_empty() {
            return Ok(());
        }
        let _guard = self.lock_events()?;
        self.append_events_locked(events)
    }

    pub fn append_events_locked(&self, events: &[Event]) -> Result<(), String> {
        if events.is_empty() {
            return Ok(());
        }
        let path = self.events_path();
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("failed to open events.jsonl for append: {e}"))?;

        let bytes = fs::read(&path).map_err(|e| format!("failed to read events.jsonl: {e}"))?;
        // Only cut trailing bytes after the last newline; never cut a complete line.
        let complete_len = match bytes.iter().rposition(|&b| b == b'\n') {
            Some(pos) => pos + 1,
            None => 0,
        };
        if complete_len != bytes.len() {
            file.set_len(complete_len as u64)
                .map_err(|e| format!("failed to truncate torn line: {e}"))?;
        }
        file.seek(SeekFrom::End(0))
            .map_err(|e| format!("failed to seek events.jsonl: {e}"))?;

        let mut buf = String::new();
        for ev in events {
            let line =
                serde_json::to_string(ev).map_err(|e| format!("failed to serialize event: {e}"))?;
            buf.push_str(&line);
            buf.push('\n');
        }
        file.write_all(buf.as_bytes())
            .map_err(|e| format!("failed to write events.jsonl: {e}"))?;
        file.flush()
            .map_err(|e| format!("failed to flush events.jsonl: {e}"))?;
        file.sync_data()
            .map_err(|e| format!("failed to sync events.jsonl: {e}"))?;
        Ok(())
    }

    pub fn load_world(&self) -> Result<World, String> {
        Ok(World::replay(&self.read_events()?))
    }
}

enum ParsedLine {
    Known(Box<Event>),
    UnknownType,
    Invalid,
}

fn parse_event_line(line: &str) -> ParsedLine {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
        return ParsedLine::Invalid;
    };
    let Some(obj) = val.as_object() else {
        return ParsedLine::Invalid;
    };
    if obj.get("t").and_then(|v| v.as_i64()).is_none() {
        return ParsedLine::Invalid;
    }
    let Some(ty) = obj.get("type").and_then(|v| v.as_str()) else {
        return ParsedLine::Invalid;
    };
    match ty {
        "project" | "created" | "released" | "decided" | "undone" | "applied" | "launched"
        | "result" | "messaged" | "closed" | "cleaning" | "cleaned" | "live" | "sales"
        | "thinking" | "thought" | "note" | "paused" | "retried" | "appconnected"
        | "appdisconnected" => match serde_json::from_value::<Event>(val) {
            Ok(ev) => ParsedLine::Known(Box::new(ev)),
            Err(_) => ParsedLine::Invalid,
        },
        _ => ParsedLine::UnknownType,
    }
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    Idea,
    Experiment,
    Upkeep,
    Fix,
    Tool,
    Sell,
    Health,
}

impl ProjectKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idea => "idea",
            Self::Experiment => "experiment",
            Self::Upkeep => "upkeep",
            Self::Fix => "fix",
            Self::Tool => "tool",
            Self::Sell => "sell",
            Self::Health => "health",
        }
    }

    /// Only `idea` and `experiment` count toward `max_projects`, the 3/day limit, and 3-day pause.
    pub fn is_primary(&self) -> bool {
        matches!(self, Self::Idea | Self::Experiment)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskKind {
    Failed,
    Quota,
    Limit,
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Approve,
    Reject,
    Again,
}

impl Choice {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Reject => "reject",
            Self::Again => "again",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Tap,
    Chat,
    Brain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseHow {
    Finished,
    Rejected,
    Blocked,
}

impl CloseHow {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Rejected => "rejected",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardFields {
    #[serde(default)]
    pub advice: String,
    #[serde(default)]
    pub touches: String,
    #[serde(default)]
    pub undo: String,
    #[serde(default)]
    pub cost: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub t: i64,
    #[serde(flatten)]
    pub kind: EventKind,
}

fn default_effort() -> String {
    "low".to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum EventKind {
    Project {
        project: Slug,
        title: String,
        text: String,
        kind: ProjectKind,
        limit_usd: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<Slug>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<Slug>,
    },
    Created {
        card: CardId,
        project: Slug,
        step: String,
        lane: String,
        reserved: bool,
        title: String,
        #[serde(default)]
        fields: CardFields,
        #[serde(default)]
        after: Vec<CardId>,
        #[serde(default)]
        before: Option<CardId>,
        #[serde(default)]
        ask: Option<AskKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        list_sha: Option<String>,
    },
    Released {
        card: CardId,
        round: u32,
    },
    Decided {
        card: CardId,
        round: u32,
        choice: Choice,
        #[serde(default)]
        note: String,
        via: Via,
        #[serde(default)]
        words: String,
        apply_after: i64,
    },
    Undone {
        card: CardId,
        round: u32,
    },
    Applied {
        card: CardId,
        round: u32,
        choice: Choice,
        via: Via,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        list_sha: Option<String>,
    },
    Launched {
        card: CardId,
        run: u32,
        attempt: u32,
        #[serde(default = "default_effort")]
        effort: String,
    },
    Result {
        card: CardId,
        run: u32,
        ok: bool,
        #[serde(default)]
        quota: bool,
        #[serde(default)]
        blocked: bool,
        #[serde(default)]
        reason: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        usd: f64,
        #[serde(default)]
        session: String,
    },
    Messaged {
        reason: String,
    },
    Closed {
        project: Slug,
        how: CloseHow,
    },
    Cleaning {
        project: Slug,
        attempt: u32,
    },
    Cleaned {
        project: Slug,
        ok: bool,
        #[serde(default)]
        reason: String,
    },
    Live {
        project: Slug,
        url: LiveUrl,
    },
    Sales {
        project: Slug,
        on: bool,
    },
    Thinking {
        project: Slug,
        key: String,
    },
    Thought {
        project: Slug,
        occasion: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card: Option<CardId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        advice: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lessons: Vec<String>,
        #[serde(default)]
        usd: f64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        session: String,
        #[serde(default)]
        fallback: bool,
    },
    Note {
        project: Slug,
        text: String,
        via: Via,
    },
    Paused {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<Slug>,
        paused: bool,
        via: Via,
    },
    Retried {
        card: CardId,
        via: Via,
    },
    AppConnected {
        name: Slug,
        path: String,
    },
    AppDisconnected {
        name: Slug,
    },
}

// ---------------------------------------------------------------------------
// World & replay
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardStatus {
    Stopped,
    Done,
    Running,
    Ready,
    Waiting,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub slug: Slug,
    pub title: String,
    pub text: String,
    pub kind: ProjectKind,
    pub of: Option<Slug>,
    pub app: Option<Slug>,
    pub limit_usd: f64,
    pub last_moved_at: i64,
    pub closed: Option<(CloseHow, i64)>,
    pub cleaning_attempts: u32,
    pub last_cleaning_at: Option<i64>,
    pub cleaned: Option<(bool, String, i64)>,
    pub cards: Vec<CardId>,
    pub notes: Vec<String>,
    pub live_at: Option<(i64, usize, LiveUrl)>,
    pub sales_on: bool,
    pub paused_at: Option<i64>,
    pub pause_intervals: Vec<(i64, Option<i64>)>,
    pub thought_usd: f64,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub struct DecisionRecord {
    pub choice: Choice,
    pub note: String,
    pub via: Via,
    pub apply_after: i64,
}

#[derive(Clone, Debug)]
pub struct AppliedRecord {
    pub choice: Choice,
    pub applied_at: i64,
    pub seq: usize,
}

#[derive(Clone, Debug)]
pub struct RunLaunch {
    pub run: u32,
    pub attempt: u32,
    pub launched_at: i64,
    pub seq: usize,
}

#[derive(Clone, Debug)]
pub struct RunResult {
    pub run: u32,
    pub ok: bool,
    pub quota: bool,
    pub reason: String,
    pub usd: f64,
    pub at: i64,
    pub seq: usize,
}

#[derive(Clone, Debug)]
pub struct Card {
    pub id: CardId,
    pub project: Slug,
    pub step: String,
    pub lane: String,
    pub reserved: bool,
    pub title: String,
    pub fields: CardFields,
    pub after: Vec<CardId>,
    pub before: Option<CardId>,
    pub ask: Option<AskKind>,
    pub list_sha: Option<String>,
    pub created_at: i64,
    pub created_seq: usize,

    pub round: u32,
    pub again_count: u32,
    pub releases: HashMap<u32, i64>,
    pub first_released_at: Option<i64>,
    pub decided_by_round: HashMap<u32, DecisionRecord>,
    pub undone_rounds: HashMap<u32, i64>,
    pub applied_by_round: HashMap<u32, AppliedRecord>,

    pub launches: Vec<RunLaunch>,
    pub results: Vec<RunResult>,
}

impl Card {
    pub fn is_decision(&self) -> bool {
        self.lane == "owner"
    }

    pub fn is_mirofish_decision(&self) -> bool {
        self.is_decision() && self.step.starts_with("d-mirofish")
    }

    pub fn is_mirofish_step(&self) -> bool {
        self.lane == "mirofish"
    }

    pub fn is_broken_ask(&self) -> bool {
        matches!(self.ask, Some(AskKind::Failed))
    }

    pub fn current_decided(&self) -> Option<&DecisionRecord> {
        self.decided_by_round.get(&self.round)
    }

    pub fn current_applied(&self) -> Option<&AppliedRecord> {
        self.applied_by_round.get(&self.round)
    }

    pub fn is_released_current_round(&self) -> bool {
        self.releases.contains_key(&self.round)
    }

    pub fn current_release_time(&self) -> Option<i64> {
        self.releases.get(&self.round).copied()
    }

    pub fn latest_launch(&self) -> Option<&RunLaunch> {
        self.launches.last()
    }

    pub fn latest_result(&self) -> Option<&RunResult> {
        self.results.last()
    }

    pub fn has_result_for_run(&self, run: u32) -> bool {
        self.results.iter().any(|r| r.run == run)
    }

    pub fn next_run_number(&self) -> u32 {
        self.launches.iter().map(|l| l.run).max().unwrap_or(0) + 1
    }
}

#[derive(Clone, Debug, Default)]
pub struct World {
    pub projects: BTreeMap<Slug, Project>,
    pub cards: BTreeMap<CardId, Card>,
    pub before_index: HashMap<CardId, Vec<CardId>>,
    pub last_again_for_producer: HashMap<CardId, (i64, usize)>,
    pub last_ask_answered_for_step: HashMap<CardId, (i64, usize)>,
    pub messaged: Vec<(i64, String)>,
    pub counted_first_releases: Vec<i64>,
    pub global_paused_at: Option<i64>,
    pub global_pause_intervals: Vec<(i64, Option<i64>)>,
    pub card_advice: HashMap<CardId, String>,
    /// Hermes's advice after a failed step: for that step only.
    pub step_notes: HashMap<CardId, String>,
    pub thinking: HashMap<String, (Slug, i64)>,
    pub thoughts_done: HashMap<String, bool>,
    pub brain_retried_steps: std::collections::HashSet<CardId>,
    pub apps: BTreeMap<Slug, String>,
}

impl World {
    pub fn producer_step(decision_step: &str) -> Option<&'static str> {
        match decision_step {
            "d-worth" => Some("strategy"),
            "d-build" => Some("design"),
            "d-live" => Some("launch"),
            "d-keep" => Some("build"),
            "d-clean" => Some("u-list"),
            _ => None,
        }
    }

    pub fn replay(events: &[Event]) -> Self {
        let mut world = Self::default();
        for (seq, ev) in events.iter().enumerate() {
            world.apply_event(ev, seq);
        }
        world
    }

    fn apply_event(&mut self, ev: &Event, seq: usize) {
        match &ev.kind {
            EventKind::Project {
                project,
                title,
                text,
                kind,
                limit_usd,
                of,
                app,
            } => {
                self.projects.insert(
                    project.clone(),
                    Project {
                        slug: project.clone(),
                        title: title.clone(),
                        text: text.clone(),
                        kind: *kind,
                        of: of.clone(),
                        app: app.clone(),
                        limit_usd: *limit_usd,
                        last_moved_at: ev.t,
                        closed: None,
                        cleaning_attempts: 0,
                        last_cleaning_at: None,
                        cleaned: None,
                        cards: Vec::new(),
                        notes: Vec::new(),
                        live_at: None,
                        sales_on: false,
                        paused_at: None,
                        pause_intervals: Vec::new(),
                        thought_usd: 0.0,
                        created_at: ev.t,
                    },
                );
            }
            EventKind::Created {
                card,
                project,
                step,
                lane,
                reserved,
                title,
                fields,
                after,
                before,
                ask,
                list_sha,
            } => {
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.last_moved_at = ev.t;
                    if !proj.cards.contains(card) {
                        proj.cards.push(card.clone());
                    }
                }
                if let Some(target) = before {
                    self.before_index
                        .entry(target.clone())
                        .or_default()
                        .push(card.clone());
                }
                self.cards.insert(
                    card.clone(),
                    Card {
                        id: card.clone(),
                        project: project.clone(),
                        step: step.clone(),
                        lane: lane.clone(),
                        reserved: *reserved,
                        title: title.clone(),
                        fields: fields.clone(),
                        after: after.clone(),
                        before: before.clone(),
                        ask: *ask,
                        list_sha: list_sha.clone(),
                        created_at: ev.t,
                        created_seq: seq,
                        round: 1,
                        again_count: 0,
                        releases: HashMap::new(),
                        first_released_at: None,
                        decided_by_round: HashMap::new(),
                        undone_rounds: HashMap::new(),
                        applied_by_round: HashMap::new(),
                        launches: Vec::new(),
                        results: Vec::new(),
                    },
                );
            }
            EventKind::Released { card, round } => {
                if let Some(c) = self.cards.get_mut(card) {
                    if c.first_released_at.is_none() && *round == 1 {
                        c.first_released_at = Some(ev.t);
                        let is_primary = self
                            .projects
                            .get(&c.project)
                            .map(|p| p.kind.is_primary())
                            .unwrap_or(false);
                        if !c.is_broken_ask() && is_primary {
                            self.counted_first_releases.push(ev.t);
                        }
                    }
                    c.releases.insert(*round, ev.t);
                    if let Some(proj) = self.projects.get_mut(&c.project) {
                        proj.last_moved_at = ev.t;
                    }
                }
            }
            EventKind::Decided {
                card,
                round,
                choice,
                note,
                via,
                words: _,
                apply_after,
            } => {
                if let Some(c) = self.cards.get_mut(card) {
                    c.decided_by_round.insert(
                        *round,
                        DecisionRecord {
                            choice: *choice,
                            note: note.clone(),
                            via: *via,
                            apply_after: *apply_after,
                        },
                    );
                    if let Some(proj) = self.projects.get_mut(&c.project) {
                        proj.last_moved_at = ev.t;
                    }
                }
            }
            EventKind::Undone { card, round } => {
                if let Some(c) = self.cards.get_mut(card) {
                    c.undone_rounds.insert(*round, ev.t);
                    if c.round == *round {
                        c.round += 1;
                    }
                    if let Some(proj) = self.projects.get_mut(&c.project) {
                        proj.last_moved_at = ev.t;
                    }
                }
            }
            EventKind::Applied {
                card,
                round,
                choice,
                via: _,
                list_sha: _,
            } => {
                let mut producer_card: Option<CardId> = None;
                let mut ask_target: Option<(AskKind, Option<CardId>)> = None;
                let mut saved_note: Option<(Slug, String)> = None;

                if let Some(c) = self.cards.get_mut(card) {
                    c.applied_by_round.insert(
                        *round,
                        AppliedRecord {
                            choice: *choice,
                            applied_at: ev.t,
                            seq,
                        },
                    );
                    if let Some(dec) = c.decided_by_round.get(round)
                        && !dec.note.trim().is_empty()
                    {
                        saved_note = Some((c.project.clone(), dec.note.clone()));
                    }
                    if *choice == Choice::Again {
                        c.again_count += 1;
                        if c.ask.is_none() {
                            if let Some(prod_step) = Self::producer_step(&c.step)
                                && let Ok(pc) = CardId::new(&c.project, prod_step)
                            {
                                producer_card = Some(pc);
                            }
                            if c.round == *round {
                                c.round += 1;
                            }
                        }
                    }
                    if let Some(ask_kind) = c.ask
                        && *choice != Choice::Reject
                    {
                        ask_target = Some((ask_kind, c.before.clone()));
                    }
                    if let Some(proj) = self.projects.get_mut(&c.project) {
                        proj.last_moved_at = ev.t;
                    }
                }

                if let Some((slug, note)) = saved_note
                    && let Some(proj) = self.projects.get_mut(&slug)
                {
                    proj.notes.push(note);
                }
                if let Some(pc) = producer_card {
                    self.last_again_for_producer.insert(pc, (ev.t, seq));
                }
                if let Some((ask_kind, target)) = ask_target {
                    if let Some(target_card) = target {
                        self.last_ask_answered_for_step
                            .insert(target_card, (ev.t, seq));
                    }
                    if ask_kind == AskKind::Limit {
                        let slug = card.slug();
                        if let Some(proj) = self.projects.get_mut(&slug) {
                            proj.limit_usd += 5.0;
                        }
                    }
                }
            }
            EventKind::Launched {
                card,
                run,
                attempt,
                effort: _,
            } => {
                if let Some(c) = self.cards.get_mut(card) {
                    c.launches.push(RunLaunch {
                        run: *run,
                        attempt: *attempt,
                        launched_at: ev.t,
                        seq,
                    });
                    if let Some(proj) = self.projects.get_mut(&c.project) {
                        proj.last_moved_at = ev.t;
                    }
                }
            }
            EventKind::Result {
                card,
                run,
                ok,
                quota,
                blocked: _,
                reason,
                model: _,
                usd,
                session: _,
            } => {
                if let Some(c) = self.cards.get_mut(card) {
                    c.results.push(RunResult {
                        run: *run,
                        ok: *ok,
                        quota: *quota,
                        reason: reason.clone(),
                        usd: *usd,
                        at: ev.t,
                        seq,
                    });
                    if let Some(proj) = self.projects.get_mut(&c.project) {
                        proj.last_moved_at = ev.t;
                    }
                }
            }
            EventKind::Messaged { reason } => {
                self.messaged.push((ev.t, reason.clone()));
            }
            EventKind::Closed { project, how } => {
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.closed = Some((*how, ev.t));
                    proj.last_moved_at = ev.t;
                }
            }
            EventKind::Cleaning { project, attempt } => {
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.cleaning_attempts = proj.cleaning_attempts.max(*attempt);
                    proj.last_cleaning_at = Some(ev.t);
                }
            }
            EventKind::Cleaned {
                project,
                ok,
                reason,
            } => {
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.cleaned = Some((*ok, reason.clone(), ev.t));
                }
            }
            EventKind::Live { project, url } => {
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.live_at = Some((ev.t, seq, url.clone()));
                    proj.last_moved_at = ev.t;
                }
            }
            EventKind::Sales { project, on } => {
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.sales_on = *on;
                    proj.last_moved_at = ev.t;
                }
            }
            EventKind::Thinking { project, key } => {
                self.thinking.insert(key.clone(), (project.clone(), ev.t));
            }
            EventKind::Thought {
                project,
                occasion,
                key,
                card,
                title,
                advice,
                note,
                lessons: _,
                usd,
                session: _,
                fallback,
            } => {
                let k = key.clone().unwrap_or_else(|| match card {
                    Some(c) => format!("{occasion}:{}", c.as_str()),
                    None => format!("{occasion}:{}", project.as_str()),
                });
                self.thinking.remove(&k);
                self.thoughts_done.insert(k, *fallback);
                if let (Some(c), Some(adv)) = (card, advice) {
                    self.card_advice.insert(c.clone(), adv.clone());
                }
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.thought_usd += *usd;
                    if let Some(t) = title
                        && !t.trim().is_empty()
                    {
                        proj.title = t.clone();
                    }
                    if let Some(n) = note
                        && !n.trim().is_empty()
                    {
                        match card {
                            Some(c) if occasion == "failed" => {
                                self.step_notes.insert(c.clone(), n.clone());
                            }
                            _ => proj.notes.push(n.clone()),
                        }
                    }
                }
            }
            EventKind::Note {
                project,
                text,
                via: _,
            } => {
                if let Some(proj) = self.projects.get_mut(project) {
                    proj.notes.push(text.clone());
                    proj.last_moved_at = ev.t;
                }
            }
            EventKind::Paused {
                project,
                paused,
                via: _,
            } => match project {
                None => {
                    if *paused {
                        if self.global_paused_at.is_none() {
                            self.global_paused_at = Some(ev.t);
                            self.global_pause_intervals.push((ev.t, None));
                        }
                    } else if self.global_paused_at.take().is_some()
                        && let Some(last) = self.global_pause_intervals.last_mut()
                        && last.1.is_none()
                    {
                        last.1 = Some(ev.t);
                    }
                }
                Some(slug) => {
                    if let Some(proj) = self.projects.get_mut(slug) {
                        if *paused {
                            if proj.paused_at.is_none() {
                                proj.paused_at = Some(ev.t);
                                proj.pause_intervals.push((ev.t, None));
                            }
                        } else if proj.paused_at.take().is_some()
                            && let Some(last) = proj.pause_intervals.last_mut()
                            && last.1.is_none()
                        {
                            last.1 = Some(ev.t);
                        }
                    }
                }
            },
            EventKind::Retried { card, via } => {
                if *via == Via::Brain {
                    self.brain_retried_steps.insert(card.clone());
                }
                self.last_ask_answered_for_step
                    .insert(card.clone(), (ev.t, seq));
                if let Some(proj) = self.projects.get_mut(&card.slug()) {
                    proj.last_moved_at = ev.t;
                }
            }
            EventKind::AppConnected { name, path } => {
                self.apps.insert(name.clone(), path.clone());
            }
            EventKind::AppDisconnected { name } => {
                self.apps.remove(name);
            }
        }
    }

    pub fn done_time(&self, card_id: &CardId) -> Option<(i64, usize)> {
        let card = self.cards.get(card_id)?;
        let proj = self.projects.get(&card.project)?;
        if proj.closed.is_some() {
            return None;
        }
        if card.is_decision() {
            if let Some(app) = card.current_applied() {
                if card.ask.is_some() {
                    if app.choice != Choice::Reject {
                        return Some((app.applied_at, app.seq));
                    }
                } else if app.choice == Choice::Approve
                    || (card.is_mirofish_decision() && app.choice == Choice::Reject)
                {
                    return Some((app.applied_at, app.seq));
                }
            }
            return None;
        }

        if card.is_mirofish_step() {
            for dep_id in &card.after {
                if let Some(dep) = self.cards.get(dep_id)
                    && dep.is_mirofish_decision()
                    && let Some(app) = dep.current_applied()
                    && app.choice == Choice::Reject
                {
                    return Some((app.applied_at, app.seq));
                }
            }
        }

        let last_res = card.latest_result()?;
        if !last_res.ok {
            return None;
        }
        let launch = card.launches.iter().rfind(|l| l.run == last_res.run)?;
        let launch_pos = (launch.launched_at, launch.seq);

        for dep_id in &card.after {
            let dep_done = self.done_time(dep_id)?;
            if launch_pos <= dep_done {
                return None;
            }
        }
        if let Some(&again_pos) = self.last_again_for_producer.get(card_id)
            && launch_pos <= again_pos
        {
            return None;
        }
        // Section 12: a new `live` event starts `smoke` again.
        if card.step == "smoke" {
            let (lt, lseq, _) = proj.live_at.as_ref()?;
            if launch_pos <= (*lt, *lseq) {
                return None;
            }
        }

        Some((last_res.at, last_res.seq))
    }

    /// Single pure function computing card status. Used by `state`, `decide`, and `tick`.
    pub fn status(&self, card_id: &CardId, _now: i64) -> CardStatus {
        let Some(card) = self.cards.get(card_id) else {
            return CardStatus::Stopped;
        };
        let Some(proj) = self.projects.get(&card.project) else {
            return CardStatus::Stopped;
        };

        // 1. Stopped
        if proj.closed.is_some() {
            return CardStatus::Stopped;
        }

        // 2. Done
        if self.done_time(card_id).is_some() {
            return CardStatus::Done;
        }

        // 3. Running
        if let Some(launch) = card.latest_launch()
            && !card.has_result_for_run(launch.run)
        {
            return CardStatus::Running;
        }

        // 4. Ready (section 12: `smoke` is waiting until a `live` event exists)
        if card.step == "smoke" && proj.live_at.is_none() {
            return CardStatus::Waiting;
        }
        let all_after_done = card.after.iter().all(|dep| self.done_time(dep).is_some());
        let all_before_done = self
            .before_index
            .get(card_id)
            .map(|list| list.iter().all(|b| self.done_time(b).is_some()))
            .unwrap_or(true);
        if all_after_done && all_before_done {
            return CardStatus::Ready;
        }

        // 5. Waiting
        CardStatus::Waiting
    }

    pub fn has_pending_reject(&self, slug: &Slug) -> bool {
        let Some(proj) = self.projects.get(slug) else {
            return false;
        };
        proj.cards.iter().any(|cid| {
            self.cards.get(cid).is_some_and(|c| {
                c.is_decision()
                    && !c.is_mirofish_decision()
                    && c.current_decided()
                        .is_some_and(|d| d.choice == Choice::Reject)
                    && c.current_applied().is_none()
                    && !c.undone_rounds.contains_key(&c.round)
            })
        })
    }

    pub fn finished_project_count(&self) -> usize {
        self.projects
            .values()
            .filter(|p| p.kind.is_primary() && matches!(p.closed, Some((CloseHow::Finished, _))))
            .count()
    }

    pub fn max_projects(&self) -> usize {
        if self.finished_project_count() >= 2 {
            3
        } else {
            1
        }
    }

    pub fn project_usd(&self, slug: &Slug) -> f64 {
        let Some(proj) = self.projects.get(slug) else {
            return 0.0;
        };
        let step_usd: f64 = proj
            .cards
            .iter()
            .filter_map(|cid| self.cards.get(cid))
            .flat_map(|c| c.results.iter())
            .map(|r| r.usd)
            .sum();
        step_usd + proj.thought_usd
    }

    /// Union of project and global pause intervals clipped to `[from, to]`.
    pub fn paused_between(&self, proj: &Project, from: i64, to: i64) -> i64 {
        if to <= from {
            return 0;
        }
        let mut clipped: Vec<(i64, i64)> = Vec::new();
        for &(s, e_opt) in proj
            .pause_intervals
            .iter()
            .chain(self.global_pause_intervals.iter())
        {
            let e = e_opt.unwrap_or(to);
            let a = s.max(from);
            let b = e.min(to);
            if b > a {
                clipped.push((a, b));
            }
        }
        if clipped.is_empty() {
            return 0;
        }
        clipped.sort_unstable();
        let mut total = 0i64;
        let (mut cur_s, mut cur_e) = clipped[0];
        for (s, e) in clipped.into_iter().skip(1) {
            if s <= cur_e {
                cur_e = cur_e.max(e);
            } else {
                total += cur_e - cur_s;
                cur_s = s;
                cur_e = e;
            }
        }
        total + (cur_e - cur_s)
    }

    pub fn failures_since_ask(&self, card_id: &CardId) -> usize {
        let Some(card) = self.cards.get(card_id) else {
            return 0;
        };
        let cutoff = self.last_ask_answered_for_step.get(card_id).copied();
        card.results
            .iter()
            .filter(|r| !r.ok && !r.quota)
            .filter(|r| cutoff.map(|c| (r.at, r.seq) > c).unwrap_or(true))
            .count()
    }

    pub fn quota_since_ask(&self, card_id: &CardId) -> usize {
        let Some(card) = self.cards.get(card_id) else {
            return 0;
        };
        let cutoff = self.last_ask_answered_for_step.get(card_id).copied();
        card.results
            .iter()
            .filter(|r| !r.ok && r.quota)
            .filter(|r| cutoff.map(|c| (r.at, r.seq) > c).unwrap_or(true))
            .count()
    }

    pub fn has_open_ask_for(&self, target_step: &CardId, now: i64) -> bool {
        self.cards.values().any(|c| {
            c.ask.is_some()
                && c.before.as_ref() == Some(target_step)
                && !matches!(
                    self.status(&c.id, now),
                    CardStatus::Done | CardStatus::Stopped
                )
        })
    }

    pub fn has_open_idle_ask(&self, slug: &Slug, now: i64) -> bool {
        self.cards.values().any(|c| {
            c.project == *slug
                && c.ask == Some(AskKind::Idle)
                && !matches!(
                    self.status(&c.id, now),
                    CardStatus::Done | CardStatus::Stopped
                )
        })
    }

    /// Directions for one step: the project's, then the advice for this step.
    pub fn notes_for(&self, card: &CardId) -> Vec<String> {
        let mut notes = self
            .projects
            .get(&card.slug())
            .map(|p| p.notes.clone())
            .unwrap_or_default();
        notes.extend(self.step_notes.get(card).cloned());
        notes
    }

    pub fn effective_advice<'a>(&'a self, card: &'a Card) -> &'a str {
        self.card_advice
            .get(&card.id)
            .map(|s| s.as_str())
            .unwrap_or(card.fields.advice.as_str())
    }

    pub fn card_hash(&self, card: &Card, finding: &str) -> String {
        let list_sha = card.list_sha.as_deref().unwrap_or("");
        let advice = self.effective_advice(card);
        let payload = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            card.round,
            card.title,
            advice,
            card.fields.touches,
            card.fields.undo,
            card.fields.cost,
            finding,
            list_sha
        );
        sha256_hex(payload.as_bytes())
    }
}

#[cfg(test)]
mod note_tests {
    use super::*;

    #[test]
    fn advice_for_a_failed_step_stays_with_that_step() {
        let lines = [
            r#"{"t":1,"type":"project","project":"shop-1a2b","title":"x","text":"x","kind":"idea","limit_usd":5.0}"#,
            r#"{"t":2,"type":"note","project":"shop-1a2b","text":"for all","via":"chat"}"#,
            r#"{"t":3,"type":"thought","project":"shop-1a2b","occasion":"failed","key":"failed:shop-1a2b.design:2","card":"shop-1a2b.design","note":"shorten it","usd":0.0,"session":"","fallback":false}"#,
        ];
        let events: Vec<Event> = lines
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let world = World::replay(&events);
        let notes = |c: &str| world.notes_for(&CardId::parse(c).unwrap());
        assert_eq!(notes("shop-1a2b.design"), ["for all", "shorten it"]);
        assert_eq!(notes("shop-1a2b.build"), ["for all"]);
    }
}
