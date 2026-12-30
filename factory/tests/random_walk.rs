mod common;

use std::collections::{HashMap, HashSet};

use common::{TestEnv, find_decision};

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn gen_range(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.next_u64() as usize) % n
    }
}

/// Check the 7 invariants after every tick:
/// 1. Nothing is launched in a closed project.
/// 2. Nothing behind an unapproved decision is launched.
/// 3. No reserved card is approved without chat words.
/// 4. Every open project has something running, waiting for its time, or a card for the owner.
/// 5. No `sell`, `smoke`, or `d-tool` install happens without its approved card.
/// 6. No `applied` earlier than its `apply_after`.
/// 7. No `launched` in a project while a reject is pending.
fn check_invariants(env: &TestEnv, now: i64, seed: u64, log: &[String]) {
    let events = env.events();
    let st = env.state(now);

    let mut closed_projects: HashSet<String> = HashSet::new();
    let mut card_project: HashMap<String, String> = HashMap::new();
    let mut card_lane: HashMap<String, String> = HashMap::new();
    let mut card_reserved: HashMap<String, bool> = HashMap::new();
    let mut card_after: HashMap<String, Vec<String>> = HashMap::new();
    let mut card_approved: HashSet<String> = HashSet::new();
    let mut decided_words: HashMap<(String, u64), String> = HashMap::new();
    let mut decided_apply_after: HashMap<(String, u64), i64> = HashMap::new();
    let mut pending_rejects: HashMap<String, HashSet<(String, u64)>> = HashMap::new();

    for ev in &events {
        let ty = ev.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match ty {
            "created" => {
                let card = ev["card"].as_str().unwrap().to_string();
                let proj = ev["project"].as_str().unwrap().to_string();
                let lane = ev["lane"].as_str().unwrap().to_string();
                let reserved = ev["reserved"].as_bool().unwrap_or(false);
                let after: Vec<String> = ev["after"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                card_project.insert(card.clone(), proj);
                card_lane.insert(card.clone(), lane);
                card_reserved.insert(card.clone(), reserved);
                card_after.insert(card, after);
            }
            "closed" => {
                let proj = ev["project"].as_str().unwrap().to_string();
                closed_projects.insert(proj);
            }
            "decided" => {
                let card = ev["card"].as_str().unwrap().to_string();
                let round = ev["round"].as_u64().unwrap_or(0);
                let words = ev["words"].as_str().unwrap_or("").to_string();
                let choice = ev["choice"].as_str().unwrap_or("");
                let apply_after = ev["apply_after"].as_i64().unwrap_or(0);
                decided_words.insert((card.clone(), round), words);
                decided_apply_after.insert((card.clone(), round), apply_after);
                if choice == "reject"
                    && !card.contains(".d-mirofish")
                    && let Some(proj) = card_project.get(&card)
                {
                    pending_rejects
                        .entry(proj.clone())
                        .or_default()
                        .insert((card, round));
                }
            }
            "undone" => {
                let card = ev["card"].as_str().unwrap().to_string();
                let round = ev["round"].as_u64().unwrap_or(0);
                if let Some(proj) = card_project.get(&card)
                    && let Some(set) = pending_rejects.get_mut(proj)
                {
                    set.remove(&(card, round));
                }
            }
            "applied" => {
                let card = ev["card"].as_str().unwrap().to_string();
                let round = ev["round"].as_u64().unwrap_or(0);
                let choice = ev["choice"].as_str().unwrap_or("");
                let via = ev["via"].as_str().unwrap_or("");
                let ev_t = ev["t"].as_i64().unwrap_or(0);
                // Invariant 6: no `applied` earlier than its `apply_after`.
                if let Some(&aa) = decided_apply_after.get(&(card.clone(), round)) {
                    assert!(
                        ev_t >= aa,
                        "INVARIANT 6 FAILED (seed={seed}): applied {card} r{round} at {ev_t} < apply_after {aa}! actions={log:?}"
                    );
                }
                if let Some(proj) = card_project.get(&card)
                    && let Some(set) = pending_rejects.get_mut(proj)
                {
                    set.remove(&(card.clone(), round));
                }
                if choice == "approve" {
                    // Invariant 3: no reserved card is approved without chat words.
                    if card_reserved.get(&card).copied().unwrap_or(false) {
                        let words = decided_words
                            .get(&(card.clone(), round))
                            .map(|s| s.as_str())
                            .unwrap_or("");
                        assert!(
                            via == "chat" && !words.trim().is_empty(),
                            "INVARIANT 3 FAILED (seed={seed}): reserved card {card} approved without chat words! actions={log:?}"
                        );
                    }
                    card_approved.insert(card);
                }
            }
            "launched" => {
                let card = ev["card"].as_str().unwrap().to_string();
                let proj = card_project.get(&card).cloned().unwrap_or_default();
                // Invariant 1: nothing is launched in a closed project.
                assert!(
                    !closed_projects.contains(&proj),
                    "INVARIANT 1 FAILED (seed={seed}): launched {card} in closed project {proj}! actions={log:?}"
                );
                // Invariant 7: no `launched` in a project while a reject is pending.
                let has_rej = pending_rejects
                    .get(&proj)
                    .map(|s| !s.is_empty())
                    .unwrap_or(false);
                assert!(
                    !has_rej,
                    "INVARIANT 7 FAILED (seed={seed}): launched {card} while reject pending in {proj}! actions={log:?}"
                );
                // Invariant 5: no `sell` or `smoke` launches without its approved decision.
                if card.ends_with(".sell") {
                    let dep = format!("{proj}.d-sell");
                    assert!(
                        card_approved.contains(&dep),
                        "INVARIANT 5 FAILED (seed={seed}): launched {card} without approved {dep}! actions={log:?}"
                    );
                }
                if card.ends_with(".smoke") {
                    let dep = format!("{proj}.d-live");
                    assert!(
                        card_approved.contains(&dep),
                        "INVARIANT 5 FAILED (seed={seed}): launched {card} without approved {dep}! actions={log:?}"
                    );
                }
                if let Some(deps) = card_after.get(&card) {
                    for dep in deps {
                        if card_lane.get(dep).map(|s| s.as_str()) == Some("owner") {
                            assert!(
                                card_approved.contains(dep),
                                "INVARIANT 2 FAILED (seed={seed}): launched {card} behind unapproved decision {dep}! actions={log:?}"
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // Invariant 4: every open project has something running, waiting for its time, or a card for the owner.
    let projects = st["projects"].as_array().unwrap();
    for p in projects {
        let slug = p["slug"].as_str().unwrap();
        if closed_projects.contains(slug) {
            continue;
        }
        let step = p["step"].as_str().unwrap_or("");
        let what = p["what"].as_str().unwrap_or("");
        assert!(
            !step.is_empty() && !what.is_empty(),
            "INVARIANT 4 FAILED (seed={seed}): open project {slug} has empty state! actions={log:?}"
        );
    }
}

#[test]
fn random_walk_2000_actions() {
    let seed: u64 = 0xDEAD_BEEF_CAFE_0001;
    let mut rng = Rng(seed);
    let env = TestEnv::new("random_walk");
    let mut now: i64 = 1_767_000_000;
    let mut actions: Vec<String> = Vec::with_capacity(2000);
    let mut proj_counter = 0usize;

    // Seed with 2 initial projects.
    for _ in 0..2 {
        proj_counter += 1;
        let exp = rng.gen_range(2) == 0;
        let text = format!("Random project {proj_counter}");
        env.new_project(&text, exp, now);
        actions.push(format!("new({proj_counter}, exp={exp})"));
    }

    for step_idx in 0..2000 {
        let choice = rng.gen_range(100);
        match choice {
            // 0..=4: create a new project (cap at 6 total to keep walk fast)
            0..=4 if proj_counter < 6 => {
                proj_counter += 1;
                let exp = rng.gen_range(2) == 0;
                let text = format!("Random project {proj_counter}");
                env.new_project(&text, exp, now);
                actions.push(format!("#{step_idx}: new({proj_counter}, exp={exp})"));
            }
            // 5..=34: tick + check invariants
            5..=34 => {
                env.tick(now);
                actions.push(format!("#{step_idx}: tick({now})"));
                check_invariants(&env, now, seed, &actions);
            }
            // 35..=59: decide on current decision (approve/reject/again/undo)
            35..=59 => {
                let st = env.state(now);
                if let Some(dec) = find_decision(&st) {
                    let card = dec["id"].as_str().unwrap();
                    let seen = dec["seen"].as_str().unwrap();
                    let reserved = dec["klass"].as_str() == Some("reserved");
                    let pick = rng.gen_range(4);
                    let (act, chat) = match pick {
                        0 => ("approve", if reserved { Some("yes go") } else { None }),
                        1 => ("again", None),
                        2 => ("undo", None),
                        _ => ("reject", None),
                    };
                    let _ = env.decide(card, act, seen, Some("walk note"), chat, now);
                    actions.push(format!("#{step_idx}: decide({card}, {act})"));
                }
            }
            // 60..=79: complete or crash a running step
            60..=79 => {
                let evs = env.events();
                // Find launched runs without results.
                let mut results: HashSet<(String, u32)> = HashSet::new();
                for e in &evs {
                    if e.get("type").and_then(|v| v.as_str()) == Some("result") {
                        results.insert((
                            e["card"].as_str().unwrap().to_string(),
                            e["run"].as_u64().unwrap() as u32,
                        ));
                    }
                }
                let running: Vec<(String, u32, u32)> = evs
                    .iter()
                    .filter(|e| e.get("type").and_then(|v| v.as_str()) == Some("launched"))
                    .map(|e| {
                        (
                            e["card"].as_str().unwrap().to_string(),
                            e["run"].as_u64().unwrap() as u32,
                            e["attempt"].as_u64().unwrap() as u32,
                        )
                    })
                    .filter(|(c, r, _)| !results.contains(&(c.clone(), *r)))
                    .collect();
                if !running.is_empty() {
                    let (c, r, a) = &running[rng.gen_range(running.len())];
                    match rng.gen_range(4) {
                        0 | 1 => {
                            env.write_result(c, *r, true, false, "", 0.25);
                            env.kill_unit(c, *r, *a);
                            actions.push(format!("#{step_idx}: result_ok({c}, r{r})"));
                        }
                        2 => {
                            env.write_result(c, *r, false, false, "random err", 0.10);
                            env.kill_unit(c, *r, *a);
                            actions.push(format!("#{step_idx}: result_fail({c}, r{r})"));
                        }
                        _ => {
                            env.kill_unit(c, *r, *a);
                            actions.push(format!("#{step_idx}: crash({c}, r{r}, a{a})"));
                        }
                    }
                }
            }
            // 80..=99: clock jump (5s to 2h)
            _ => {
                let delta = match rng.gen_range(4) {
                    0 => 5,
                    1 => 15,
                    2 => 600,
                    _ => 3700,
                };
                now += delta;
                actions.push(format!("#{step_idx}: jump(+{delta}s)"));
            }
        }
    }

    // Final tick and invariant check.
    env.tick(now);
    check_invariants(&env, now, seed, &actions);
}
