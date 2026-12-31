//! An opt-in desktop observer. Only fixed labels cross the pipe to GTK.
use crate::activity::{self, Active, ScanPhase, Work};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    time::Duration,
};

#[derive(clap::Args)]
pub struct Options {
    /// Cycle through simulated activity without reading the research profile
    #[arg(long)]
    demo: bool,
    /// Disable animation and automatic movement
    #[arg(long, conflicts_with = "roam")]
    still: bool,
    /// Drift along the desktop while working, where window positioning is supported
    #[arg(long)]
    roam: bool,
}

// Pose, compact caption and click detail. Never include job or profile strings.
type Status = (&'static str, &'static str, &'static str);
const WATCH: Status = ("idle", "Monitoring", "Between scans");
const COLLECT: Status = ("busy", "Collecting", "Fetching market data");
const ANALYSE: Status = ("busy", "Researching", "Analysing evidence");
const REVIEW: Status = ("busy", "Reviewing", "Checking the analysis");
const STUDY: Status = ("busy", "Studying", "Comparing past data");
const DEMO: [Status; 5] = [WATCH, COLLECT, ANALYSE, REVIEW, STUDY];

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

fn current() -> Result<Status> {
    let active = activity::snapshot(&crate::state().join("activity"))?;
    Ok(describe(&active, &crate::control::local_status()?))
}

impl Options {
    pub fn run(self) -> Result<()> {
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
        command.arg("-I").arg(script).stdin(Stdio::piped());
        if self.still {
            command.arg("--still");
        }
        if self.roam {
            command.arg("--roam");
        }
        if self.demo {
            command.arg("--demo");
        }
        let mut child = command
            .spawn()
            .context("Mo needs Python 3 and GTK. See docs/mascot.md")?;
        let mut pipe = child.stdin.take().unwrap();
        let mut last = None;
        let mut tick = 0usize;
        while child.try_wait()?.is_none() {
            let status = if self.demo {
                DEMO[(tick / 4) % DEMO.len()]
            } else {
                current().unwrap_or(("rest", "Unavailable", "Cannot read activity"))
            };
            if last != Some(status) {
                let line = serde_json::to_string(&status)?;
                if writeln!(pipe, "{line}").is_err() {
                    break;
                }
                last = Some(status);
            }
            tick += 1;
            std::thread::sleep(Duration::from_secs(1));
        }
        drop(pipe);
        ensure!(
            child.wait()?.success(),
            "Mo could not run. See docs/mascot.md"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
