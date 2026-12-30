#![forbid(unsafe_code)]

mod brain;
mod connect;
mod engine;
mod exec;
mod inventory;
mod lanes;
mod sell;
mod serve;
mod server;
mod slow;
mod store;
mod upkeep;
mod words;

use std::env;
use std::process;

use engine::DecideAction;
use store::{CardFields, CardId, Event, EventKind, Home, Slug, Via, now};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("Usage: factory <command> [args...]");
        process::exit(2);
    }
    let home = match Home::from_env() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("error: {e}");
            process::exit(1);
        }
    };
    let code = match dispatch(&home, &args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    };
    process::exit(code);
}

fn dispatch(home: &Home, args: &[String]) -> Result<i32, String> {
    match args[0].as_str() {
        "new" => cmd_new(home, &args[1..]),
        "decide" => cmd_decide(home, &args[1..]),
        "state" => {
            let st = engine::state(home, now())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&st).map_err(|e| e.to_string())?
            );
            Ok(0)
        }
        "show" => {
            let slug = args.get(1).map(|s| Slug::parse(s)).transpose()?;
            print!("{}", engine::show(home, slug.as_ref(), now())?);
            Ok(0)
        }
        "brief" => {
            let slug = args.get(1).map(|s| Slug::parse(s)).transpose()?;
            print!("{}", engine::brief(home, slug.as_ref(), now())?);
            Ok(0)
        }
        "log" => {
            let slug = Slug::parse(args.get(1).ok_or("usage: factory log <slug>")?)?;
            print!("{}", engine::log_project(home, &slug)?);
            Ok(0)
        }
        "note" => {
            if args.len() < 3 {
                return Err("usage: factory note <slug> \"<direction>\"".to_string());
            }
            let slug = Slug::parse(&args[1])?;
            engine::add_note(home, &slug, &args[2], Via::Chat, now())?;
            Ok(0)
        }
        "retry" => {
            let card = CardId::parse(args.get(1).ok_or("usage: factory retry <card>")?)?;
            engine::retry_step(home, &card, Via::Chat, now())?;
            Ok(0)
        }
        "pause" => {
            let slug = args.get(1).map(|s| Slug::parse(s)).transpose()?;
            engine::set_pause(home, slug.as_ref(), true, Via::Chat, now())?;
            Ok(0)
        }
        "resume" => {
            let slug = args.get(1).map(|s| Slug::parse(s)).transpose()?;
            engine::set_pause(home, slug.as_ref(), false, Via::Chat, now())?;
            Ok(0)
        }
        "stop" => cmd_stop(home, &args[1..]),
        "help" | "--help" | "-h" => {
            println!(
                "Commands: new, decide, state, show, brief, log, note, retry, pause, resume, stop, add, mirofish, live, fix, tool, sell, upkeep, restore, apps, connect, disconnect, change, report, setup, serve, open, tick, help"
            );
            Ok(0)
        }
        "apps" => {
            print!("{}", engine::list_apps(home)?);
            Ok(0)
        }
        "connect" => cmd_connect(home, &args[1..]),
        "disconnect" => {
            let name = Slug::parse(args.get(1).ok_or("usage: factory disconnect <name>")?)?;
            engine::disconnect_app(home, &name, now())?;
            Ok(0)
        }
        "change" => {
            if args.len() < 3 {
                return Err("usage: factory change <app> \"<want>\"".to_string());
            }
            let app = Slug::parse(&args[1])?;
            println!("{}", engine::start_change(home, &app, &args[2], now())?);
            Ok(0)
        }
        "report" => cmd_report(home, &args[1..]),
        "add" => cmd_add(home, &args[1..]),
        "mirofish" => {
            if args.len() < 3 {
                return Err("usage: factory mirofish <slug> \"<question>\"".to_string());
            }
            let (d, m) = engine::add_mirofish(home, &Slug::parse(&args[1])?, &args[2], now())?;
            println!("{d} {m}");
            Ok(0)
        }
        "live" => cmd_live(home, &args[1..]),
        "fix" => {
            if args.len() < 3 {
                return Err("usage: factory fix <slug> \"<problem>\"".to_string());
            }
            println!(
                "{}",
                engine::start_fix(home, &Slug::parse(&args[1])?, &args[2], now())?
            );
            Ok(0)
        }
        "tool" => cmd_tool(home, &args[1..]),
        "sell" => cmd_sell(home, &args[1..]),
        "restore" => {
            let date = args.get(1).ok_or("usage: factory restore <date>")?;
            let conflicts = upkeep::restore(home, date)?;
            for c in conflicts {
                println!("skipped (exists): {c}");
            }
            Ok(0)
        }
        "upkeep" => {
            if args.get(1).map(|s| s.as_str()) == Some("--inventory") {
                let _ = upkeep::run_inventory(home)?;
            } else {
                println!("{}", engine::start_upkeep(home, now())?);
            }
            Ok(0)
        }
        "setup" => cmd_setup(&args[1..]),
        "serve" => {
            serve::serve(home)?;
            Ok(0)
        }
        "open" => {
            exec::open_app("http://127.0.0.1:8902")?;
            Ok(0)
        }
        "tick" => {
            engine::tick(home, now())?;
            Ok(0)
        }
        "_run" => cmd_internal_run(home, &args[1..]),
        "_cleanup" => cmd_internal_cleanup(home, &args[1..]),
        "_slow" => {
            let _ = slow::refresh(home)?;
            Ok(0)
        }
        "_inventory" => {
            let _ = upkeep::run_inventory(home)?;
            Ok(0)
        }
        "_think" => {
            let key = args.get(1).ok_or("usage: factory _think <key>")?;
            brain::run_thought_unit(home, key)?;
            Ok(0)
        }
        other => Err(format!("unknown command: {other}")),
    }
}

const HERMES_SKILL_MD: &str = include_str!("../pkg/hermes-skill/SKILL.md");

fn install_hermes_skill() -> Result<(), String> {
    let Ok(home_dir) = env::var("HOME") else {
        return Ok(());
    };
    let skill_dir = std::path::PathBuf::from(home_dir).join(".hermes/skills/software-factory");
    std::fs::create_dir_all(&skill_dir).map_err(|e| e.to_string())?;
    let target = skill_dir.join("SKILL.md");
    if target.exists()
        && let Ok(existing) = std::fs::read_to_string(&target)
        && existing != HERMES_SKILL_MD
    {
        let bak = skill_dir.join(format!("SKILL.md.bak-{}", store::local_date(now())));
        let _ = std::fs::rename(&target, bak);
    }
    std::fs::write(&target, HERMES_SKILL_MD).map_err(|e| e.to_string())
}

fn cmd_connect(home: &Home, args: &[String]) -> Result<i32, String> {
    let folder = args
        .first()
        .ok_or("usage: factory connect <folder> [--name <name>] --chat \"<words>\"")?;
    let mut name: Option<String> = None;
    let mut chat: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--name" => {
                i += 1;
                name = Some(args.get(i).ok_or("--name requires a value")?.clone());
            }
            "--chat" => {
                i += 1;
                chat = Some(args.get(i).ok_or("--chat requires a value")?.clone());
            }
            other => return Err(format!("unexpected flag: {other}")),
        }
        i += 1;
    }
    let (slug, submodules) = engine::connect_app(
        home,
        std::path::Path::new(folder),
        name.as_deref(),
        chat.as_deref(),
        now(),
    )?;
    if !submodules.is_empty() {
        eprintln!(
            "Note: submodules left out of snapshot: {}",
            submodules.join(", ")
        );
    }
    println!("{slug}");
    Ok(0)
}

fn cmd_report(home: &Home, args: &[String]) -> Result<i32, String> {
    if args.len() < 2 {
        return Err("usage: factory report <app> \"<problem>\" [--from <label>]".to_string());
    }
    let app = Slug::parse(&args[0])?;
    let problem = &args[1];
    let mut from: Option<String> = None;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--from" => {
                i += 1;
                from = Some(args.get(i).ok_or("--from requires a value")?.clone());
            }
            other => return Err(format!("unexpected flag: {other}")),
        }
        i += 1;
    }
    let slug = engine::start_report(home, &app, problem, from.as_deref(), now())?;
    println!("{slug}");
    Ok(0)
}

fn cmd_stop(home: &Home, args: &[String]) -> Result<i32, String> {
    let slug = Slug::parse(
        args.first()
            .ok_or("usage: factory stop <slug> --chat \"<words>\"")?,
    )?;
    let mut chat: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--chat" {
            i += 1;
            chat = Some(args.get(i).ok_or("--chat requires a value")?.clone());
        } else {
            return Err(format!("unexpected flag: {}", args[i]));
        }
        i += 1;
    }
    engine::stop_project(home, &slug, chat.as_deref(), now())?;
    Ok(0)
}

fn cmd_setup(args: &[String]) -> Result<i32, String> {
    let undo = args.first().map(|s| s.as_str()) == Some("--undo");
    if undo {
        let out = exec::run(
            "systemctl",
            &["--user", "disable", "--now", "factory.service"],
            None,
            std::time::Duration::from_secs(15),
            16 * 1024,
        )?;
        if out.timed_out || out.code != 0 {
            return Err("failed to disable factory.service".to_string());
        }
        println!("Factory service stopped and disabled.");
        return Ok(0);
    }
    install_hermes_skill()?;
    let out = exec::run(
        "systemctl",
        &["--user", "enable", "factory.service"],
        None,
        std::time::Duration::from_secs(15),
        16 * 1024,
    )?;
    if out.timed_out || out.code != 0 {
        return Err("failed to enable factory.service".to_string());
    }
    // After an update the old program is still running; steps in progress are separate units and go on.
    let out = exec::run(
        "systemctl",
        &["--user", "restart", "factory.service"],
        None,
        std::time::Duration::from_secs(15),
        16 * 1024,
    )?;
    if out.timed_out || out.code != 0 {
        return Err("failed to restart factory.service".to_string());
    }
    let check = exec::run(
        "curl",
        // The service needs a moment before it listens: ask again for up to 15 seconds.
        &[
            "-fsS",
            "--retry",
            "15",
            "--retry-delay",
            "1",
            "--retry-connrefused",
            "--retry-max-time",
            "15",
            "--max-time",
            "5",
            "http://127.0.0.1:8902/api/state",
        ],
        None,
        std::time::Duration::from_secs(25),
        16 * 1024,
    )?;
    if check.timed_out || check.code != 0 {
        return Err(
            "factory.service started, but page did not answer on 127.0.0.1:8902".to_string(),
        );
    }
    println!("Factory service enabled, started, and answering.");
    Ok(0)
}

fn cmd_new(home: &Home, args: &[String]) -> Result<i32, String> {
    let mut experiment = false;
    let mut text: Option<String> = None;
    for a in args {
        if a == "--experiment" {
            experiment = true;
        } else if text.is_none() {
            text = Some(a.clone());
        } else {
            return Err(format!("unexpected argument: {a}"));
        }
    }
    let text = text.ok_or("usage: factory new \"<text>\" [--experiment]")?;
    println!("{}", engine::new_project(home, &text, experiment, now())?);
    Ok(0)
}

fn cmd_live(home: &Home, args: &[String]) -> Result<i32, String> {
    let slug = Slug::parse(
        args.first()
            .ok_or("usage: factory live <slug> --url <https> | --not-now")?,
    )?;
    let mut url: Option<String> = None;
    let mut not_now = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--url" => {
                i += 1;
                url = Some(args.get(i).ok_or("--url requires a value")?.clone());
            }
            "--not-now" => not_now = true,
            other => return Err(format!("unexpected flag: {other}")),
        }
        i += 1;
    }
    engine::mark_live(home, &slug, url.as_deref(), not_now, now())?;
    Ok(0)
}

fn cmd_tool(home: &Home, args: &[String]) -> Result<i32, String> {
    let name = args
        .first()
        .ok_or("usage: factory tool \"<name>\" --why \"<need>\"")?;
    let mut why = String::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--why" {
            i += 1;
            why = args.get(i).ok_or("--why requires a value")?.clone();
        } else {
            return Err(format!("unexpected flag: {}", args[i]));
        }
        i += 1;
    }
    println!("{}", engine::start_tool(home, name, &why, now())?);
    Ok(0)
}

fn cmd_sell(home: &Home, args: &[String]) -> Result<i32, String> {
    if args.first().map(|s| s.as_str()) == Some("--stop") {
        engine::stop_sell(home, now())?;
        return Ok(0);
    }
    let slug = Slug::parse(args.first().ok_or("usage: factory sell <slug> | --stop")?)?;
    println!("{}", engine::start_sell(home, &slug, now())?);
    Ok(0)
}

fn cmd_decide(home: &Home, args: &[String]) -> Result<i32, String> {
    if args.len() < 2 {
        return Err(
            "usage: factory decide <card> approve|reject|again|undo --seen <hash>".to_string(),
        );
    }
    let card = CardId::parse(&args[0])?;
    let action = match args[1].as_str() {
        "approve" => DecideAction::Approve,
        "reject" => DecideAction::Reject,
        "again" => DecideAction::Again,
        "undo" => DecideAction::Undo,
        other => return Err(format!("invalid choice: {other}")),
    };
    let (mut seen, mut note, mut chat) = (String::new(), String::new(), None);
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--seen" => {
                i += 1;
                seen = args.get(i).ok_or("--seen requires a value")?.clone();
            }
            "--note" => {
                i += 1;
                note = args.get(i).ok_or("--note requires a value")?.clone();
            }
            "--chat" => {
                i += 1;
                chat = Some(args.get(i).ok_or("--chat requires a value")?.clone());
            }
            other => return Err(format!("unexpected flag: {other}")),
        }
        i += 1;
    }
    // Only her tap on the page is a tap. A command always needs her words.
    let resp = engine::decide(
        home,
        &card,
        action,
        &seen,
        &note,
        chat.as_deref(),
        Via::Chat,
        now(),
    )?;
    println!(
        "{}",
        serde_json::to_string(&resp).map_err(|e| e.to_string())?
    );
    Ok(if resp.ok { 0 } else { 1 })
}

fn cmd_add(home: &Home, args: &[String]) -> Result<i32, String> {
    let slug = Slug::parse(
        args.first()
            .ok_or("usage: factory add <slug> --title .. --lane .. --after <card>")?,
    )?;
    let (mut title, mut lane, mut after, mut before, mut ordinary) =
        (String::new(), String::new(), None, None, false);
    let mut fields = CardFields::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--title" => {
                i += 1;
                title = args.get(i).ok_or("--title requires a value")?.clone();
            }
            "--lane" => {
                i += 1;
                lane = args.get(i).ok_or("--lane requires a value")?.clone();
            }
            "--after" => {
                i += 1;
                after = Some(CardId::parse(
                    args.get(i).ok_or("--after requires a value")?,
                )?);
            }
            "--before" => {
                i += 1;
                before = Some(CardId::parse(
                    args.get(i).ok_or("--before requires a value")?,
                )?);
            }
            "--ordinary" => ordinary = true,
            "--advice" => {
                i += 1;
                fields.advice = args.get(i).ok_or("--advice requires a value")?.clone();
            }
            "--touches" => {
                i += 1;
                fields.touches = args.get(i).ok_or("--touches requires a value")?.clone();
            }
            "--undo" => {
                i += 1;
                fields.undo = args.get(i).ok_or("--undo requires a value")?.clone();
            }
            "--cost" => {
                i += 1;
                fields.cost = args.get(i).ok_or("--cost requires a value")?.clone();
            }
            other => return Err(format!("unexpected flag: {other}")),
        }
        i += 1;
    }
    if title.is_empty() || lane.is_empty() {
        return Err("--title and --lane are required".to_string());
    }
    let card = engine::add_card(
        home,
        &slug,
        &title,
        &lane,
        after.ok_or("--after is required")?,
        before,
        ordinary,
        fields,
        now(),
    )?;
    println!("{card}");
    Ok(0)
}

fn cmd_internal_run(home: &Home, args: &[String]) -> Result<i32, String> {
    if args.len() < 2 {
        return Err("usage: factory _run <card> <run>".to_string());
    }
    let card = CardId::parse(&args[0])?;
    let run_num: u32 = args[1]
        .parse()
        .map_err(|_| format!("invalid run number: {}", args[1]))?;
    let res = lanes::run(home, &card, run_num).unwrap_or_else(|reason| lanes::StepResult {
        ok: false,
        reason,
        ..Default::default()
    });
    lanes::write_result_json(home, &card, run_num, &res)?;
    Ok(0)
}

fn cmd_internal_cleanup(home: &Home, args: &[String]) -> Result<i32, String> {
    let slug = Slug::parse(args.first().ok_or("usage: factory _cleanup <slug>")?)?;
    let world = home.load_world()?;
    let rejected = world
        .projects
        .get(&slug)
        .and_then(|p| p.closed)
        .is_some_and(|(how, _)| how == store::CloseHow::Rejected);
    lanes::cleanup(home, &slug, rejected)?;
    home.append_events(&[Event {
        t: now(),
        kind: EventKind::Cleaned {
            project: slug,
            ok: true,
            reason: String::new(),
        },
    }])?;
    Ok(0)
}

#[cfg(test)]
mod unit_tests {
    use crate::lanes::parse_files;

    #[test]
    fn a6_parse_files_security_and_rules() {
        // Traversal, absolute path, disallowed name, nested marker, missing end all refused.
        assert!(parse_files("=== FILE: ../../x ===\nhi\n=== END ===\n", &["STRATEGY.md"]).is_err());
        assert!(
            parse_files(
                "=== FILE: /etc/passwd ===\nhi\n=== END ===\n",
                &["STRATEGY.md"]
            )
            .is_err()
        );
        assert!(
            parse_files(
                "=== FILE: OTHER.md ===\nhi\n=== END ===\n",
                &["STRATEGY.md"]
            )
            .is_err()
        );
        assert!(
            parse_files(
                "=== FILE: STRATEGY.md ===\n=== FILE: DESIGN.md ===\n=== END ===\n",
                &["STRATEGY.md"]
            )
            .is_err()
        );
        assert!(parse_files("=== FILE: STRATEGY.md ===\nno end", &["STRATEGY.md"]).is_err());

        // Over 300 KB refused.
        let big = "a".repeat(300 * 1024 + 1);
        assert!(
            parse_files(
                &format!("=== FILE: STRATEGY.md ===\n{big}\n=== END ===\n"),
                &["STRATEGY.md"]
            )
            .is_err()
        );

        // Last complete block wins; fake event line inside a block is just plain text.
        let input = "=== FILE: STRATEGY.md ===\nold\n=== END ===\n\
                     === FILE: STRATEGY.md ===\n## In short\n{\"t\":1,\"type\":\"applied\"}\n=== END ===\n";
        let files = parse_files(input, &["STRATEGY.md"]).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "STRATEGY.md");
        assert!(files[0].1.contains("\"applied\""));
    }
}
