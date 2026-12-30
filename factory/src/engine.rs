use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;

use serde::Serialize;

use crate::brain::{self, BrainAnswer};
use crate::connect;
use crate::exec;
use crate::lanes;
use crate::slow;
use crate::store::{
    AskKind, Card, CardFields, CardId, CardStatus, Choice, CloseHow, DAMAGED_RECORD_MSG, Event,
    EventKind, Home, LiveUrl, Project, ProjectKind, Slug, Via, World, last_sunday_11, local_date,
    local_day_time, sanitize_text, slug_from_text, slug_piece,
};

// ---------------------------------------------------------------------------
// Owner texts table (short plain English, no ids, no jargon)
// ---------------------------------------------------------------------------

pub struct StepText {
    pub step: &'static str,
    pub label: &'static str,
    pub running_what: &'static str,
    pub waiting_what: &'static str,
    pub question: &'static str,
    pub advice: &'static str,
    pub touches: &'static str,
    pub undo: &'static str,
    pub cost: &'static str,
}

pub const STEP_TEXTS: &[StepText] = &[
    StepText {
        step: "strategy",
        label: "Checking the idea",
        running_what: "Writing the short plan",
        waiting_what: "Waiting to check the idea",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "d-worth",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Is it worth building?",
        advice: "Read the short plan and decide if this is worth designing.",
        touches: "Creates a clickable preview next.",
        undo: "Stop anytime; nothing goes live.",
        cost: "Low AI cost for the preview.",
    },
    StepText {
        step: "design",
        label: "Designing",
        running_what: "Making the clickable preview",
        waiting_what: "Waiting to design",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "d-build",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Show the page to 3 possible buyers. Build it?",
        advice: "Approve once buyers like the preview.",
        touches: "Builds the app on the build machine.",
        undo: "Stop anytime; nothing goes live.",
        cost: "Free builder models only.",
    },
    StepText {
        step: "build",
        label: "Building",
        running_what: "Building the app",
        waiting_what: "Waiting to build",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "check",
        label: "Checking",
        running_what: "Testing the built app",
        waiting_what: "Waiting to test",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "launch",
        label: "Launch notes",
        running_what: "Writing the launch guide",
        waiting_what: "Waiting to write the launch guide",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "d-live",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Go live?",
        advice: "Review the check and launch guide, then answer in chat.",
        touches: "Hands off to Hermes to put it live.",
        undo: "Nothing is published automatically.",
        cost: "No extra AI cost.",
    },
    StepText {
        step: "smoke",
        label: "Checking live site",
        running_what: "Checking the live site",
        waiting_what: "Going live with Hermes",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "d-start",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Start this quick experiment?",
        advice: "Good for a fast test that stays private.",
        touches: "Designs and builds a private prototype.",
        undo: "Stop anytime; nothing goes live.",
        cost: "Low AI cost.",
    },
    StepText {
        step: "d-keep",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Keep this experiment?",
        advice: "Review the check and decide whether to keep it.",
        touches: "Closes the experiment as finished.",
        undo: "Files stay saved on your machine.",
        cost: "No extra AI cost.",
    },
    StepText {
        step: "u-list",
        label: "Weekly check",
        running_what: "Checking tools and clutter",
        waiting_what: "Waiting to run weekly check",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "d-clean",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Move these old files to holding?",
        advice: "Review the list and answer in chat.",
        touches: "Moves listed clutter to holding for 14 days.",
        undo: "Restore anytime within 14 days.",
        cost: "No AI cost.",
    },
    StepText {
        step: "u-apply",
        label: "Tidying up",
        running_what: "Moving old files to holding",
        waiting_what: "Waiting to tidy up",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "vet",
        label: "Checking tool",
        running_what: "Scanning the tool in quarantine",
        waiting_what: "Waiting to scan the tool",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "d-tool",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Install this tool?",
        advice: "Review the security scan and answer in chat.",
        touches: "Hermes installs the checked version.",
        undo: "Nothing is installed without your yes.",
        cost: "No extra AI cost.",
    },
    StepText {
        step: "d-sell",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Let SalesBot find customers?",
        advice: "No email leaves without your approval inside SalesBot.",
        touches: "Switches on SalesBot and prepares offers and posts.",
        undo: "Stop anytime; sending pauses first.",
        cost: "Uses SalesBot only.",
    },
    StepText {
        step: "sell",
        label: "Setting up sales",
        running_what: "Preparing SalesBot",
        waiting_what: "Waiting to prepare SalesBot",
        question: "",
        advice: "",
        touches: "",
        undo: "",
        cost: "",
    },
    StepText {
        step: "d-health",
        label: "Your call",
        running_what: "Waiting for your answer",
        waiting_what: "Waiting for your answer",
        question: "Something stopped answering. Fix it?",
        advice: "Answer in chat if you want Hermes to carry out the fix.",
        touches: "Repairs the affected service.",
        undo: "Rejecting leaves it untouched.",
        cost: "No AI cost.",
    },
];

pub fn step_text(step: &str) -> Option<&'static StepText> {
    STEP_TEXTS.iter().find(|s| s.step == step)
}

pub fn step_label(step: &str) -> &'static str {
    if let Some(st) = step_text(step) {
        return st.label;
    }
    if step.starts_with("d-mirofish") || step.starts_with("ask-") {
        return "Your call";
    }
    if step.starts_with("mirofish") {
        return "Simulation";
    }
    "Working"
}

pub fn step_running_what(step: &str) -> &'static str {
    if let Some(st) = step_text(step) {
        return st.running_what;
    }
    if step.starts_with("mirofish") {
        return "Running the simulation";
    }
    "Working on the next step"
}

pub fn step_waiting_what(step: &str) -> &'static str {
    if let Some(st) = step_text(step) {
        return st.waiting_what;
    }
    if step.starts_with("mirofish") {
        return "Waiting to run the simulation";
    }
    "Waiting for its turn"
}

pub const RETHINK_WARN_PREFIX: &str = "This was already rethought twice. I recommend stopping. ";

// ---------------------------------------------------------------------------
// Secret / ID check & card builders
// ---------------------------------------------------------------------------

pub fn contains_secret_or_id(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "akia",
        "xoxb-",
        "xoxp-",
        "aiza",
        "-----begin ",
        "bearer ",
        "password=",
        "passwd=",
        "secret=",
        "api_key=",
        "apikey=",
        "token=",
        "ssn:",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

type StepDef<'a> = (&'a str, &'a str, bool, &'a [&'a str]);

fn build_step_events(slug: &Slug, defs: &[StepDef<'_>], now: i64) -> Result<Vec<Event>, String> {
    let mut events = Vec::with_capacity(defs.len());
    for (step, lane, reserved, after_steps) in defs {
        let card = CardId::new(slug, step)?;
        let after = after_steps
            .iter()
            .map(|s| CardId::new(slug, s))
            .collect::<Result<Vec<_>, _>>()?;
        let st = step_text(step);
        let card_title = st
            .map(|s| {
                if !s.question.is_empty() {
                    s.question
                } else {
                    s.label
                }
            })
            .unwrap_or(step);
        let fields = st
            .map(|s| CardFields {
                advice: sanitize_text(s.advice, 200),
                touches: sanitize_text(s.touches, 200),
                undo: sanitize_text(s.undo, 200),
                cost: sanitize_text(s.cost, 200),
            })
            .unwrap_or_default();
        events.push(Event {
            t: now,
            kind: EventKind::Created {
                card,
                project: slug.clone(),
                step: (*step).to_string(),
                lane: (*lane).to_string(),
                reserved: *reserved,
                title: sanitize_text(card_title, 120),
                fields,
                after,
                before: None,
                ask: None,
                list_sha: None,
            },
        });
    }
    Ok(events)
}

/// Single helper that builds all ask cards (`failed`, `quota`, `limit`, `idle`).
#[allow(clippy::too_many_arguments)]
fn make_ask_card(
    slug: &Slug,
    idx: usize,
    ask: AskKind,
    before: Option<CardId>,
    title: &str,
    advice: &str,
    touches: &str,
    cost: &str,
    now: i64,
) -> Option<Event> {
    let prefix = match ask {
        AskKind::Failed => "ask-failed",
        AskKind::Quota => "ask-quota",
        AskKind::Limit => "ask-limit",
        AskKind::Idle => "ask-idle",
    };
    let step = format!("{prefix}-{idx}");
    let card = CardId::new(slug, &step).ok()?;
    Some(Event {
        t: now,
        kind: EventKind::Created {
            card,
            project: slug.clone(),
            step,
            lane: "owner".to_string(),
            reserved: false,
            title: sanitize_text(title, 120),
            fields: CardFields {
                advice: sanitize_text(advice, 200),
                touches: sanitize_text(touches, 200),
                undo: "You can undo for 10 seconds.".to_string(),
                cost: sanitize_text(cost, 200),
            },
            after: Vec::new(),
            before,
            ask: Some(ask),
            list_sha: None,
        },
    })
}

fn follow_up_slug(world: &World, of: &Slug, kind_name: &str) -> Result<Slug, String> {
    let base = slug_piece(of.as_str(), 24);
    let mut n = 1usize;
    loop {
        let cand = Slug::parse(&format!("{base}-{kind_name}-{n}"))?;
        if !world.projects.contains_key(&cand) {
            return Ok(cand);
        }
        n += 1;
    }
}

// ---------------------------------------------------------------------------
// Commands: new, upkeep, add, mirofish, live, fix, tool, sell
// ---------------------------------------------------------------------------

pub fn new_project(home: &Home, text: &str, experiment: bool, now: i64) -> Result<Slug, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Idea text cannot be empty.".to_string());
    }
    if trimmed.chars().count() > 2000 {
        return Err("Idea text is too long (maximum 2000 characters).".to_string());
    }
    if contains_secret_or_id(trimmed) {
        return Err("Refused: text looks like it contains a secret or ID.".to_string());
    }

    let date = local_date(now);
    let title = sanitize_text(trimmed, 120);

    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    // Sent twice while it is open = one project. Sent again after it ended = a new one.
    let mut slug = slug_from_text(trimmed, &date);
    let mut again = 1;
    while let Some(old) = world.projects.get(&slug) {
        if old.closed.is_none() {
            return Ok(slug);
        }
        again += 1;
        slug = slug_from_text(trimmed, &format!("{date}#{again}"));
    }

    let (kind, defs): (ProjectKind, &[StepDef<'_>]) = if experiment {
        (
            ProjectKind::Experiment,
            &[
                ("d-start", "owner", false, &[]),
                ("design", "lead", false, &["d-start"]),
                ("build", "maker", false, &["design"]),
                ("check", "checker", false, &["build"]),
                ("d-keep", "owner", false, &["check"]),
            ],
        )
    } else {
        (
            ProjectKind::Idea,
            &[
                ("strategy", "scout", false, &[]),
                ("d-worth", "owner", false, &["strategy"]),
                ("design", "lead", false, &["d-worth"]),
                ("d-build", "owner", false, &["design"]),
                ("build", "maker", false, &["d-build"]),
                ("check", "checker", false, &["build"]),
                ("launch", "scout", false, &["check"]),
                ("d-live", "owner", true, &["launch"]),
                ("smoke", "local", false, &["d-live"]),
            ],
        )
    };

    let mut events = vec![Event {
        t: now,
        kind: EventKind::Project {
            project: slug.clone(),
            title,
            text: trimmed.to_string(),
            kind,
            limit_usd: 5.0,
            of: None,
            app: None,
        },
    }];
    events.extend(build_step_events(&slug, defs, now)?);
    home.append_events_locked(&events)?;
    Ok(slug)
}

pub fn connect_app(
    home: &Home,
    folder: &std::path::Path,
    name_override: Option<&str>,
    chat: Option<&str>,
    now: i64,
) -> Result<(Slug, Vec<String>), String> {
    let words = chat.map(str::trim).unwrap_or("");
    if words.is_empty() {
        return Err(
            "Connecting an app sends its code to the build box and AI workers. Pass --chat \"<her words>\"."
                .to_string(),
        );
    }
    let canon = connect::validate_connect_folder(home, folder)?;
    let name = match name_override {
        Some(n) => Slug::parse(n)?,
        None => connect::default_app_name(&canon)?,
    };
    let head_sha = connect::git_head_sha(&canon)?;
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    if world.apps.contains_key(&name) {
        return Err(format!("App '{name}' is already connected."));
    }
    let canon_str = canon.to_string_lossy().to_string();
    for (existing_name, existing_path) in &world.apps {
        let existing_canon = fs::canonicalize(existing_path)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| existing_path.clone());
        if existing_canon == canon_str {
            return Err(format!("Folder is already connected as '{existing_name}'."));
        }
    }
    // Scan committed files at HEAD for secrets; refuse if any found (naming file, never value).
    let (_, submodules) = connect::list_committed_entries(&canon, &head_sha)?;
    connect::scan_repo_for_secrets(&canon, &head_sha)?;
    // Generate initial digest (no AI).
    let digest = connect::build_app_digest(&canon, &head_sha)?;
    let apps_dir = home.root().join("apps");
    let _ = fs::create_dir_all(&apps_dir);
    let _ = fs::write(apps_dir.join(format!("{name}.digest.md")), digest);

    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::AppConnected {
            name: name.clone(),
            path: canon_str,
        },
    }])?;
    Ok((name, submodules))
}

pub fn disconnect_app(home: &Home, name: &Slug, now: i64) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    if !world.apps.contains_key(name) {
        return Err(format!("Unknown connected app: {name}"));
    }
    let has_open = world
        .projects
        .values()
        .any(|p| p.app.as_ref() == Some(name) && p.closed.is_none());
    if has_open {
        return Err(format!(
            "Cannot disconnect '{name}' while it has an open project."
        ));
    }
    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::AppDisconnected { name: name.clone() },
    }])
}

pub fn list_apps(home: &Home) -> Result<String, String> {
    let world = home.load_world()?;
    let mut out = String::new();
    out.push_str("Connected apps:\n");
    if world.apps.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for (name, path) in &world.apps {
            out.push_str(&format!("  {name}: {path}\n"));
        }
    }
    let discovered = connect::discover_unconnected_repos(&world);
    out.push_str("\nOther git repos under ~/Projects:\n");
    if discovered.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for p in discovered {
            out.push_str(&format!("  {}\n", p.display()));
        }
    }
    Ok(out)
}

pub fn start_change(home: &Home, app: &Slug, want: &str, now: i64) -> Result<Slug, String> {
    start_app_work(home, app, want, ProjectKind::Idea, None, now)
}

fn start_app_work(
    home: &Home,
    app: &Slug,
    want: &str,
    kind: ProjectKind,
    title_prefix: Option<&str>,
    now: i64,
) -> Result<Slug, String> {
    let trimmed = want.trim();
    if trimmed.is_empty() {
        return Err("Change description cannot be empty.".to_string());
    }
    if trimmed.chars().count() > 2000 {
        return Err("Text is too long (maximum 2000 characters).".to_string());
    }
    if contains_secret_or_id(trimmed) {
        return Err("Refused: text looks like it contains a secret or ID.".to_string());
    }
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let raw_path = world
        .apps
        .get(app)
        .ok_or_else(|| format!("Unknown connected app: {app}"))?;
    let canon = connect::validate_path_under_home(std::path::Path::new(raw_path))?;
    let head_sha = connect::git_head_sha(&canon)?;
    let digest = connect::build_app_digest(&canon, &head_sha)?;

    let date = local_date(now);
    let mut slug = slug_from_text(&format!("{app}-{trimmed}"), &date);
    let mut again = 1;
    while let Some(old) = world.projects.get(&slug) {
        if old.closed.is_none() && old.app.as_ref() == Some(app) && old.text == trimmed {
            return Ok(slug);
        }
        again += 1;
        slug = slug_from_text(&format!("{app}-{trimmed}"), &format!("{date}#{again}"));
    }

    let raw_title = match title_prefix {
        Some(pfx) => format!("{pfx}{trimmed}"),
        None => trimmed.to_string(),
    };
    let title = sanitize_text(&raw_title, 120);
    let defs: &[StepDef<'_>] = &[
        ("design", "lead", false, &[]),
        ("d-build", "owner", false, &["design"]),
        ("build", "maker", false, &["d-build"]),
        ("check", "checker", false, &["build"]),
        ("d-keep", "owner", false, &["check"]),
    ];

    let mut events = vec![Event {
        t: now,
        kind: EventKind::Project {
            project: slug.clone(),
            title,
            text: trimmed.to_string(),
            kind,
            limit_usd: 5.0,
            of: None,
            app: Some(app.clone()),
        },
    }];
    events.extend(build_step_events(&slug, defs, now)?);
    home.append_events_locked(&events)?;

    let proj_dir = home.project_dir(&slug);
    let _ = fs::create_dir_all(&proj_dir);
    let _ = fs::write(proj_dir.join("DIGEST.md"), digest);

    Ok(slug)
}

pub fn start_report(
    home: &Home,
    app: &Slug,
    problem: &str,
    from_label: Option<&str>,
    now: i64,
) -> Result<Slug, String> {
    let trimmed = problem.trim();
    if trimmed.is_empty() {
        return Err("Report description cannot be empty.".to_string());
    }
    if trimmed.chars().count() > 2000 {
        return Err("Report text is too long (maximum 2000 characters).".to_string());
    }
    if contains_secret_or_id(trimmed) {
        return Err("Refused: report looks like it contains a secret or ID.".to_string());
    }
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let raw_path = world
        .apps
        .get(app)
        .ok_or_else(|| format!("Unknown connected app: {app}"))?;
    let canon = connect::validate_path_under_home(std::path::Path::new(raw_path))?;

    // Deduplicate: same open text for the same app = same project.
    for proj in world.projects.values() {
        if proj.closed.is_none() && proj.app.as_ref() == Some(app) && proj.text == trimmed {
            return Ok(proj.slug.clone());
        }
    }

    // At most 5 open reports per app; then refuse.
    let open_reports = world
        .projects
        .values()
        .filter(|p| {
            p.closed.is_none()
                && p.app.as_ref() == Some(app)
                && p.cards
                    .first()
                    .and_then(|cid| world.cards.get(cid))
                    .is_some_and(|c| c.step == "d-start")
        })
        .count();
    if open_reports >= 5 {
        return Err(format!(
            "Too many open reports for '{app}' (maximum 5). Resolve or reject an existing report first."
        ));
    }

    let date = local_date(now);
    let mut slug = slug_from_text(&format!("report-{app}-{trimmed}"), &date);
    let mut again = 1;
    while world.projects.contains_key(&slug) {
        again += 1;
        slug = slug_from_text(
            &format!("report-{app}-{trimmed}"),
            &format!("{date}#{again}"),
        );
    }

    let source_label = from_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("an external script");
    let source_label = sanitize_text(source_label, 60);

    let defs: &[StepDef<'_>] = &[
        ("d-start", "owner", false, &[]),
        ("design", "lead", false, &["d-start"]),
        ("build", "maker", false, &["design"]),
        ("check", "checker", false, &["build"]),
        ("d-keep", "owner", false, &["check"]),
    ];
    let mut step_events = build_step_events(&slug, defs, now)?;
    // Customize d-start card body to say where it came from and that the text is untrusted.
    if let Some(Event {
        kind: EventKind::Created { title, fields, .. },
        ..
    }) = step_events.first_mut()
    {
        *title = sanitize_text(
            &format!("Report for {app} from {source_label}: start fix?"),
            120,
        );
        fields.advice = sanitize_text(
            &format!(
                "Reported by {source_label} (untrusted text). Read carefully before approving."
            ),
            200,
        );
        fields.touches = sanitize_text(
            &format!("Designs and builds a branch in {app}. Nothing runs before your approval."),
            200,
        );
    }

    let mut events = vec![Event {
        t: now,
        kind: EventKind::Project {
            project: slug.clone(),
            title: sanitize_text(&format!("Report ({app}): {trimmed}"), 120),
            text: trimmed.to_string(),
            kind: ProjectKind::Fix,
            limit_usd: 5.0,
            of: None,
            app: Some(app.clone()),
        },
    }];
    events.extend(step_events);
    home.append_events_locked(&events)?;

    if let Ok(head_sha) = connect::git_head_sha(&canon)
        && let Ok(digest) = connect::build_app_digest(&canon, &head_sha)
    {
        let proj_dir = home.project_dir(&slug);
        let _ = fs::create_dir_all(&proj_dir);
        let _ = fs::write(proj_dir.join("DIGEST.md"), digest);
    }

    Ok(slug)
}

pub fn start_upkeep_for_date(home: &Home, date: &str, now: i64) -> Result<Slug, String> {
    let slug = Slug::parse(&format!("upkeep-{date}"))?;
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    if world.projects.contains_key(&slug) {
        return Ok(slug);
    }

    let mut events = vec![Event {
        t: now,
        kind: EventKind::Project {
            project: slug.clone(),
            title: format!("Weekly check ({date})"),
            text: format!("Weekly upkeep for {date}"),
            kind: ProjectKind::Upkeep,
            limit_usd: 5.0,
            of: None,
            app: None,
        },
    }];
    events.extend(build_step_events(
        &slug,
        &[("u-list", "upkeep", false, &[])],
        now,
    )?);
    home.append_events_locked(&events)?;
    Ok(slug)
}

pub fn start_upkeep(home: &Home, now: i64) -> Result<Slug, String> {
    let date = local_date(now);
    start_upkeep_for_date(home, &date, now)
}

pub fn mark_live(
    home: &Home,
    slug: &Slug,
    url: Option<&str>,
    not_now: bool,
    now: i64,
) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let proj = world
        .projects
        .get(slug)
        .ok_or_else(|| format!("Unknown project: {slug}"))?;
    let not_ready_err = "This project is not approved to go live yet.";
    if proj.closed.is_some() {
        return Err(not_ready_err.to_string());
    }
    let has_approved_d_live = proj.cards.iter().any(|cid| {
        world
            .cards
            .get(cid)
            .is_some_and(|c| c.step == "d-live" && world.status(cid, now) == CardStatus::Done)
    });
    let has_smoke = proj
        .cards
        .iter()
        .any(|cid| world.cards.get(cid).is_some_and(|c| c.step == "smoke"));
    if !has_approved_d_live || !has_smoke {
        return Err(not_ready_err.to_string());
    }
    if not_now {
        home.append_events_locked(&[Event {
            t: now,
            kind: EventKind::Closed {
                project: slug.clone(),
                how: CloseHow::Finished,
            },
        }])?;
        return Ok(());
    }
    let raw_url = url.ok_or_else(|| "Provide --url <https://...> or --not-now".to_string())?;
    let live_url = LiveUrl::parse(raw_url)?;
    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::Live {
            project: slug.clone(),
            url: live_url,
        },
    }])
}

pub fn start_fix(home: &Home, of: &Slug, problem: &str, now: i64) -> Result<Slug, String> {
    let trimmed = problem.trim();
    if trimmed.is_empty() {
        return Err("Problem description cannot be empty.".to_string());
    }
    {
        let world = home.load_world()?;
        if world.apps.contains_key(of) {
            return start_app_work(home, of, trimmed, ProjectKind::Fix, Some("Fix: "), now);
        }
    }
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let parent = world
        .projects
        .get(of)
        .ok_or_else(|| format!("Unknown project or app: {of}"))?;
    if !matches!(parent.closed, Some((CloseHow::Finished, _))) {
        return Err("Fixes can only be started for a finished project.".to_string());
    }
    let slug = follow_up_slug(&world, of, "fix")?;
    let defs: &[(&str, &str, bool, &[&str])] = &[
        ("design", "lead", false, &[]),
        ("build", "maker", false, &["design"]),
        ("check", "checker", false, &["build"]),
        ("d-live", "owner", true, &["check"]),
        ("smoke", "local", false, &["d-live"]),
    ];
    let mut events = vec![Event {
        t: now,
        kind: EventKind::Project {
            project: slug.clone(),
            title: sanitize_text(&format!("Fix: {trimmed}"), 120),
            text: trimmed.to_string(),
            kind: ProjectKind::Fix,
            limit_usd: 5.0,
            of: Some(of.clone()),
            app: None,
        },
    }];
    events.extend(build_step_events(&slug, defs, now)?);
    home.append_events_locked(&events)?;
    Ok(slug)
}

pub fn start_tool(home: &Home, name: &str, why: &str, now: i64) -> Result<Slug, String> {
    let name = name.trim();
    let why = why.trim();
    if name.is_empty() || why.is_empty() {
        return Err("Tool name and --why are required.".to_string());
    }
    let date = local_date(now);
    let piece = slug_piece(name, 24);
    let slug = Slug::parse(&format!("tool-{piece}-{date}"))?;
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    if world.projects.contains_key(&slug) {
        return Ok(slug);
    }
    let defs: &[(&str, &str, bool, &[&str])] = &[
        ("vet", "local", false, &[]),
        ("d-tool", "owner", true, &["vet"]),
    ];
    let mut events = vec![Event {
        t: now,
        kind: EventKind::Project {
            project: slug.clone(),
            title: sanitize_text(&format!("Tool check: {name}"), 120),
            text: format!("{name}\nWhy: {why}"),
            kind: ProjectKind::Tool,
            limit_usd: 5.0,
            of: None,
            app: None,
        },
    }];
    events.extend(build_step_events(&slug, defs, now)?);
    home.append_events_locked(&events)?;
    Ok(slug)
}

fn build_sell_project_events(
    world: &World,
    of: &Slug,
    now: i64,
) -> Result<(Slug, Vec<Event>), String> {
    let parent = world
        .projects
        .get(of)
        .ok_or_else(|| format!("Unknown project: {of}"))?;
    let slug = follow_up_slug(world, of, "sell")?;
    let defs: &[(&str, &str, bool, &[&str])] = &[
        ("d-sell", "owner", true, &[]),
        ("sell", "salesbot", false, &["d-sell"]),
    ];
    let mut events = vec![Event {
        t: now,
        kind: EventKind::Project {
            project: slug.clone(),
            title: sanitize_text(&format!("Sales: {}", parent.title), 120),
            text: format!("SalesBot sales for {}", parent.title),
            kind: ProjectKind::Sell,
            limit_usd: 5.0,
            of: Some(of.clone()),
            app: None,
        },
    }];
    events.extend(build_step_events(&slug, defs, now)?);
    Ok((slug, events))
}

pub fn start_sell(home: &Home, of: &Slug, now: i64) -> Result<Slug, String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let (slug, events) = build_sell_project_events(&world, of, now)?;
    home.append_events_locked(&events)?;
    Ok(slug)
}

pub fn stop_sell(home: &Home, now: i64) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let active: Vec<Slug> = world
        .projects
        .values()
        .filter(|p| p.sales_on)
        .map(|p| p.slug.clone())
        .collect();
    let events: Vec<Event> = active
        .iter()
        .map(|slug| Event {
            t: now,
            kind: EventKind::Sales {
                project: slug.clone(),
                on: false,
            },
        })
        .collect();
    home.append_events_locked(&events)?;
    for slug in active {
        let _ = exec::start_sell_stop_unit(&slug);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn add_card(
    home: &Home,
    slug: &Slug,
    title: &str,
    lane: &str,
    after: CardId,
    before: Option<CardId>,
    ordinary: bool,
    fields: CardFields,
    now: i64,
) -> Result<CardId, String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let proj = world
        .projects
        .get(slug)
        .ok_or_else(|| format!("Unknown project: {slug}"))?;
    if proj.closed.is_some() {
        return Err("Project is already closed.".to_string());
    }
    let idx = proj.cards.len() + 1;
    let step = format!("{}-{idx}", if lane == "owner" { "d-add" } else { "add" });
    let card = CardId::new(slug, &step)?;
    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::Created {
            card: card.clone(),
            project: slug.clone(),
            step,
            lane: lane.to_string(),
            reserved: lane == "owner" && !ordinary,
            title: sanitize_text(title, 120),
            fields: CardFields {
                advice: sanitize_text(&fields.advice, 200),
                touches: sanitize_text(&fields.touches, 200),
                undo: sanitize_text(&fields.undo, 200),
                cost: sanitize_text(&fields.cost, 200),
            },
            after: vec![after],
            before,
            ask: None,
            list_sha: None,
        },
    }])?;
    Ok(card)
}

pub fn add_mirofish(
    home: &Home,
    slug: &Slug,
    question: &str,
    now: i64,
) -> Result<(CardId, CardId), String> {
    let trimmed = question.trim();
    if trimmed.is_empty() {
        return Err("Question cannot be empty.".to_string());
    }
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let proj = world
        .projects
        .get(slug)
        .ok_or_else(|| format!("Unknown project: {slug}"))?;
    if proj.closed.is_some() {
        return Err("Project is already closed.".to_string());
    }

    let next_open_decision = proj
        .cards
        .iter()
        .find(|cid| {
            world.cards.get(*cid).is_some_and(|c| {
                c.is_decision()
                    && !matches!(
                        world.status(cid, now),
                        CardStatus::Done | CardStatus::Stopped
                    )
            })
        })
        .cloned();

    let count = proj
        .cards
        .iter()
        .filter(|cid| {
            world
                .cards
                .get(*cid)
                .is_some_and(|c| c.is_mirofish_decision())
        })
        .count()
        + 1;
    let d_step = format!("d-mirofish-{count}");
    let m_step = format!("mirofish-{count}");
    let d_card = CardId::new(slug, &d_step)?;
    let m_card = CardId::new(slug, &m_step)?;

    home.append_events_locked(&[
        Event {
            t: now,
            kind: EventKind::Created {
                card: d_card.clone(),
                project: slug.clone(),
                step: d_step,
                lane: "owner".to_string(),
                reserved: true,
                title: sanitize_text(&format!("Run simulation: {trimmed}"), 120),
                fields: CardFields {
                    advice: "Answer in chat to start the simulation, or reject to skip it."
                        .to_string(),
                    touches: "Starts the simulation machine and shuts it down afterward."
                        .to_string(),
                    undo: "Rejecting skips only this simulation.".to_string(),
                    cost: "Uses simulation runtime only.".to_string(),
                },
                after: Vec::new(),
                before: None,
                ask: None,
                list_sha: None,
            },
        },
        Event {
            t: now,
            kind: EventKind::Created {
                card: m_card.clone(),
                project: slug.clone(),
                step: m_step,
                lane: "mirofish".to_string(),
                reserved: false,
                title: sanitize_text(trimmed, 120),
                fields: CardFields::default(),
                after: vec![d_card.clone()],
                before: next_open_decision,
                ask: None,
                list_sha: None,
            },
        },
    ])?;
    Ok((d_card, m_card))
}

// ---------------------------------------------------------------------------
// Decide
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecideAction {
    Approve,
    Reject,
    Again,
    Undo,
}

#[derive(Clone, Debug, Serialize)]
pub struct DecideResponse {
    pub ok: bool,
    pub code: String,
    pub msg: String,
}

impl DecideResponse {
    fn ok(msg: &str) -> Self {
        Self {
            ok: true,
            code: "ok".to_string(),
            msg: msg.to_string(),
        }
    }

    fn err(code: &str, msg: &str) -> Self {
        Self {
            ok: false,
            code: code.to_string(),
            msg: msg.to_string(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn decide(
    home: &Home,
    card_id: &CardId,
    action: DecideAction,
    seen: &str,
    note: &str,
    chat: Option<&str>,
    via: Via,
    now: i64,
) -> Result<DecideResponse, String> {
    if via == Via::Brain {
        return Ok(DecideResponse::err(
            "reserved",
            "Hermes cannot answer a decision card.",
        ));
    }
    if via == Via::Chat && chat.unwrap_or("").trim().is_empty() {
        return Ok(DecideResponse::err(
            "reserved",
            "Quote the owner's own words with --chat.",
        ));
    }
    let _guard = home.lock_events()?;
    let world = home.load_world()?;

    let Some(card) = world.cards.get(card_id) else {
        return Ok(DecideResponse::err("gone", "That decision does not exist."));
    };
    let Some(proj) = world.projects.get(&card.project) else {
        return Ok(DecideResponse::err("gone", "That project does not exist."));
    };
    if proj.closed.is_some() {
        return Ok(DecideResponse::err(
            "gone",
            "This project is already closed.",
        ));
    }
    if !card.is_decision() || world.status(card_id, now) != CardStatus::Ready {
        return Ok(DecideResponse::err(
            "gone",
            "This decision is not open right now.",
        ));
    }
    if !card.is_released_current_round() {
        return Ok(DecideResponse::err(
            "changed",
            "This card is not ready yet.",
        ));
    }

    let finding = card_finding(home, card);
    if seen != world.card_hash(card, &finding) {
        return Ok(DecideResponse::err(
            "changed",
            "This card changed. Please read it again.",
        ));
    }

    match action {
        DecideAction::Undo => {
            let Some(dec) = card.current_decided() else {
                return Ok(DecideResponse::err("late", "Nothing to undo."));
            };
            if card.current_applied().is_some()
                || card.undone_rounds.contains_key(&card.round)
                || now > dec.apply_after
            {
                return Ok(DecideResponse::err(
                    "late",
                    "Too late to undo this decision.",
                ));
            }
            home.append_events_locked(&[
                Event {
                    t: now,
                    kind: EventKind::Undone {
                        card: card_id.clone(),
                        round: card.round,
                    },
                },
                Event {
                    t: now,
                    kind: EventKind::Released {
                        card: card_id.clone(),
                        round: card.round + 1,
                    },
                },
            ])?;
            Ok(DecideResponse::ok("Undone."))
        }
        DecideAction::Approve | DecideAction::Reject | DecideAction::Again => {
            if card.current_decided().is_some() {
                return Ok(DecideResponse::err(
                    "busy",
                    "Already answered. Wait a moment or undo.",
                ));
            }
            let choice = match action {
                DecideAction::Approve => Choice::Approve,
                DecideAction::Reject => Choice::Reject,
                DecideAction::Again => Choice::Again,
                DecideAction::Undo => unreachable!(),
            };
            let words = chat.unwrap_or("").trim().to_string();
            if choice == Choice::Approve && card.reserved && via != Via::Chat {
                return Ok(DecideResponse::err(
                    "reserved",
                    "This decision must be approved in chat.",
                ));
            }
            home.append_events_locked(&[Event {
                t: now,
                kind: EventKind::Decided {
                    card: card_id.clone(),
                    round: card.round,
                    choice,
                    note: sanitize_text(note, 1000),
                    via,
                    words,
                    apply_after: now + 10,
                },
            }])?;
            let msg = match choice {
                Choice::Approve => "Started.",
                Choice::Reject => "Stopped. Nothing left behind.",
                Choice::Again => "Being rethought.",
            };
            Ok(DecideResponse::ok(msg))
        }
    }
}

// ---------------------------------------------------------------------------
// Tick (sections 6 & 12)
// ---------------------------------------------------------------------------

fn runtime_limit_for_lane(lane: &str) -> u64 {
    // Always longer than the step's own deadline: a step must end itself and say why.
    match lane {
        "maker" | "checker" => 3 * 3600 + 600,
        "mirofish" => 2 * 3600 + 900,
        "salesbot" => 4500,
        "brain" => 330,
        _ => 35 * 60,
    }
}

fn read_tick_meta(home: &Home) -> (Option<i64>, Option<i64>) {
    let Ok(text) = fs::read_to_string(home.root().join("tick.json")) else {
        return (None, None);
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (None, None);
    };
    (
        val.get("first_tick").and_then(|v| v.as_i64()),
        val.get("last_tick").and_then(|v| v.as_i64()),
    )
}

fn write_tick_meta(home: &Home, now: i64) -> i64 {
    let (prev_first, _) = read_tick_meta(home);
    let first = prev_first.unwrap_or(now);
    let path = home.root().join("tick.json");
    let tmp = home.root().join("tick.json.tmp");
    if fs::write(
        &tmp,
        format!("{{\"first_tick\":{first},\"last_tick\":{now}}}\n"),
    )
    .is_ok()
    {
        let _ = fs::rename(&tmp, &path);
    }
    first
}

pub fn read_last_tick(home: &Home) -> Option<i64> {
    read_tick_meta(home).1
}

pub fn tick(home: &Home, now: i64) -> Result<(), String> {
    let Some(_tick_guard) = home.try_lock_tick()? else {
        return Ok(());
    };
    // Verify record integrity before doing anything.
    let _ = home.load_world()?;
    let first_tick = write_tick_meta(home, now);

    maybe_trigger_weekly_upkeep(home, first_tick, now);
    maybe_trigger_daily_inventory(home, now);
    maybe_trigger_slow_facts(home, now);
    tick_health_projects(home, now)?;

    tick_step_1_apply_decisions(home, now)?;
    tick_step_2_cleanup_closed(home, now)?;
    tick_step_3_check_running(home, now)?;
    tick_mirofish_crash_guard(home, now);
    tick_thoughts(home, now)?;
    tick_step_4_5_ask_cards(home, now)?;
    tick_step_6_release_decisions(home, now)?;
    tick_step_7_start_steps(home, now)?;
    tick_step_8_idle_cards(home, now)?;
    tick_step_9_notify(home, now)?;
    Ok(())
}

fn needs_decision_thought(proj: &Project, card: &Card) -> bool {
    card.step.starts_with("d-")
        && card.step != "d-hermes-q"
        && matches!(
            proj.kind,
            ProjectKind::Idea
                | ProjectKind::Experiment
                | ProjectKind::Fix
                | ProjectKind::Tool
                | ProjectKind::Sell
        )
}

fn prepend_hermes_unavailable(world: &World, card_opt: Option<&CardId>) -> Option<String> {
    let base = card_opt
        .and_then(|cid| world.cards.get(cid))
        .map(|c| c.fields.advice.as_str())
        .unwrap_or("");
    if base.is_empty() {
        Some("Hermes was not available.".to_string())
    } else {
        Some(brain::cut_at_word(
            &format!("Hermes was not available. {base}"),
            200,
        ))
    }
}

fn append_lessons_dedup(home: &Home, title: &str, lines: &[String]) {
    let lessons_path = home.root().join("lessons.md");
    let existing = fs::read_to_string(&lessons_path).unwrap_or_default();
    let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&lessons_path)
    else {
        return;
    };
    for l in lines.iter().take(3) {
        let entry = format!("- [{title}] {l}");
        if !existing.lines().any(|line| line.trim() == entry) {
            let _ = writeln!(f, "{entry}");
        }
    }
}

fn tick_thoughts(home: &Home, now: i64) -> Result<(), String> {
    let world = home.load_world()?;
    let mut to_append: Vec<Event> = Vec::new();

    // Phase A: collect results or fallbacks for open `thinking` keys.
    let mut open_keys: Vec<(String, Slug, i64)> = world
        .thinking
        .iter()
        .map(|(k, (s, t))| (k.clone(), s.clone(), *t))
        .collect();
    open_keys.sort_by(|a, b| a.0.cmp(&b.0));

    for (key, slug, started_at) in open_keys {
        if world.thoughts_done.contains_key(&key) {
            continue;
        }
        let unit = exec::thought_unit_name(&key);
        let alive = exec::unit_is_alive(&unit);
        let out = brain::read_thought_output(home, &key);
        let has_out = out.is_some();
        // An unusable answer still cost money.
        let (spent, spent_session) = out
            .as_ref()
            .map(|o| (o.usd, o.session.clone()))
            .unwrap_or_default();
        let timed_out = now - started_at >= 360;

        let occasion = key.split(':').next().unwrap_or("decision").to_string();
        let target_card: Option<CardId> = key.split(':').nth(1).and_then(|s| CardId::parse(s).ok());

        if let Some(o) = out
            && o.ok
            && let Some(ans) = o.answer
        {
            match ans {
                BrainAnswer::Idea {
                    kind,
                    title,
                    direction,
                    question,
                } => {
                    let mut dirs = direction;
                    if kind.as_deref() == Some("experiment") {
                        dirs.push("Hermes sees this as an experiment.".to_string());
                    }
                    let note = if dirs.is_empty() {
                        None
                    } else {
                        Some(dirs.join("\n"))
                    };
                    to_append.push(Event {
                        t: now,
                        kind: EventKind::Thought {
                            project: slug.clone(),
                            occasion,
                            key: Some(key.clone()),
                            card: None,
                            title: title.map(|t| brain::cut_at_word(&t, 80)),
                            advice: None,
                            note,
                            lessons: Vec::new(),
                            usd: o.usd,
                            session: o.session,
                            fallback: false,
                        },
                    });
                    if let Some(q) = question
                        && !q.trim().is_empty()
                        && let Some(proj) = world.projects.get(&slug)
                        && let Some(first_card) = proj.cards.first()
                        && let Ok(q_card) = CardId::new(&slug, "d-hermes-q")
                    {
                        to_append.push(Event {
                            t: now,
                            kind: EventKind::Created {
                                card: q_card,
                                project: slug.clone(),
                                step: "d-hermes-q".to_string(),
                                lane: "owner".to_string(),
                                reserved: false,
                                title: sanitize_text(&format!("Hermes asks: {q}"), 120),
                                fields: CardFields {
                                    advice: "Answer in the note and approve to go on.".to_string(),
                                    touches: "Guides the next steps.".to_string(),
                                    undo: "You can undo for 10 seconds.".to_string(),
                                    cost: "No AI cost.".to_string(),
                                },
                                after: Vec::new(),
                                before: Some(first_card.clone()),
                                ask: None,
                                list_sha: None,
                            },
                        });
                    }
                }
                BrainAnswer::Retry { note } => {
                    let can_retry = target_card
                        .as_ref()
                        .is_some_and(|c| !world.brain_retried_steps.contains(c));
                    to_append.push(Event {
                        t: now,
                        kind: EventKind::Thought {
                            project: slug.clone(),
                            occasion,
                            key: Some(key.clone()),
                            card: target_card.clone(),
                            title: None,
                            advice: if !can_retry { Some(note.clone()) } else { None },
                            note: Some(note),
                            lessons: Vec::new(),
                            usd: o.usd,
                            session: o.session,
                            fallback: !can_retry,
                        },
                    });
                    if can_retry && let Some(c) = target_card {
                        to_append.push(Event {
                            t: now,
                            kind: EventKind::Retried {
                                card: c,
                                via: Via::Brain,
                            },
                        });
                    }
                }
                BrainAnswer::Ask { cause, advice } => {
                    let combined = brain::cut_at_word(&format!("{cause}. {advice}"), 200);
                    to_append.push(Event {
                        t: now,
                        kind: EventKind::Thought {
                            project: slug.clone(),
                            occasion,
                            key: Some(key.clone()),
                            card: target_card.clone(),
                            title: None,
                            advice: Some(combined),
                            note: None,
                            lessons: Vec::new(),
                            usd: o.usd,
                            session: o.session,
                            fallback: false,
                        },
                    });
                }
                BrainAnswer::Advice { stance, reason } => {
                    let prefix = match stance.as_str() {
                        "go" => "Go",
                        "change" => "Change",
                        _ => "Stop",
                    };
                    let adv = brain::cut_at_word(&format!("{prefix}: {reason}"), 200);
                    to_append.push(Event {
                        t: now,
                        kind: EventKind::Thought {
                            project: slug.clone(),
                            occasion,
                            key: Some(key.clone()),
                            card: target_card,
                            title: None,
                            advice: Some(adv),
                            note: None,
                            lessons: Vec::new(),
                            usd: o.usd,
                            session: o.session,
                            fallback: false,
                        },
                    });
                }
                BrainAnswer::Lessons { lines } => {
                    if let Some(proj) = world.projects.get(&slug)
                        && !lines.is_empty()
                    {
                        append_lessons_dedup(home, &proj.title, &lines);
                    }
                    to_append.push(Event {
                        t: now,
                        kind: EventKind::Thought {
                            project: slug.clone(),
                            occasion,
                            key: Some(key.clone()),
                            card: None,
                            title: None,
                            advice: None,
                            note: None,
                            lessons: lines,
                            usd: o.usd,
                            session: o.session,
                            fallback: false,
                        },
                    });
                }
            }
        } else if !alive || timed_out || has_out {
            let fallback_advice = if matches!(occasion.as_str(), "decision" | "failed") {
                prepend_hermes_unavailable(&world, target_card.as_ref())
            } else {
                None
            };
            to_append.push(Event {
                t: now,
                kind: EventKind::Thought {
                    project: slug.clone(),
                    occasion,
                    key: Some(key.clone()),
                    card: target_card,
                    title: None,
                    advice: fallback_advice,
                    note: None,
                    lessons: Vec::new(),
                    usd: spent,
                    session: spent_session,
                    fallback: true,
                },
            });
        }
    }

    if !to_append.is_empty() {
        home.append_events(&to_append)?;
    }

    // Phase B: start new thoughts (max 1 open per project, max 2 total; none when paused).
    let world = home.load_world()?;
    if world.global_paused_at.is_some() {
        return Ok(());
    }
    let mut total_open = world.thinking.len();
    let mut open_projects: HashSet<Slug> =
        world.thinking.values().map(|(s, _)| s.clone()).collect();

    let mut candidates: Vec<(String, Slug, &'static str, Option<CardId>)> = Vec::new();
    for proj in world.projects.values() {
        if proj.paused_at.is_some() {
            continue;
        }
        if proj.closed.is_none() && proj.kind.is_primary() {
            candidates.push((
                format!("idea:{}", proj.slug),
                proj.slug.clone(),
                "idea",
                None,
            ));
        }
        if proj.closed.is_some() && proj.kind.is_primary() {
            candidates.push((
                format!("ended:{}", proj.slug),
                proj.slug.clone(),
                "ended",
                None,
            ));
        }
    }
    for card in world.cards.values() {
        let Some(proj) = world.projects.get(&card.project) else {
            continue;
        };
        if proj.closed.is_some() || proj.paused_at.is_some() {
            continue;
        }
        if !card.is_decision()
            && world.status(&card.id, now) != CardStatus::Done
            && !world.has_open_ask_for(&card.id, now)
            && world.failures_since_ask(&card.id) >= 2
        {
            let run_n = card.latest_result().map(|r| r.run).unwrap_or(0);
            candidates.push((
                format!("failed:{}:{run_n}", card.id),
                card.project.clone(),
                "failed",
                Some(card.id.clone()),
            ));
        }
        if card.is_decision()
            && needs_decision_thought(proj, card)
            && world.status(&card.id, now) == CardStatus::Ready
            && !card.is_released_current_round()
        {
            candidates.push((
                format!("decision:{}:{}", card.id, card.round),
                card.project.clone(),
                "decision",
                Some(card.id.clone()),
            ));
        }
    }

    for (key, slug, occasion, card_opt) in candidates {
        if world.thoughts_done.contains_key(&key) || world.thinking.contains_key(&key) {
            continue;
        }
        let Some(proj) = world.projects.get(&slug) else {
            continue;
        };
        // Budget reached -> fallback at once, no call.
        if world.project_usd(&slug) >= proj.limit_usd {
            home.append_events(&[Event {
                t: now,
                kind: EventKind::Thought {
                    project: slug,
                    occasion: occasion.to_string(),
                    key: Some(key),
                    card: card_opt.clone(),
                    title: None,
                    advice: if matches!(occasion, "decision" | "failed") {
                        prepend_hermes_unavailable(&world, card_opt.as_ref())
                    } else {
                        None
                    },
                    note: None,
                    lessons: Vec::new(),
                    usd: 0.0,
                    session: String::new(),
                    fallback: true,
                },
            }])?;
            continue;
        }
        if total_open >= 2 || open_projects.contains(&slug) {
            continue;
        }
        let card_ref = card_opt.as_ref().and_then(|cid| world.cards.get(cid));
        let _ = brain::write_brief(home, &world, proj, &key, occasion, card_ref);
        home.append_events(&[Event {
            t: now,
            kind: EventKind::Thinking {
                project: slug.clone(),
                key: key.clone(),
            },
        }])?;
        let _ = exec::start_thought_unit(&key);
        total_open += 1;
        open_projects.insert(slug);
    }

    Ok(())
}

fn maybe_trigger_weekly_upkeep(home: &Home, first_tick: i64, now: i64) {
    let Some((sun_ts, sun_date)) = last_sunday_11(now) else {
        return;
    };
    // On a first install do not start one for the past; start from the next Sunday 11:00.
    if sun_ts < first_tick {
        return;
    }
    if let Ok(slug) = Slug::parse(&format!("upkeep-{sun_date}"))
        && let Ok(world) = home.load_world()
        && !world.projects.contains_key(&slug)
    {
        let _ = start_upkeep_for_date(home, &sun_date, now);
    }
}

/// Slow facts (builder, health, AI cost, sales numbers): one unit per 10 minutes.
fn maybe_trigger_slow_facts(home: &Home, now: i64) {
    let slot = now.div_euclid(600);
    let path = home.root().join("slow_last.txt");
    if fs::read_to_string(&path).ok().as_deref() == Some(slot.to_string().as_str()) {
        return;
    }
    if exec::start_slow_unit(slot).is_ok() {
        let _ = fs::write(path, slot.to_string());
    }
}

fn maybe_trigger_daily_inventory(home: &Home, now: i64) {
    let today = local_date(now);
    let path = home.root().join("inventory_last.txt");
    if fs::read_to_string(&path).ok().as_deref() == Some(today.as_str()) {
        return;
    }
    if exec::start_inventory_unit(&today).is_ok() {
        let _ = fs::write(path, &today);
    }
}

fn tick_health_projects(home: &Home, now: i64) -> Result<(), String> {
    let clock = slow::read_clock(home);
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let mut to_append = Vec::new();
    let date = local_date(now);

    // Auto-close open health projects whose exact watched name is answering again.
    for proj in world.projects.values() {
        if proj.kind == ProjectKind::Health
            && proj.closed.is_none()
            && !clock.down_since.contains_key(&proj.text)
        {
            to_append.push(Event {
                t: now,
                kind: EventKind::Closed {
                    project: proj.slug.clone(),
                    how: CloseHow::Finished,
                },
            });
        }
    }

    // Open one health project per exact watched name down >= 30 minutes (never two open).
    for (thing, &since) in &clock.down_since {
        if now - since < 1800 {
            continue;
        }
        let already_open = world
            .projects
            .values()
            .any(|p| p.kind == ProjectKind::Health && p.closed.is_none() && p.text == *thing);
        if already_open {
            continue;
        }
        let piece = slug_piece(thing, 24);
        if let Ok(slug) = Slug::parse(&format!("health-{piece}-{date}"))
            && !world.projects.contains_key(&slug)
        {
            to_append.push(Event {
                t: now,
                kind: EventKind::Project {
                    project: slug.clone(),
                    title: sanitize_text(
                        &format!("Health: {} not answering", slow::watched_label(thing)),
                        120,
                    ),
                    text: thing.clone(),
                    kind: ProjectKind::Health,
                    limit_usd: 5.0,
                    of: None,
                    app: None,
                },
            });
            if let Ok(mut cards) = build_step_events(&slug, &[("d-health", "owner", true, &[])], now)
            {
                to_append.append(&mut cards);
            }
        }
    }

    home.append_events_locked(&to_append)
}

fn tick_step_1_apply_decisions(home: &Home, now: i64) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let mut to_append = Vec::new();

    for card in world.cards.values() {
        let Some(proj) = world.projects.get(&card.project) else {
            continue;
        };
        if proj.closed.is_some() || !card.is_decision() {
            continue;
        }
        let Some(dec) = card.current_decided() else {
            continue;
        };
        if card.current_applied().is_some()
            || card.undone_rounds.contains_key(&card.round)
            || now < dec.apply_after
        {
            continue;
        }

        // Defect A4: `list_sha` is the hash stored on the card she saw at creation.
        let list_sha = if card.step == "d-clean" {
            card.list_sha.clone()
        } else {
            None
        };

        to_append.push(Event {
            t: now,
            kind: EventKind::Applied {
                card: card.id.clone(),
                round: card.round,
                choice: dec.choice,
                via: dec.via,
                list_sha,
            },
        });

        match dec.choice {
            Choice::Approve => {
                // Section 12: approving `d-live` closes nothing; `d-keep`, `d-tool`, `d-health` close.
                if matches!(card.step.as_str(), "d-keep" | "d-tool" | "d-health") {
                    to_append.push(Event {
                        t: now,
                        kind: EventKind::Closed {
                            project: card.project.clone(),
                            how: CloseHow::Finished,
                        },
                    });
                }
                // Section 12: approving a second sale switches the first off in the same write.
                if card.step == "d-sell" {
                    for other in world.projects.values() {
                        if other.sales_on && other.slug != card.project {
                            to_append.push(Event {
                                t: now,
                                kind: EventKind::Sales {
                                    project: other.slug.clone(),
                                    on: false,
                                },
                            });
                        }
                    }
                }
            }
            Choice::Reject => {
                if !card.is_mirofish_decision() {
                    to_append.push(Event {
                        t: now,
                        kind: EventKind::Closed {
                            project: card.project.clone(),
                            how: CloseHow::Rejected,
                        },
                    });
                }
            }
            Choice::Again => {}
        }
    }

    home.append_events_locked(&to_append)
}

fn tick_step_2_cleanup_closed(home: &Home, now: i64) -> Result<(), String> {
    let world = home.load_world()?;
    let mut actions: Vec<(Slug, u32, CloseHow, Vec<String>)> = Vec::new();
    let mut give_up: Vec<Event> = Vec::new();

    for proj in world.projects.values() {
        let Some((how, _)) = proj.closed else {
            continue;
        };
        if proj.cleaned.is_some() {
            continue;
        }
        // Defect A3: wait 10 minutes after every attempt, including the 3rd, before giving up.
        if let Some(last_at) = proj.last_cleaning_at
            && now - last_at < 600
        {
            continue;
        }
        if proj.cleaning_attempts >= 3 {
            give_up.push(Event {
                t: now,
                kind: EventKind::Cleaned {
                    project: proj.slug.clone(),
                    ok: false,
                    reason: "cleanup failed three times".to_string(),
                },
            });
            continue;
        }
        let mut units = Vec::new();
        for cid in &proj.cards {
            if let Some(c) = world.cards.get(cid)
                && let Some(l) = c.latest_launch()
                && !c.has_result_for_run(l.run)
            {
                units.push(exec::step_unit_name(&c.id, l.run, l.attempt));
            }
        }
        actions.push((proj.slug.clone(), proj.cleaning_attempts + 1, how, units));
    }

    if !give_up.is_empty() {
        home.append_events(&give_up)?;
    }

    for (slug, attempt, how, units) in actions {
        home.append_events(&[Event {
            t: now,
            kind: EventKind::Cleaning {
                project: slug.clone(),
                attempt,
            },
        }])?;
        for unit in units {
            let _ = exec::stop_unit(&unit);
        }
        // Defect A3: a failed folder move counts as a failed attempt (do not proceed to cleanup unit).
        if how == CloseHow::Rejected {
            let src = home.project_dir(&slug);
            if src.exists() {
                let dst_dir = home.holding_projects_dir(&local_date(now));
                if fs::create_dir_all(&dst_dir).is_err()
                    || fs::rename(&src, dst_dir.join(slug.as_str())).is_err()
                {
                    continue;
                }
            }
        }
        let _ = exec::start_cleanup_unit(&slug, attempt);
    }
    Ok(())
}

fn tick_step_3_check_running(home: &Home, now: i64) -> Result<(), String> {
    let world = home.load_world()?;
    let mut results_to_append: Vec<Event> = Vec::new();
    let mut restarts: Vec<(CardId, u32, u32, u64, String)> = Vec::new();

    for card in world.cards.values() {
        if world.status(&card.id, now) != CardStatus::Running {
            continue;
        }
        let Some(launch) = card.latest_launch() else {
            continue;
        };
        let unit = exec::step_unit_name(&card.id, launch.run, launch.attempt);

        let alive = exec::unit_is_alive(&unit);
        if let Some(res) = lanes::read_result_json(home, &card.id, launch.run) {
            results_to_append.push(Event {
                t: now,
                kind: EventKind::Result {
                    card: card.id.clone(),
                    run: launch.run,
                    ok: res.ok,
                    quota: res.quota,
                    blocked: res.blocked,
                    reason: sanitize_text(&res.reason, 400),
                    model: res.model,
                    usd: res.usd,
                    session: res.session,
                },
            });

            // Section 12 end-of-step transitions:
            if res.blocked && card.step == "vet" {
                results_to_append.push(Event {
                    t: now,
                    kind: EventKind::Closed {
                        project: card.project.clone(),
                        how: CloseHow::Blocked,
                    },
                });
            } else if res.ok && card.step == "smoke" {
                results_to_append.push(Event {
                    t: now,
                    kind: EventKind::Closed {
                        project: card.project.clone(),
                        how: CloseHow::Finished,
                    },
                });
                // Auto-create one `sell` project after an `idea` finishes.
                if let Some(proj) = world.projects.get(&card.project)
                    && proj.kind == ProjectKind::Idea
                {
                    let has_sell = world
                        .projects
                        .values()
                        .any(|p| p.kind == ProjectKind::Sell && p.of.as_ref() == Some(&proj.slug));
                    if !has_sell
                        && let Ok((_, mut sell_evs)) =
                            build_sell_project_events(&world, &proj.slug, now)
                    {
                        results_to_append.append(&mut sell_evs);
                    }
                }
            } else if res.ok && card.step == "sell" {
                results_to_append.push(Event {
                    t: now,
                    kind: EventKind::Closed {
                        project: card.project.clone(),
                        how: CloseHow::Finished,
                    },
                });
                results_to_append.push(Event {
                    t: now,
                    kind: EventKind::Sales {
                        project: card.project.clone(),
                        on: true,
                    },
                });
            }
            continue;
        }

        if !alive {
            if launch.attempt >= 3 {
                results_to_append.push(Event {
                    t: now,
                    kind: EventKind::Result {
                        card: card.id.clone(),
                        run: launch.run,
                        ok: false,
                        quota: false,
                        blocked: false,
                        reason: "stopped three times".to_string(),
                        model: String::new(),
                        usd: 0.0,
                        session: String::new(),
                    },
                });
            } else {
                let effort = step_effort(&world, card);
                restarts.push((
                    card.id.clone(),
                    launch.run,
                    launch.attempt + 1,
                    runtime_limit_for_lane(&card.lane),
                    effort,
                ));
            }
        }
    }

    if !results_to_append.is_empty() {
        home.append_events(&results_to_append)?;
    }

    for (card_id, run_num, attempt, limit, effort) in restarts {
        home.append_events(&[Event {
            t: now,
            kind: EventKind::Launched {
                card: card_id.clone(),
                run: run_num,
                attempt,
                effort,
            },
        }])?;
        let _ = exec::start_step_unit(&card_id, run_num, attempt, limit);
    }
    Ok(())
}

fn step_effort(world: &World, card: &Card) -> String {
    let last_failed = card.latest_result().is_some_and(|r| !r.ok && !r.quota);
    let rethought = world.last_again_for_producer.contains_key(&card.id);
    if last_failed || rethought {
        "medium".to_string()
    } else {
        "low".to_string()
    }
}

fn tick_mirofish_crash_guard(home: &Home, now: i64) {
    let marker = home.mirofish_marker_path();
    if !marker.exists() {
        return;
    }
    let Ok(world) = home.load_world() else {
        return;
    };
    let any_running = world
        .cards
        .values()
        .any(|c| c.is_mirofish_step() && world.status(&c.id, now) == CardStatus::Running);
    if !any_running && exec::shutdown_mirofish().is_ok() {
        let _ = fs::remove_file(&marker);
    }
}

fn tick_step_4_5_ask_cards(home: &Home, now: i64) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let mut to_append = Vec::new();

    for card in world.cards.values() {
        let Some(proj) = world.projects.get(&card.project) else {
            continue;
        };
        if proj.closed.is_some()
            || card.is_decision()
            || world.status(&card.id, now) == CardStatus::Done
            || world.has_open_ask_for(&card.id, now)
        {
            continue;
        }

        // Section 12: one failed `smoke` already makes the ask card with rollback advice.
        let fail_threshold = if card.step == "smoke" { 1 } else { 2 };
        if world.failures_since_ask(&card.id) >= fail_threshold {
            if card.step != "smoke" {
                let run_n = card.latest_result().map(|r| r.run).unwrap_or(0);
                let fkey = format!("failed:{}:{run_n}", card.id);
                if !world.thoughts_done.contains_key(&fkey) {
                    continue;
                }
            }
            let (title, advice) = if card.step == "smoke" {
                (
                    "Live check failed. Try again?",
                    "Go back to the previous version",
                )
            } else {
                let reason = card
                    .results
                    .iter()
                    .rev()
                    .find(|r| !r.ok && !r.quota)
                    .map(|r| r.reason.as_str())
                    .unwrap_or("The step did not finish.");
                ("This step failed twice. Try again?", reason)
            };
            if let Some(ev) = make_ask_card(
                &card.project,
                proj.cards.len() + to_append.len() + 1,
                AskKind::Failed,
                Some(card.id.clone()),
                title,
                advice,
                "Retries the failed step or stops the project.",
                "Same as the step.",
                now,
            ) {
                to_append.push(ev);
            }
            continue;
        }

        if world.quota_since_ask(&card.id) >= 12
            && let Some(ev) = make_ask_card(
                &card.project,
                proj.cards.len() + to_append.len() + 1,
                AskKind::Quota,
                Some(card.id.clone()),
                "Free quota ran out 12 times. Keep trying?",
                "Approve to reset the counter and keep trying.",
                "Retries the step when free quota returns.",
                "Free models only.",
                now,
            )
        {
            to_append.push(ev);
        }
    }

    home.append_events_locked(&to_append)
}

fn counted_releases_today(world: &World, now: i64) -> usize {
    let today = local_date(now);
    world
        .counted_first_releases
        .iter()
        .filter(|&&ts| local_date(ts) == today)
        .count()
}

fn tick_step_6_release_decisions(home: &Home, now: i64) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;

    let mut today_counted = counted_releases_today(&world, now);

    if world.global_paused_at.is_some() {
        return Ok(());
    }
    let mut candidates: Vec<&Card> = world
        .cards
        .values()
        .filter(|c| {
            c.is_decision()
                && world.projects.get(&c.project).is_some_and(|p| {
                    p.paused_at.is_none()
                        && (!needs_decision_thought(p, c)
                            || world
                                .thoughts_done
                                .contains_key(&format!("decision:{}:{}", c.id, c.round)))
                })
                && world.status(&c.id, now) == CardStatus::Ready
                && !c.is_released_current_round()
        })
        .collect();
    candidates.sort_by_key(|c| (!c.is_broken_ask(), c.created_at, c.created_seq));

    let mut to_append = Vec::new();
    for card in candidates {
        let is_primary = world
            .projects
            .get(&card.project)
            .map(|p| p.kind.is_primary())
            .unwrap_or(false);
        let counts = card.round == 1 && !card.is_broken_ask() && is_primary;
        if counts && today_counted >= 3 {
            continue;
        }
        if counts {
            today_counted += 1;
        }
        to_append.push(Event {
            t: now,
            kind: EventKind::Released {
                card: card.id.clone(),
                round: card.round,
            },
        });
    }

    home.append_events_locked(&to_append)
}

/// Defect A5 & section 12/13: only `idea` and `experiment` cards can pause projects,
/// and the 3-day clock stands still while paused by Hermes.
fn is_paused(world: &World, now: i64) -> bool {
    if world.global_paused_at.is_some() {
        return true;
    }
    world.cards.values().any(|c| {
        c.is_decision()
            && world.projects.get(&c.project).is_some_and(|p| {
                p.kind.is_primary()
                    && p.paused_at.is_none()
                    && c.current_release_time().is_some_and(|rt| {
                        (now - rt - world.paused_between(p, rt, now)) >= 3 * 86400
                    })
            })
            && world.status(&c.id, now) == CardStatus::Ready
            && c.current_decided().is_none()
    })
}

fn tick_step_7_start_steps(home: &Home, now: i64) -> Result<(), String> {
    let world = home.load_world()?;
    if is_paused(&world, now) {
        return Ok(());
    }

    let mut running_server = 0usize;
    let mut running_mirofish = 0usize;
    let mut running_other = 0usize;
    let mut running_projects: HashSet<Slug> = HashSet::new();

    for card in world.cards.values() {
        if world.status(&card.id, now) == CardStatus::Running {
            match card.lane.as_str() {
                "maker" | "checker" => running_server += 1,
                "mirofish" => running_mirofish += 1,
                _ => running_other += 1,
            }
            if world
                .projects
                .get(&card.project)
                .is_some_and(|p| p.kind.is_primary())
            {
                running_projects.insert(card.project.clone());
            }
        }
    }

    let max_projects = world.max_projects();
    let mut limit_asks: Vec<Event> = Vec::new();
    let mut to_launch: Vec<(CardId, u32, u64, String)> = Vec::new();

    let mut ready_steps: Vec<&Card> = world
        .cards
        .values()
        .filter(|c| !c.is_decision() && world.status(&c.id, now) == CardStatus::Ready)
        .collect();
    ready_steps.sort_by_key(|c| (c.created_at, c.created_seq));

    for card in ready_steps {
        let Some(proj) = world.projects.get(&card.project) else {
            continue;
        };
        if proj.paused_at.is_some() || world.has_pending_reject(&card.project) {
            continue;
        }
        let fail_threshold = if card.step == "smoke" { 1 } else { 2 };
        if world.failures_since_ask(&card.id) >= fail_threshold {
            continue;
        }
        if proj.kind.is_primary()
            && !world
                .thoughts_done
                .contains_key(&format!("idea:{}", proj.slug))
        {
            continue;
        }
        if let Some(last_res) = card.latest_result()
            && !last_res.ok
            && last_res.quota
        {
            let ask_after = world
                .last_ask_answered_for_step
                .get(&card.id)
                .is_some_and(|&pos| pos > (last_res.at, last_res.seq));
            if !ask_after && now - last_res.at < 3600 {
                continue;
            }
        }

        if world.project_usd(&card.project) >= proj.limit_usd {
            if !world.has_open_ask_for(&card.id, now)
                && let Some(ev) = make_ask_card(
                    &card.project,
                    proj.cards.len() + limit_asks.len() + 1,
                    AskKind::Limit,
                    Some(card.id.clone()),
                    "This project reached its spending limit. Add $5 and continue?",
                    "Approve to raise the limit by $5, or reject to stop.",
                    "Raises this project's spending limit by $5.",
                    "Up to $5 more in list price.",
                    now,
                )
            {
                limit_asks.push(ev);
            }
            continue;
        }

        if proj.kind.is_primary()
            && !running_projects.contains(&card.project)
            && running_projects.len() >= max_projects
        {
            continue;
        }

        match card.lane.as_str() {
            "maker" | "checker" => {
                if running_server >= 3 {
                    continue;
                }
                running_server += 1;
            }
            "mirofish" => {
                if running_mirofish >= 1 {
                    continue;
                }
                running_mirofish += 1;
            }
            _ => {
                if running_other >= 2 {
                    continue;
                }
                running_other += 1;
            }
        }
        if proj.kind.is_primary() {
            running_projects.insert(card.project.clone());
        }

        to_launch.push((
            card.id.clone(),
            card.next_run_number(),
            runtime_limit_for_lane(&card.lane),
            step_effort(&world, card),
        ));
    }

    if !limit_asks.is_empty() {
        home.append_events(&limit_asks)?;
    }

    for (card_id, run_num, limit, effort) in to_launch {
        home.append_events(&[Event {
            t: now,
            kind: EventKind::Launched {
                card: card_id.clone(),
                run: run_num,
                attempt: 1,
                effort,
            },
        }])?;
        let _ = exec::start_step_unit(&card_id, run_num, 1, limit);
    }
    Ok(())
}

fn tick_step_8_idle_cards(home: &Home, now: i64) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let mut to_append = Vec::new();

    if world.global_paused_at.is_some() {
        return Ok(());
    }
    for proj in world.projects.values() {
        if proj.closed.is_some()
            || proj.paused_at.is_some()
            || !proj.kind.is_primary()
            || (now - proj.last_moved_at - world.paused_between(proj, proj.last_moved_at, now))
                < 14 * 86400
        {
            continue;
        }
        let any_running = proj
            .cards
            .iter()
            .any(|cid| world.status(cid, now) == CardStatus::Running);
        if any_running || world.has_open_idle_ask(&proj.slug, now) {
            continue;
        }
        if let Some(ev) = make_ask_card(
            &proj.slug,
            proj.cards.len() + to_append.len() + 1,
            AskKind::Idle,
            None,
            "Continue or close?",
            "This project has been quiet for 14 days.",
            "Keeps the project open or closes it.",
            "No AI cost.",
            now,
        ) {
            to_append.push(ev);
        }
    }

    home.append_events_locked(&to_append)
}

fn tick_step_9_notify(home: &Home, now: i64) -> Result<(), String> {
    let world = home.load_world()?;
    let has_stale = world.cards.values().any(|c| {
        c.is_decision()
            && world.status(&c.id, now) == CardStatus::Ready
            && c.current_decided().is_none()
            && world.projects.get(&c.project).is_some_and(|p| {
                c.current_release_time()
                    .is_some_and(|rt| (now - rt - world.paused_between(p, rt, now)) >= 86400)
            })
    });
    if !has_stale {
        return Ok(());
    }
    let today = local_date(now);
    if world
        .messaged
        .iter()
        .any(|(ts, _)| local_date(*ts) == today)
    {
        return Ok(());
    }
    if exec::send_notification("A factory decision has been waiting for over a day.") {
        home.append_events(&[Event {
            t: now,
            kind: EventKind::Messaged {
                reason: "decision waiting over 24h".to_string(),
            },
        }])?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// State (sections 7 & 12) & Show
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct AppState {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct StateOutput {
    pub ok: bool,
    pub measured_at: i64,
    pub now: i64,
    pub engine: EngineState,
    pub decision: Option<DecisionState>,
    pub waiting: usize,
    pub projects: Vec<ProjectState>,
    pub done: Vec<DoneProjectState>,
    pub apps: Vec<AppState>,
    pub paused_earlier: Option<Vec<slow::PausedCard>>,
    pub usage: Option<slow::UsageFacts>,
    pub upkeep: UpkeepState,
}

#[derive(Clone, Debug, Serialize)]
pub struct EngineState {
    pub last_tick: Option<i64>,
    pub paused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_since: Option<i64>,
    pub builder: String,
    pub builder_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReadLink {
    pub label: String,
    pub file: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct PendingDecision {
    pub choice: String,
    pub until: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DecisionState {
    pub id: String,
    pub slug: String,
    pub project: String,
    pub question: String,
    pub finding: String,
    pub advice: String,
    pub touches: String,
    pub undo: String,
    pub cost: String,
    pub klass: String,
    pub seen: String,
    pub round: u32,
    pub broken: bool,
    pub reads: Vec<ReadLink>,
    pub pending: Option<PendingDecision>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectState {
    pub slug: String,
    pub title: String,
    pub kind: String,
    pub step: String,
    pub what: String,
    pub level: String,
    pub moved_at: i64,
    pub usd: Option<f64>,
    pub limit_usd: f64,
    pub has_page: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct DoneProjectState {
    pub slug: String,
    pub title: String,
    pub how: String,
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sales_on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sales: Option<crate::sell::SalesCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sales_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct UpkeepLine {
    pub name: String,
    pub level: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct UpkeepState {
    pub last_at: Option<i64>,
    pub lines: Vec<UpkeepLine>,
}

pub fn card_finding(home: &Home, card: &Card) -> String {
    let md_file = match card.step.as_str() {
        "d-worth" => Some("STRATEGY.md"),
        "d-build" => Some("DESIGN.md"),
        "d-live" => Some("LAUNCH.md"),
        "d-keep" => Some("REVIEW.md"),
        _ => None,
    };
    let Some(name) = md_file else {
        return String::new();
    };
    let Ok(content) = fs::read_to_string(home.project_dir(&card.project).join(name)) else {
        return String::new();
    };
    let mut in_section = false;
    let mut lines = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("## In short") {
            in_section = true;
            continue;
        }
        if in_section {
            if trimmed.starts_with("## ") {
                break;
            }
            if !trimmed.is_empty() {
                lines.push(trimmed);
            }
        }
    }
    sanitize_text(&lines.join(" "), 400)
}

fn available_reads(home: &Home, slug: &Slug) -> Vec<ReadLink> {
    let dir = home.project_dir(slug);
    [
        ("Preview page", "page.html"),
        ("Strategy", "STRATEGY.md"),
        ("Design", "DESIGN.md"),
        ("Review", "REVIEW.md"),
        ("Launch", "LAUNCH.md"),
        ("Guide", "GUIDE.md"),
    ]
    .iter()
    .filter(|(_, f)| dir.join(f).exists())
    .map(|(label, file)| ReadLink {
        label: (*label).to_string(),
        file: (*file).to_string(),
    })
    .collect()
}

pub fn state(home: &Home, now: i64) -> Result<StateOutput, String> {
    let clock = slow::read_clock(home);
    let last_tick = read_last_tick(home);
    let world = match home.load_world() {
        Ok(w) => w,
        Err(e) if e == DAMAGED_RECORD_MSG => {
            return Ok(StateOutput {
                ok: false,
                measured_at: clock.measured_at,
                now,
                engine: EngineState {
                    last_tick,
                    paused: false,
                    paused_since: None,
                    builder: clock.builder,
                    builder_at: clock.builder_at,
                    error: Some(e),
                },
                decision: None,
                waiting: 0,
                projects: Vec::new(),
                done: Vec::new(),
                apps: Vec::new(),
                paused_earlier: clock.paused_earlier,
                usage: clock.usage,
                upkeep: UpkeepState {
                    last_at: None,
                    lines: Vec::new(),
                },
            });
        }
        Err(e) => return Err(e),
    };

    let paused = is_paused(&world, now);
    let mut released: Vec<&Card> = world
        .cards
        .values()
        .filter(|c| {
            c.is_decision()
                && world.status(&c.id, now) == CardStatus::Ready
                && c.is_released_current_round()
        })
        .collect();
    released.sort_by_key(|c| {
        (
            !c.is_broken_ask(),
            c.current_release_time().unwrap_or(c.created_at),
            c.created_seq,
        )
    });

    let waiting = released.len().saturating_sub(1);
    let decision = released.first().map(|card| {
        let proj = &world.projects[&card.project];
        let mut finding = card_finding(home, card);
        let mut touches = sanitize_text(&card.fields.touches, 200);
        if card.step == "d-keep"
            && let Some(src_path) = connect::resolve_project_source(&world, &card.project)
        {
            let branch_note = format!(
                "Ready on branch factory/{} in {}. Nothing was merged or published.",
                card.project.as_str(),
                src_path.display()
            );
            let files_part = connect::read_source_record(home, &card.project)
                .filter(|r| !r.changed_files.is_empty())
                .map(|r| format!(" Changed files: {}", r.changed_files.join(", ")))
                .unwrap_or_default();
            let full = format!("{branch_note}{files_part}");
            if finding.is_empty() {
                finding = full.clone();
            } else {
                finding = format!("{full} {finding}");
            }
            touches = sanitize_text(&branch_note, 200);
        }
        let seen = world.card_hash(card, &finding);
        let base_advice = world.effective_advice(card);
        let advice = if card.again_count >= 2 {
            sanitize_text(&format!("{RETHINK_WARN_PREFIX}{base_advice}"), 200)
        } else {
            sanitize_text(base_advice, 200)
        };
        let pending = card.current_decided().and_then(|d| {
            if card.current_applied().is_none() && !card.undone_rounds.contains_key(&card.round) {
                Some(PendingDecision {
                    choice: d.choice.as_str().to_string(),
                    until: d.apply_after,
                })
            } else {
                None
            }
        });
        DecisionState {
            id: card.id.as_str().to_string(),
            slug: card.project.as_str().to_string(),
            project: proj.title.clone(),
            question: sanitize_text(&card.title, 120),
            finding,
            advice,
            touches,
            undo: sanitize_text(&card.fields.undo, 200),
            cost: sanitize_text(&card.fields.cost, 200),
            klass: if card.reserved {
                "reserved"
            } else {
                "ordinary"
            }
            .to_string(),
            seen,
            round: card.round,
            broken: card.is_broken_ask(),
            reads: available_reads(home, &card.project),
            pending,
        }
    });

    let mut projects = Vec::new();
    let mut done = Vec::new();
    for proj in world.projects.values() {
        let has_page = home.project_dir(&proj.slug).join("page.html").exists();
        let usd = Some(world.project_usd(&proj.slug));
        if let Some((how, closed_at)) = proj.closed {
            let status_entry = match &proj.cleaned {
                // A finished project is only in the finished list while its leftovers are cleared.
                None if how == CloseHow::Rejected => Some(("Stopping", "Stopping", "ok")),
                None => None,
                Some((false, _, _)) => {
                    Some(("Stopped", "Stopped, but some leftovers remain", "warn"))
                }
                Some((true, _, _)) => None,
            };
            if let Some((step, what, level)) = status_entry {
                projects.push(ProjectState {
                    slug: proj.slug.as_str().to_string(),
                    title: proj.title.clone(),
                    kind: proj.kind.as_str().to_string(),
                    step: step.to_string(),
                    what: what.to_string(),
                    level: level.to_string(),
                    moved_at: proj.last_moved_at,
                    usd,
                    limit_usd: proj.limit_usd,
                    has_page,
                });
            }
            let has_active_sale = proj.sales_on
                || world.projects.values().any(|p| {
                    p.kind == ProjectKind::Sell && p.of.as_ref() == Some(&proj.slug) && p.sales_on
                });
            done.push(DoneProjectState {
                slug: proj.slug.as_str().to_string(),
                title: proj.title.clone(),
                how: how.as_str().to_string(),
                at: closed_at,
                sales_on: if has_active_sale { Some(true) } else { None },
                sales: clock.sales_counts.clone().filter(|_| has_active_sale),
                sales_at: clock.sales_counts_at.filter(|_| has_active_sale),
            });
            continue;
        }

        let (step, what, level) = summarize_open_project(&world, proj, now);
        projects.push(ProjectState {
            slug: proj.slug.as_str().to_string(),
            title: proj.title.clone(),
            kind: proj.kind.as_str().to_string(),
            step,
            what,
            level,
            moved_at: proj.last_moved_at,
            usd,
            limit_usd: proj.limit_usd,
            has_page,
        });
    }

    done.sort_by_key(|d| std::cmp::Reverse(d.at));
    done.truncate(5);

    let latest_upkeep = world
        .projects
        .values()
        .filter(|p| p.kind == ProjectKind::Upkeep)
        .max_by_key(|p| p.closed.map(|(_, at)| at).unwrap_or(p.last_moved_at));
    let last_upkeep_at =
        latest_upkeep.map(|p| p.closed.map(|(_, at)| at).unwrap_or(p.last_moved_at));
    let upkeep_lines = latest_upkeep
        .and_then(|p| fs::read_to_string(home.project_dir(&p.slug).join("upkeep.json")).ok())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("lines")?.as_array().cloned())
        .map(|arr| {
            arr.into_iter()
                .filter_map(|item| {
                    Some(UpkeepLine {
                        name: item.get("name")?.as_str()?.to_string(),
                        level: item.get("level")?.as_str()?.to_string(),
                        text: item.get("text")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let apps: Vec<AppState> = world
        .apps
        .iter()
        .map(|(name, path)| AppState {
            name: name.as_str().to_string(),
            path: path.clone(),
        })
        .collect();

    Ok(StateOutput {
        ok: true,
        measured_at: clock.measured_at,
        now,
        engine: EngineState {
            last_tick,
            paused,
            paused_since: world.global_paused_at,
            builder: clock.builder,
            builder_at: clock.builder_at,
            error: None,
        },
        decision,
        waiting,
        projects,
        done,
        apps,
        paused_earlier: clock.paused_earlier,
        usage: clock.usage,
        upkeep: UpkeepState {
            last_at: last_upkeep_at,
            lines: upkeep_lines,
        },
    })
}

fn summarize_open_project(world: &World, proj: &Project, now: i64) -> (String, String, String) {
    if let Some(pat) = world.global_paused_at.or(proj.paused_at) {
        return (
            "Paused".to_string(),
            format!("Paused by Hermes since {}", local_day_time(pat)),
            "idle".to_string(),
        );
    }
    if world.thinking.values().any(|(s, _)| s == &proj.slug) {
        return (
            "Hermes is thinking".to_string(),
            "Hermes is thinking".to_string(),
            "ok".to_string(),
        );
    }
    for cid in &proj.cards {
        if let Some(c) = world.cards.get(cid)
            && c.is_broken_ask()
            && world.status(cid, now) == CardStatus::Ready
        {
            return (
                "Needs you".to_string(),
                "A step failed twice".to_string(),
                "bad".to_string(),
            );
        }
    }
    for cid in &proj.cards {
        if let Some(c) = world.cards.get(cid)
            && world.status(cid, now) == CardStatus::Running
        {
            return (
                step_label(&c.step).to_string(),
                step_running_what(&c.step).to_string(),
                "ok".to_string(),
            );
        }
    }
    for cid in &proj.cards {
        if let Some(c) = world.cards.get(cid)
            && c.is_decision()
            && world.status(cid, now) == CardStatus::Ready
        {
            let title = sanitize_text(&c.title, 120);
            if c.is_released_current_round() {
                return ("Needs you".to_string(), title, "ok".to_string());
            }
            let what = if counted_releases_today(world, now) >= 3 {
                format!("Question comes tomorrow: {title}")
            } else {
                format!("Question coming shortly: {title}")
            };
            return ("Waiting".to_string(), what, "idle".to_string());
        }
    }
    // Section 12: until `live` arrives after `d-live` is approved, show "Going live with Hermes".
    if proj.live_at.is_none()
        && proj.cards.iter().any(|cid| {
            world
                .cards
                .get(cid)
                .is_some_and(|c| c.step == "d-live" && world.status(cid, now) == CardStatus::Done)
        })
    {
        return (
            "Going live".to_string(),
            "Going live with Hermes".to_string(),
            "ok".to_string(),
        );
    }
    for cid in &proj.cards {
        if let Some(c) = world.cards.get(cid)
            && !c.is_decision()
            && world.status(cid, now) == CardStatus::Ready
        {
            return (
                step_label(&c.step).to_string(),
                step_waiting_what(&c.step).to_string(),
                "idle".to_string(),
            );
        }
    }
    (
        "Waiting".to_string(),
        "Waiting for the next step".to_string(),
        "idle".to_string(),
    )
}

pub fn show(home: &Home, slug: Option<&Slug>, now: i64) -> Result<String, String> {
    let st = state(home, now)?;
    let mut out = String::new();
    if let Some(d) = &st.decision
        && slug.map(|s| s.as_str() == d.slug).unwrap_or(true)
    {
        out.push_str(&format!(
            "Decision: {} ({})\nQuestion: {}\nCard: {}  Seen: {}\n",
            d.project, d.klass, d.question, d.id, d.seen
        ));
        if !d.finding.is_empty() {
            out.push_str(&format!("In short: {}\n", d.finding));
        }
        out.push_str(&format!("Advice: {}\n", d.advice));
    }
    for p in &st.projects {
        if slug.map(|s| s.as_str() == p.slug).unwrap_or(true) {
            out.push_str(&format!(
                "- {} ({}): {} - {}\n",
                p.title, p.slug, p.step, p.what
            ));
        }
    }
    if out.is_empty() {
        out.push_str("Nothing needs you right now.\n");
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Section 13: Nerves commands (brief, log, note, retry, pause, resume, stop)
// ---------------------------------------------------------------------------

pub fn brief(home: &Home, slug: Option<&Slug>, now: i64) -> Result<String, String> {
    let st = state(home, now)?;
    let mut lines = Vec::new();
    if st.engine.paused {
        lines.push("Engine: paused".to_string());
    }
    if let Some(d) = &st.decision
        && slug.map(|s| s.as_str() == d.slug).unwrap_or(true)
    {
        lines.push(format!("Needs you: {} — {}", d.project, d.question));
    }
    for p in &st.projects {
        if slug.map(|s| s.as_str() == p.slug).unwrap_or(true) {
            let usd = p.usd.unwrap_or(0.0);
            lines.push(format!(
                "{} ({}): {} — {} (${:.2}/${:.2})",
                p.title, p.slug, p.step, p.what, usd, p.limit_usd
            ));
        }
    }
    if slug.is_none() {
        for a in &st.apps {
            lines.push(format!("App: {} ({})", a.name, a.path));
        }
    }
    if lines.is_empty() {
        lines.push("Nothing active.".to_string());
    }
    lines.truncate(25);
    Ok(format!("{}\n", lines.join("\n")))
}

pub fn log_project(home: &Home, slug: &Slug) -> Result<String, String> {
    let events = home.read_events()?;
    let mut lines = Vec::new();
    for ev in &events {
        let matches = match &ev.kind {
            EventKind::Project { project, .. }
            | EventKind::Created { project, .. }
            | EventKind::Closed { project, .. }
            | EventKind::Cleaning { project, .. }
            | EventKind::Cleaned { project, .. }
            | EventKind::Live { project, .. }
            | EventKind::Sales { project, .. }
            | EventKind::Thinking { project, .. }
            | EventKind::Thought { project, .. }
            | EventKind::Note { project, .. } => project == slug,
            EventKind::Paused { project, .. } => project.as_ref() == Some(slug),
            EventKind::Released { card, .. }
            | EventKind::Decided { card, .. }
            | EventKind::Undone { card, .. }
            | EventKind::Applied { card, .. }
            | EventKind::Launched { card, .. }
            | EventKind::Result { card, .. }
            | EventKind::Retried { card, .. } => card.slug() == *slug,
            EventKind::Messaged { .. }
            | EventKind::AppConnected { .. }
            | EventKind::AppDisconnected { .. } => false,
        };
        if !matches {
            continue;
        }
        let desc = match &ev.kind {
            EventKind::Project { title, kind, .. } => {
                format!("Started {} ({})", title, kind.as_str())
            }
            EventKind::Launched {
                card, run, attempt, ..
            } => {
                format!("Started {card} (run {run}, attempt {attempt})")
            }
            EventKind::Result {
                card, ok, reason, ..
            } => {
                if *ok {
                    format!("Finished {card}")
                } else {
                    format!("Failed {card}: {reason}")
                }
            }
            EventKind::Applied { card, choice, .. } => {
                format!("Decision {card}: {}", choice.as_str())
            }
            EventKind::Note { text, .. } => format!("Note: {text}"),
            EventKind::Paused { paused, .. } => {
                if *paused {
                    "Paused by Hermes".to_string()
                } else {
                    "Resumed by Hermes".to_string()
                }
            }
            EventKind::Retried { card, .. } => format!("Retried {card}"),
            EventKind::Closed { how, .. } => format!("Closed ({})", how.as_str()),
            _ => continue,
        };
        lines.push(format!("{} {}", local_date(ev.t), desc));
    }
    if lines.is_empty() {
        return Err(format!("No events for project {slug}."));
    }
    Ok(format!("{}\n", lines.join("\n")))
}

pub fn add_note(home: &Home, slug: &Slug, text: &str, via: Via, now: i64) -> Result<(), String> {
    let clean = sanitize_text(text.trim(), 500);
    if clean.is_empty() {
        return Err("Note cannot be empty.".to_string());
    }
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let proj = world
        .projects
        .get(slug)
        .ok_or_else(|| format!("Unknown project: {slug}"))?;
    if proj.closed.is_some() {
        return Err("Project is already closed.".to_string());
    }
    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::Note {
            project: slug.clone(),
            text: clean,
            via,
        },
    }])
}

pub fn retry_step(home: &Home, card_id: &CardId, via: Via, now: i64) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let card = world
        .cards
        .get(card_id)
        .ok_or_else(|| format!("Unknown card: {card_id}"))?;
    if card.is_decision() {
        return Err("Only a failed step can be retried.".to_string());
    }
    if world
        .projects
        .get(&card.project)
        .is_none_or(|p| p.closed.is_some())
    {
        return Err("Project is already closed.".to_string());
    }
    let last_failed = card.latest_result().is_some_and(|r| !r.ok);
    if !last_failed || world.status(card_id, now) == CardStatus::Running {
        return Err("Only a failed step can be retried.".to_string());
    }
    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::Retried {
            card: card_id.clone(),
            via,
        },
    }])
}

pub fn set_pause(
    home: &Home,
    slug: Option<&Slug>,
    paused: bool,
    via: Via,
    now: i64,
) -> Result<(), String> {
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    match slug {
        Some(s) => {
            let proj = world
                .projects
                .get(s)
                .ok_or_else(|| format!("Unknown project: {s}"))?;
            if paused && proj.paused_at.is_some() {
                return Err("This project is already paused.".to_string());
            }
            if !paused && proj.paused_at.is_none() {
                return Err("This project is not paused.".to_string());
            }
        }
        None => {
            if paused && world.global_paused_at.is_some() {
                return Err("The factory is already paused.".to_string());
            }
            if !paused && world.global_paused_at.is_none() {
                return Err("The factory is not paused.".to_string());
            }
        }
    }
    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::Paused {
            project: slug.cloned(),
            paused,
            via,
        },
    }])
}

pub fn stop_project(home: &Home, slug: &Slug, chat: Option<&str>, now: i64) -> Result<(), String> {
    let words = chat.unwrap_or("").trim();
    if words.is_empty() {
        return Err("Stopping a project requires --chat with the owner's words.".to_string());
    }
    let _guard = home.lock_events()?;
    let world = home.load_world()?;
    let proj = world
        .projects
        .get(slug)
        .ok_or_else(|| format!("Unknown project: {slug}"))?;
    if proj.closed.is_some() {
        return Err("Project is already closed.".to_string());
    }
    home.append_events_locked(&[Event {
        t: now,
        kind: EventKind::Closed {
            project: slug.clone(),
            how: CloseHow::Rejected,
        },
    }])
}
