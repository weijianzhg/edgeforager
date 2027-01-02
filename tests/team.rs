#![cfg(analyst_host)]
//! Exercise the local dashboard with offline, temporary catalog fixtures.
mod common;
use anyhow::Result;
use common::{DashboardHarness, cli_command};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[test]
fn team_choices_require_session_and_fresh_revision_and_leave_projects_unchanged() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let catalog: Value = serde_json::from_str(include_str!("../config/models.json"))?;
    let default = "inkling-2-mini";
    let alternative = "muse-glimmer-1.5-30b";
    // Presence checks only. The settings API must never start inference.
    for id in [default, alternative] {
        let relative = catalog["models"][id]["model_path"]
            .as_str()
            .unwrap()
            .strip_prefix("~/")
            .unwrap();
        let marker = home.join(relative);
        fs::create_dir_all(marker.parent().unwrap())?;
        fs::write(marker, b"fixture")?;
    }
    let setup = cli_command(home)
        .args([
            "setup",
            "--non-interactive",
            "--model",
            default,
            "--markets",
            "stocks",
            "--stocks",
            "AMD",
            "--mandate",
            "PRIVATE TEST",
        ])
        .output()?;
    assert!(setup.status.success(), "{setup:?}");
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let summary = dash.get_json("/api/summary")?;
    let first = dash.get_json("/api/team")?;
    assert_eq!(first["configured"], true);
    assert_eq!(first["default"], default);
    assert!(!first.to_string().contains("PRIVATE TEST"));
    assert!(!first.to_string().contains("model_path"));
    assert_eq!(
        first["roles"],
        json!({"chat":null,"research":null,"verifier":null,"planner":null})
    );
    let mut changes =
        json!({"default":default,"revision":first["revision"],"roles":first["roles"]});
    changes["roles"]["verifier"] = json!(alternative);
    assert_eq!(
        dash.post_with_headers("/api/team", &dash.url, "wrong", &changes)?
            .status(),
        400
    );
    changes["roles"]["chat"] = json!("not-an-installed-model");
    assert_eq!(dash.post_json("/api/team", &changes)?.status(), 400);
    assert_eq!(dash.get_json("/api/team")?, first);
    changes["roles"]["chat"] = json!(alternative);
    let updated: Value = dash
        .post_json("/api/team", &changes)?
        .error_for_status()?
        .json()?;
    assert_eq!(updated["roles"], changes["roles"]);
    assert_eq!(dash.get_json("/api/team")?, updated);
    assert_eq!(dash.post_json("/api/team", &changes)?.status(), 400);
    let next = dash.get_json("/api/summary")?;
    assert_eq!(next["model"], alternative);
    assert_eq!(next["research_model"], default);
    assert_eq!(next["mandates"], summary["mandates"]);
    let reset =
        json!({"default":alternative,"revision":updated["revision"],"roles":first["roles"]});
    dash.post_json("/api/team", &reset)?.error_for_status()?;
    let next = dash.get_json("/api/summary")?;
    assert_eq!(next["model"], alternative);
    assert_eq!(next["research_model"], alternative);
    Ok(())
}
