use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::store::{CardId, Slug};

#[derive(Clone, Debug)]
pub struct ExecOutput {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
}

impl ExecOutput {
    pub fn stderr_str(&self) -> String {
        String::from_utf8_lossy(&self.stderr).to_string()
    }
}

/// The only place in the codebase that spawns external programs.
pub fn run(
    program: &str,
    args: &[&str],
    stdin_data: Option<&[u8]>,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<ExecOutput, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Each child gets its own process group so a timeout can end all of its
    // descendants (a grandchild holding a pipe open would otherwise block us).
    cmd.process_group(0);
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn {program}: {e}"))?;

    let stdin_handle =
        child
            .stdin
            .take()
            .zip(stdin_data.map(|d| d.to_vec()))
            .map(|(mut stdin, data)| {
                thread::spawn(move || {
                    let _ = stdin.write_all(&data);
                    // Dropping stdin closes the pipe and tells the program input is over.
                })
            });

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let mut limited = pipe.take(max_output_bytes as u64);
            let _ = limited.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let mut limited = pipe.take(max_output_bytes as u64);
            let _ = limited.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    kill_process_group(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("wait failed for {program}: {e}")),
        }
    };

    if let Some(handle) = stdin_handle {
        let _ = handle.join();
    }

    Ok(ExecOutput {
        code: status.and_then(|s| s.code()).unwrap_or(-1),
        stdout: out_handle.join().unwrap_or_default(),
        stderr: err_handle.join().unwrap_or_default(),
        timed_out,
    })
}

fn kill_process_group(pid: u32) {
    let group = format!("-{pid}");
    let _ = Command::new("kill")
        .args(["-9", "--", &group])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn factory_bin() -> String {
    std::env::var("FACTORY_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/usr/bin/factory".to_string())
}

pub fn step_unit_name(card: &CardId, run: u32, attempt: u32) -> String {
    format!("factory-{}-{run}-{attempt}", card.unit_safe())
}

fn start_unit(unit: &str, runtime_max_sec: u64, sub_args: &[&str]) -> Result<(), String> {
    let unit_arg = format!("--unit={unit}");
    let limit_arg = format!("RuntimeMaxSec={runtime_max_sec}");
    let bin = factory_bin();
    // A unit does not inherit our environment: without this it would work on the default data folder.
    let home_arg = std::env::var("FACTORY_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| format!("--setenv=FACTORY_HOME={v}"));
    let mut args = vec!["--user", "--collect", &unit_arg, "-p", &limit_arg];
    args.extend(home_arg.as_deref());
    args.push(&bin);
    args.extend_from_slice(sub_args);
    let out = run(
        "systemd-run",
        &args,
        None,
        Duration::from_secs(30),
        64 * 1024,
    )?;
    if out.timed_out || out.code != 0 {
        return Err(format!(
            "systemd-run failed (code {}): {}",
            out.code,
            out.stderr_str().trim()
        ));
    }
    Ok(())
}

pub fn start_step_unit(
    card: &CardId,
    run_num: u32,
    attempt: u32,
    runtime_max_sec: u64,
) -> Result<(), String> {
    let unit = step_unit_name(card, run_num, attempt);
    let run_str = run_num.to_string();
    start_unit(&unit, runtime_max_sec, &["_run", card.as_str(), &run_str])
}

pub fn start_cleanup_unit(slug: &Slug, attempt: u32) -> Result<(), String> {
    let unit = format!("factory-clean-{slug}-{attempt}");
    start_unit(&unit, 600, &["_cleanup", slug.as_str()])
}

pub fn start_slow_unit(slot: i64) -> Result<(), String> {
    start_unit(&format!("factory-slow-{slot}"), 180, &["_slow"])
}

pub fn start_inventory_unit(date: &str) -> Result<(), String> {
    let unit = format!("factory-inventory-{date}");
    start_unit(&unit, 600, &["_inventory"])
}

pub fn start_sell_stop_unit(slug: &Slug) -> Result<(), String> {
    let unit = format!("factory-sell-stop-{slug}");
    start_unit(&unit, 300, &["_cleanup", slug.as_str()])
}

pub fn thought_unit_name(key: &str) -> String {
    let safe: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("factory-thought-{safe}")
}

pub fn start_thought_unit(key: &str) -> Result<(), String> {
    let unit = thought_unit_name(key);
    // The thought itself stops after 300 s and then says so.
    start_unit(&unit, 330, &["_think", key])
}

pub fn unit_is_alive(unit: &str) -> bool {
    matches!(
        run(
            "systemctl",
            &["--user", "is-active", "--quiet", unit],
            None,
            Duration::from_secs(10),
            4096,
        ),
        Ok(out) if !out.timed_out && out.code == 0
    )
}

pub fn stop_unit(unit: &str) -> Result<(), String> {
    let out = run(
        "systemctl",
        &["--user", "stop", unit],
        None,
        Duration::from_secs(15),
        16 * 1024,
    )?;
    if out.timed_out {
        return Err(format!("systemctl stop {unit} timed out"));
    }
    Ok(())
}

pub fn send_notification(message: &str) -> bool {
    if let Ok(out) = run(
        "hermes",
        &["send", "--to", "push", message],
        None,
        Duration::from_secs(15),
        16 * 1024,
    ) && !out.timed_out
        && out.code == 0
    {
        return true;
    }
    matches!(
        run(
            "notify-send",
            &["Factory", message],
            None,
            Duration::from_secs(10),
            16 * 1024,
        ),
        Ok(out) if !out.timed_out && out.code == 0
    )
}

pub fn open_app(url: &str) -> Result<(), String> {
    let app_arg = format!("--app={url}");
    for bin in ["/snap/bin/chromium", "chromium"] {
        if let Ok(out) = run(bin, &[&app_arg], None, Duration::from_secs(10), 16 * 1024)
            && !out.timed_out
            && out.code == 0
        {
            return Ok(());
        }
    }
    let out = run("xdg-open", &[url], None, Duration::from_secs(10), 16 * 1024)?;
    if out.timed_out || out.code != 0 {
        return Err(format!("failed to open {url}"));
    }
    Ok(())
}

pub const BUILD_HOST: &str = "203.0.113.14";

pub fn sell_node_ssh(remote: &str, timeout: Duration) -> Result<ExecOutput, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    let key = format!("{home}/.ssh/deploy_key");
    let known_hosts = format!("{home}/.ssh/target_known_hosts");
    let known_hosts_opt = format!("UserKnownHostsFile={known_hosts}");
    let target = format!("root@{BUILD_HOST}");
    let guarded = format!(r#"[ "$(hostname)" = sell-node ] && {{ {remote}; }}"#);
    run(
        "ssh",
        &[
            "-i",
            &key,
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            &known_hosts_opt,
            "-o",
            "ConnectTimeout=10",
            &target,
            &guarded,
        ],
        None,
        timeout,
        64 * 1024,
    )
}

pub fn hermes_words(
    brief_path: &Path,
    effort: &str,
    timeout: Duration,
) -> Result<ExecOutput, String> {
    let brief_arg = brief_path.to_string_lossy().to_string();
    run(
        "hermes",
        &[
            "chat",
            "--query-file",
            &brief_arg,
            "-Q",
            "--ignore-rules",
            "--max-turns",
            "1",
            "--source",
            "tool",
            "--reasoning",
            effort,
            "-t",
            "clarify",
            "-m",
            "claude-sonnet-5-5",
        ],
        None,
        timeout,
        4 * 1024 * 1024,
    )
}

pub fn shutdown_mirofish() -> Result<(), String> {
    let remote =
        "/usr/sbin/pct shutdown 902 --timeout 90 >/dev/null 2>&1; /usr/sbin/pct status 902";
    let out = sell_node_ssh(remote, Duration::from_secs(120))?;
    if out.timed_out {
        return Err("mirofish shutdown timed out".to_string());
    }
    if out.code != 0 {
        return Err(format!("mirofish shutdown failed (code {})", out.code));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stopped = stdout.lines().any(|line| {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("status:")
            .or_else(|| trimmed.strip_prefix("Status:"))
        {
            rest.trim().eq_ignore_ascii_case("stopped")
        } else {
            trimmed.eq_ignore_ascii_case("stopped")
        }
    });
    if !stopped {
        return Err("mirofish box did not report stopped".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_echoes_2mb_stdin_without_deadlock() {
        let payload = vec![b'x'; 2 * 1024 * 1024];
        let out = run(
            "cat",
            &[],
            Some(&payload),
            Duration::from_secs(15),
            3 * 1024 * 1024,
        )
        .expect("cat should run");
        assert!(!out.timed_out);
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout.len(), payload.len());
    }

    #[test]
    fn run_timeout_kills_grandchild_process_group() {
        let start = Instant::now();
        let out = run(
            "sh",
            &["-c", "sleep 60 & wait"],
            None,
            Duration::from_secs(1),
            16 * 1024,
        )
        .expect("sh should run");
        assert!(out.timed_out);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out command took {:?}",
            start.elapsed()
        );
    }
}
