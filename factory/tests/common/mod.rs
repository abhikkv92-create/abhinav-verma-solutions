#![allow(dead_code)]

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static COUNTER: AtomicU64 = AtomicU64::new(1);

pub struct TestEnv {
    pub root: PathBuf,
    pub home: PathBuf,
    pub fake_bin: PathBuf,
    pub fake_state: PathBuf,
}

impl TestEnv {
    pub fn new(name: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let root = std::env::temp_dir().join(format!("factory-test-{name}-{pid}-{id}"));
        let home = root.join("home");
        let fake_bin = root.join("fake_bin");
        let fake_state = root.join("fake_state");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&fake_bin).unwrap();
        fs::create_dir_all(fake_state.join("alive")).unwrap();

        let env = Self {
            root,
            home,
            fake_bin,
            fake_state,
        };
        env.install_fakes();
        env
    }

    fn write_script(&self, name: &str, body: &str) {
        let path = self.fake_bin.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn install_fakes(&self) {
        let st = self.fake_state.to_string_lossy().to_string();

        self.write_script(
            "systemd-run",
            &format!(
                r#"
echo "$@" >> "{st}/systemd-run.log"
if [ -f "{st}/fail_systemd_run" ]; then
  exit 1
fi
unit=""
for arg in "$@"; do
  case "$arg" in
    --unit=*) unit="${{arg#--unit=}}" ;;
  esac
done
case "$unit" in
  factory-thought-*)
    if [ -f "{st}/hang_thoughts" ]; then
      touch "{st}/alive/$unit"
      exit 0
    fi
    # Like the real one: options first, own environment, only --setenv is passed on.
    data=""
    while :; do
      case "$1" in
        -p) shift 2 ;;
        --setenv=FACTORY_HOME=*) data="${{1#--setenv=FACTORY_HOME=}}"; shift ;;
        -*) shift ;;
        *) break ;;
      esac
    done
    env -u FACTORY_HOME ${{data:+FACTORY_HOME="$data"}} "$@"
    exit 0
    ;;
esac
if [ -n "$unit" ]; then
  touch "{st}/alive/$unit"
fi
exit 0
"#
            ),
        );

        self.write_script(
            "systemctl",
            &format!(
                r#"
echo "$@" >> "{st}/systemctl.log"
if [ "$2" = "is-active" ]; then
  unit="$4"
  if [ -f "{st}/alive/$unit" ]; then
    exit 0
  else
    exit 3
  fi
fi
if [ "$2" = "stop" ]; then
  unit="$3"
  rm -f "{st}/alive/$unit"
  echo "$unit" >> "{st}/stopped.log"
  exit 0
fi
exit 0
"#
            ),
        );

        self.write_script(
            "hermes",
            &format!(
                r#"
echo "$@" >> "{st}/notify.log"
exit 0
"#
            ),
        );

        self.write_script(
            "notify-send",
            &format!(
                r#"
echo "$@" >> "{st}/notify.log"
exit 0
"#
            ),
        );

        for prog in ["free-ask", "worker-ide", "ssh", "mirofish-run", "python3"] {
            self.write_script(
                prog,
                &format!(
                    r#"
echo "{prog} $@" >> "{st}/other.log"
exit 0
"#
                ),
            );
        }
    }

    pub fn path_env(&self) -> String {
        let orig = std::env::var("PATH").unwrap_or_default();
        format!("{}:{orig}", self.fake_bin.display())
    }

    pub fn run(&self, args: &[&str], now: i64) -> Output {
        let bin = env!("CARGO_BIN_EXE_factory");
        Command::new(bin)
            .args(args)
            .env("FACTORY_HOME", &self.home)
            .env("FACTORY_NOW", now.to_string())
            .env("FACTORY_BIN", bin)
            .env("PATH", self.path_env())
            .output()
            .expect("failed to run factory binary")
    }

    pub fn run_ok(&self, args: &[&str], now: i64) -> String {
        let out = self.run(args, now);
        assert!(
            out.status.success(),
            "factory {:?} failed: stdout={} stderr={}",
            args,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    pub fn new_project(&self, text: &str, experiment: bool, now: i64) -> String {
        if experiment {
            self.run_ok(&["new", text, "--experiment"], now)
        } else {
            self.run_ok(&["new", text], now)
        }
    }

    pub fn tick_once(&self, now: i64) {
        self.run_ok(&["tick"], now);
    }

    pub fn tick(&self, now: i64) {
        self.run_ok(&["tick"], now);
        if self.fake_state.join("hang_thoughts").exists() {
            return;
        }
        // If tick started a synchronous thought unit, run up to 2 follow-up ticks
        // so the thought result is collected and gated steps/releases proceed.
        for _ in 0..8 {
            let evs = self.events();
            let thinking = count_events(&evs, "thinking", None);
            let thought = count_events(&evs, "thought", None);
            if thinking > thought {
                self.run_ok(&["tick"], now);
            } else {
                break;
            }
        }
    }

    pub fn state(&self, now: i64) -> Value {
        let s = self.run_ok(&["state"], now);
        serde_json::from_str(&s).expect("state output is valid JSON")
    }

    pub fn decide(
        &self,
        card: &str,
        choice: &str,
        seen: &str,
        note: Option<&str>,
        chat: Option<&str>,
        now: i64,
    ) -> (bool, Value) {
        let mut args = vec!["decide", card, choice, "--seen", seen];
        if let Some(n) = note {
            args.push("--note");
            args.push(n);
        }
        // The command always needs the owner's words; tests that check this pass Some("").
        args.push("--chat");
        args.push(chat.unwrap_or("test words"));
        let out = self.run(&args, now);
        let val: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
            panic!(
                "decide output not JSON: stdout={} stderr={}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (out.status.success(), val)
    }

    pub fn write_result(
        &self,
        card: &str,
        run: u32,
        ok: bool,
        quota: bool,
        reason: &str,
        usd: f64,
    ) {
        let dir = self.home.join("runs").join(card).join(run.to_string());
        fs::create_dir_all(&dir).unwrap();
        let val = json!({
            "ok": ok,
            "quota": quota,
            "reason": reason,
            "model": "test-model",
            "usd": usd,
            "session": "sess-1"
        });
        fs::write(
            dir.join("result.json"),
            serde_json::to_string_pretty(&val).unwrap(),
        )
        .unwrap();
    }

    pub fn kill_unit(&self, card: &str, run: u32, attempt: u32) {
        let safe = card.replace('.', "_");
        let unit = format!("factory-{safe}-{run}-{attempt}");
        let _ = fs::remove_file(self.fake_state.join("alive").join(unit));
    }

    pub fn events(&self) -> Vec<Value> {
        let path = self.home.join("events.jsonl");
        let Ok(text) = fs::read_to_string(path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect()
    }

    pub fn append_raw_events_line(&self, line: &str) {
        let path = self.home.join("events.jsonl");
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(line.as_bytes()).unwrap();
    }

    pub fn read_log(&self, name: &str) -> String {
        fs::read_to_string(self.fake_state.join(name)).unwrap_or_default()
    }

    pub fn set_fail_systemd_run(&self, fail: bool) {
        let p = self.fake_state.join("fail_systemd_run");
        if fail {
            fs::write(p, "1").unwrap();
        } else {
            let _ = fs::remove_file(p);
        }
    }

    pub fn project_dir(&self, slug: &str) -> PathBuf {
        self.home.join("projects").join(slug)
    }

    pub fn events_path(&self) -> PathBuf {
        self.home.join("events.jsonl")
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn count_events(events: &[Value], ty: &str, card: Option<&str>) -> usize {
    events
        .iter()
        .filter(|e| {
            e.get("type").and_then(|v| v.as_str()) == Some(ty)
                && card
                    .map(|c| e.get("card").and_then(|v| v.as_str()) == Some(c))
                    .unwrap_or(true)
        })
        .count()
}

pub fn find_decision(state: &Value) -> Option<&Value> {
    let d = state.get("decision")?;
    if d.is_null() { None } else { Some(d) }
}

pub fn ensure_file(path: &Path, content: &str) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, content).unwrap();
}
