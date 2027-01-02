//! Desktop research controls. Only fixed labels and actions cross the GTK pipes.
use crate::activity::{self, Active, ScanPhase, Work};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(clap::Args)]
pub struct Options {
    /// Disable animation inside the cube
    #[arg(long)]
    still: bool,
    /// Loopback port for Open Dashboard
    #[arg(long, default_value_t = 18895, value_parser = clap::value_parser!(u16).range(1..))]
    port: u16,
    #[arg(long, hide = true)]
    worker: bool,
}

// Pose, compact caption and click detail. Never include job or profile strings.
type Status = (&'static str, &'static str, &'static str);
const WATCH: Status = ("idle", "Monitoring", "Between scans");
const COLLECT: Status = ("busy", "Collecting", "Fetching market data");
const ANALYSE: Status = ("busy", "Researching", "Analysing evidence");
const REVIEW: Status = ("busy", "Reviewing", "Checking the analysis");
const STUDY: Status = ("busy", "Studying", "Comparing past data");

fn describe(active: &Active, control: &Value) -> Status {
    let busy =
        active.scans > 0 || active.study || active.collectors > 0 || control["validating"] == true;
    let finishing = ("busy", "Finishing", "Wrapping up work");
    if control["mode"] == "stopped" {
        return if busy || control["workers"] == true || control["watching"] == true {
            finishing
        } else {
            ("rest", "Stopped", "Research is off")
        };
    }
    if control["mode"] == "paused" || control["hours"]["open"] == false {
        return if busy {
            finishing
        } else if control["mode"] == "paused" {
            ("rest", "Paused", "Research is on hold")
        } else {
            ("rest", "Resting", "Outside working hours")
        };
    }
    if control["validating"] == true {
        return ("busy", "Testing", "Running a backtest");
    }
    if active.study && active.scans > 0 {
        return ("busy", "Researching", "Scan and study");
    }
    if active.study {
        return STUDY;
    }
    if active.scans > 1 {
        return ("busy", "Researching", "Multiple active scans");
    }
    if active.scans > 0 {
        for job in &active.jobs {
            if let Work::Scan { phase, .. } = &job.work {
                return match phase {
                    ScanPhase::Preparing => ("busy", "Preparing", "Setting up a scan"),
                    ScanPhase::Planning => ("busy", "Planning", "Choosing checks"),
                    ScanPhase::Analyst => ANALYSE,
                    ScanPhase::Verifier | ScanPhase::Reviewing { .. } => REVIEW,
                    ScanPhase::Finishing => ("busy", "Finishing", "Making final checks"),
                    ScanPhase::Insights => ("busy", "Reviewing", "Reviewing market signals"),
                    ScanPhase::Briefing => ("busy", "Writing", "Writing a briefing"),
                    ScanPhase::Prices => ("busy", "Scanning", "Checking prices"),
                };
            }
        }
        return ("busy", "Scanning", "Scan in progress");
    }
    if active.collectors > 0 {
        return COLLECT;
    }
    if control["watching"] == true {
        return WATCH;
    }
    if control["workers"] == true {
        return ("busy", "Preparing", "Starting research");
    }
    ("idle", "Idle", "No active research")
}

fn next_action(active: &Active, c: &Value) -> Option<&'static str> {
    let running = c["watching"] == true || c["workers"] == true || active.study || active.scans > 0;
    match c["mode"].as_str()? {
        "enabled" if running || (c["scheduled"] == true && c["configured"] == true) => {
            Some("pause")
        }
        "paused" if running || c["configured"] == true => Some("resume"),
        "stopped" if !running && c["configured"] == true => Some("restart"),
        "enabled" if c["configured"] == true => Some("start"),
        _ => None,
    }
}

fn snapshot(scheduled: bool) -> Result<(Status, Option<&'static str>)> {
    let active = activity::snapshot(&crate::state().join("activity"))?;
    let mut c = crate::control::local_status()?;
    c["scheduled"] = json!(scheduled);
    let action = next_action(&active, &c);
    let status = match describe(&active, &c) {
        ("idle", "Idle", _) if c["configured"] == false => {
            ("idle", "Setup needed", "Run edgeforager setup")
        }
        ("idle", "Idle", _) if scheduled => ("idle", "Scheduled", "Between scans"),
        status => status,
    };
    Ok((status, action))
}

fn change(action: &str) -> Result<()> {
    // Refuse stale clicks and send only known transitions to the dashboard controller.
    let previous = match action {
        "pause" | "start" => "enabled",
        "resume" => "paused",
        "restart" => "stopped",
        _ => anyhow::bail!("Unknown Mo action"),
    };
    ensure!(
        snapshot(crate::control::scheduled())?.1 == Some(action),
        "Research changed"
    );
    fs::create_dir_all(crate::state())?;
    crate::control::change(&json!({"action": action, "previous": previous}))
}

fn silent(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn dashboard(port: u16) -> Result<()> {
    use std::io::Read;
    use wait_timeout::ChildExt;
    let url = format!("http://127.0.0.1:{port}/");
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()?;
    let running = || -> Result<bool> {
        let response = match client.get(format!("{url}mo.json")).send() {
            Err(e) if e.is_connect() => return Ok(false),
            other => other?,
        };
        ensure!(
            response.status().is_success(),
            "Unexpected dashboard response"
        );
        let data: Value = serde_json::from_reader(response.take(256 * 1024))?;
        ensure!(
            data["research"]["mode"].is_string() && data["scans"].is_number(),
            "Unexpected service"
        );
        Ok(true)
    };
    if !running()? {
        let mut server = silent(std::env::current_exe()?)
            .args(["dashboard", "--port", &port.to_string()])
            .spawn()?;
        // Keep a dashboard launched on demand available after Mo closes.
        thread::spawn(move || {
            let _ = server.wait();
        });
        let mut ready = false;
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(100));
            if running()? {
                ready = true;
                break;
            }
        }
        ensure!(ready, "Dashboard unavailable");
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut browser = silent(opener).arg(url).spawn()?;
    // Some desktop openers remain attached to the browser until it closes.
    if let Some(status) = browser.wait_timeout(Duration::from_millis(500))? {
        ensure!(status.success(), "Browser failed to open");
    } else {
        thread::spawn(move || {
            let _ = browser.wait();
        });
    }
    Ok(())
}

// The parent waits for a mapped GTK window, not merely a successful spawn.
fn messages(output: std::process::ChildStdout) -> mpsc::Receiver<String> {
    let (send, recv) = mpsc::sync_channel(8);
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    recv
}

impl Options {
    pub fn run(self) -> Result<()> {
        if !self.worker {
            let mut command = silent(std::env::current_exe()?);
            command.args(["mo", "--worker", "--port", &self.port.to_string()]);
            if self.still {
                command.arg("--still");
            }
            let mut child = command.stdout(Stdio::piped()).spawn()?;
            let ready = messages(child.stdout.take().unwrap());
            if ready.recv_timeout(Duration::from_secs(12)).as_deref() != Ok("ready") {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!(
                    "Mo could not open. Check your desktop session, Python 3, GTK 3 and librsvg. See docs/mascot.md"
                );
            }
            return Ok(());
        }
        // SAFETY: the freshly exec'd worker starts a new session without a controlling terminal.
        if unsafe { libc::setsid() } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let dir = tempfile::Builder::new()
            .prefix("edgeforager-mo-")
            .tempdir()?;
        let script = dir.path().join("pet.py");
        fs::write(&script, include_bytes!("mo/pet.py"))?;
        fs::write(
            dir.path().join("mo.svg"),
            include_bytes!("../src/assets/mo.svg"),
        )?;
        let mut command = Command::new("python3");
        command
            .arg("-I")
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if self.still {
            command.arg("--still");
        }
        let mut child = command
            .spawn()
            .context("Mo needs Python 3 and GTK. See docs/mascot.md")?;
        let mut pipe = child.stdin.take().unwrap();
        let events = messages(child.stdout.take().unwrap());
        if events.recv_timeout(Duration::from_secs(10)).as_deref() != Ok("ready") {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Mo failed to open");
        }
        println!("ready");
        std::io::stdout().flush()?;

        let mut last = None;
        let mut reply = None;
        let mut timer = false;
        let mut check_timer = Instant::now();
        loop {
            if Instant::now() >= check_timer {
                timer = crate::control::scheduled();
                check_timer = Instant::now() + Duration::from_secs(30);
            }
            let state =
                snapshot(timer).unwrap_or((("rest", "Unavailable", "Cannot read activity"), None));
            if last != Some(state) || reply.is_some() {
                let line = json!({"status":state.0,"action":state.1,"reply":reply.take()});
                if writeln!(pipe, "{line}").is_err() {
                    break;
                }
                last = Some(state);
            }
            match events.recv_timeout(Duration::from_secs(1)) {
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(event) => {
                    reply = Some(if event == "dashboard" {
                        if dashboard(self.port).is_ok() {
                            ""
                        } else {
                            "Dashboard unavailable"
                        }
                    } else if change(&event).is_ok() {
                        ""
                    } else {
                        "Check dashboard"
                    });
                    check_timer = Instant::now();
                }
            }
        }
        drop(pipe);
        child.wait()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn research_button_follows_the_watcher_and_saved_mode() {
        let active = Active::default();
        let mut c = json!({"mode":"enabled","configured":false});
        assert_eq!(next_action(&active, &c), None);
        c["configured"] = json!(true);
        assert_eq!(next_action(&active, &c), Some("start"));
        c["scheduled"] = json!(true);
        assert_eq!(next_action(&active, &c), Some("pause"));
        c["scheduled"] = json!(false);
        c["watching"] = json!(true);
        assert_eq!(next_action(&active, &c), Some("pause"));
        c["mode"] = json!("paused");
        assert_eq!(next_action(&active, &c), Some("resume"));
        c["mode"] = json!("stopped");
        assert_eq!(next_action(&active, &c), None);
        c["watching"] = json!(false);
        assert_eq!(next_action(&active, &c), Some("restart"));
    }

    #[test]
    fn monitoring_is_not_research_and_pause_waits_for_cleanup() {
        let mut active = Active::default();
        let mut status = json!({"mode":"enabled", "watching":true});
        assert_eq!(describe(&active, &status), WATCH);
        active.collectors = 1;
        assert_eq!(describe(&active, &status), COLLECT);
        active.study = true;
        assert_eq!(describe(&active, &status), STUDY);
        status["mode"] = json!("paused");
        assert_eq!(describe(&active, &status).1, "Finishing");
        active = Active::default();
        assert_eq!(describe(&active, &status).1, "Paused");
        status["mode"] = json!("stopped");
        assert_eq!(describe(&active, &status).1, "Finishing");
        status["watching"] = json!(false);
        assert_eq!(describe(&active, &status).1, "Stopped");
        assert_eq!(
            describe(&active, &json!({"hours":{"open":false}})).0,
            "rest"
        );
        assert_eq!(describe(&active, &json!({"validating":true})).1, "Testing");
    }

    #[test]
    fn follows_locked_jobs_without_disclosing_private_fields() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join("scan-test");
        let lock = fs::File::create(&marker)?;
        lock.lock()?;
        let status = || -> Result<Status> {
            Ok(describe(
                &activity::snapshot(dir.path())?,
                &json!({"mode":"enabled"}),
            ))
        };
        assert_eq!(status()?.1, "Scanning");
        for (phase, expected) in [("analyst", ANALYSE), ("verifier", REVIEW)] {
            let record =
                json!({"kind":"scan","phase":phase,"mandate":"private-id","prompt":"private"});
            fs::write(&marker, record.to_string())?;
            assert_eq!(status()?, expected);
        }
        drop(lock);
        assert_eq!(status()?.1, "Idle");
        Ok(())
    }
}
