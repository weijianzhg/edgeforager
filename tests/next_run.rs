#![cfg(analyst_host)]
mod common;

use anyhow::Result;
use common::{DashboardHarness, cli_command};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[test]
fn forecast_tracks_watcher_state_without_editing_projects() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let saved = cli_command(home)
        .args([
            "setup",
            "--non-interactive",
            "--markets",
            "stocks",
            "--stocks",
            "AMD",
            "--mandate",
            "Test",
        ])
        .output()?;
    assert!(saved.status.success(), "{saved:?}");
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let project = || -> Result<Value> { Ok(dash.get_json("/api/summary")?["mandates"][0].clone()) };
    let idle = project()?;
    assert!(idle["next_run"].is_null());
    let state = home.join("state");
    let lock = fs::File::create(state.join("watch.lock"))?;
    lock.lock()?;
    let next = chrono::Utc::now().timestamp() + 50;
    fs::write(
        state.join("watch-next.json"),
        json!({"default":[idle["settings"]["interval"],next]}).to_string(),
    )?;
    let active = project()?;
    assert_eq!(active["revision"], idle["revision"]);
    assert_eq!(
        chrono::DateTime::parse_from_rfc3339(active["next_run"].as_str().unwrap())?.timestamp(),
        next
    );
    fs::write(state.join("research-mode.json"), r#""paused""#)?;
    assert_eq!(project()?, idle);
    Ok(())
}
