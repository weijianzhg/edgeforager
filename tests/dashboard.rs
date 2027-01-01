#![cfg(analyst_host)]

//! Exercise the local dashboard server with isolated, offline profiles.
//! Each test covers one dashboard subsystem so failures pinpoint the regression.

mod common;

use anyhow::Result;
use common::{DashboardHarness, cli_command, wait_until};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

fn setup_custom_profile(home: &Path) -> Result<()> {
    let out = cli_command(home)
        .args([
            "setup",
            "--non-interactive",
            "--markets",
            "stocks",
            "--stocks",
            "AMD",
            "--mandate",
            "PRIVATE TEST",
        ])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    Ok(())
}

fn setup_starter_profile(home: &Path) -> Result<()> {
    let out = cli_command(home)
        .args(["setup", "--non-interactive", "--model", "inkling-2-mini"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    Ok(())
}

fn roster(dash: &DashboardHarness) -> Result<Value> {
    // Compare saved project settings. The live scheduler projection changes
    // independently of edits and is covered by tests/next_run.rs.
    let mut projects = dash.get_json("/api/summary")?["mandates"].take();
    for project in projects.as_array_mut().unwrap() {
        project.as_object_mut().unwrap().remove("next_run");
    }
    Ok(projects)
}

fn save_project(dash: &DashboardHarness, data: Value) -> Result<Value> {
    let response = dash.post_json("/api/mandates", &data)?;
    let status = response.status();
    let result: Value = response.json()?;
    assert!(status.is_success(), "{status}: {result}");
    Ok(result)
}

fn delete_project(project: &Value) -> Value {
    json!({"action":"delete","id":project["id"],"revision":project["revision"]})
}

fn reset_defaults(projects: &Value) -> Value {
    let revisions: Vec<_> = projects
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["revision"])
        .collect();
    json!({"action":"reset_defaults","revisions":revisions})
}

#[test]
fn starter_dashboard_serves_assets_and_manages_movement_watch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_starter_profile(home)?;

    fs::create_dir_all(home.join("sources"))?;
    fs::write(
        home.join("sources/latest.json"),
        r#"{"topic":"gold","cards":[{"summary_line":"Gold & silver <sample>"}]}"#,
    )?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    assert!(dash.html.contains("Gold &amp; silver &lt;sample&gt;"));
    assert!(dash.html.contains(r#"data-cli="edgeforager""#));
    assert!(!dash.html.contains("./edgeforager "));
    assert!(dash.html.contains(r#"href="/providers""#));
    let settings = dash.get_raw("/providers")?.error_for_status()?.text()?;
    assert_eq!(settings.matches("type=\"checkbox\"").count(), 34);
    let revision = settings
        .split("name=\"revision\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let post = |origin: &str, token: &str, choice: &str| {
        dash.client
            .post(format!("{}/providers", dash.url))
            .header("Origin", origin)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(format!(
                "token={token}&revision={revision}&provider={choice}"
            ))
            .send()
    };
    assert_eq!(
        post("https://example.org", &dash.token, "fred")?.status(),
        400
    );
    assert_eq!(post(&dash.url, "wrong", "fred")?.status(), 400);
    assert_eq!(post(&dash.url, &dash.token, "unknown")?.status(), 400);
    assert!(!home.join("sources/providers.json").exists());
    assert_eq!(post(&dash.url, &dash.token, "fred")?.status(), 200);
    assert_eq!(post(&dash.url, &dash.token, "bis")?.status(), 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(home.join("sources/providers.json"))?)?,
        json!(["fred"])
    );
    assert!(!dash.token.is_empty() && !dash.token.contains("{{"));
    assert!(dash.html.contains("src=\"/logo.svg\""));
    assert!(!dash.html.contains(r#"data-view="validation""#));
    assert!(dash.html.contains(r#"<dialog id="validation""#));
    assert!(dash.html.contains("Include related news"));
    let overview = dash
        .html
        .split_once(r#"id="workspace-bar""#)
        .unwrap()
        .1
        .split_once(r#"id="project-overview""#)
        .unwrap()
        .0;
    assert_eq!(overview.matches(r##"href="#/schedule""##).count(), 1);
    assert!(!dash.html.contains("workflow-preview"));
    assert!(dash.html.contains("Workflow run log"));
    assert!(dash.html.contains(r#"id="workflow-plans""#));
    assert!(!dash.html.contains("Latest checks"));
    assert!(!dash.html.contains("activity-links"));
    assert!(overview.contains(r##"id="project-instructions" href="#/private""##));
    assert!(!overview.contains(r#"id="project-question""#));
    assert!(!overview.contains(r#"id="project-next""#));
    assert!(!dash.html.contains(r#"id="finding-mandate""#));
    assert!(!overview.contains(r#"id="workflow-open""#));
    assert!(dash.html.contains(r#"id="project-delete""#));
    assert!(dash.html.contains(r#"id="reset-defaults""#));
    let picker = dash.html.find(r#"id="mandate-list""#).unwrap();
    let tabs = dash.html.find(r#"aria-label="Project settings""#).unwrap();
    assert!(picker < tabs);
    let profile = dash.html.find(r#"aria-label="Profile settings""#).unwrap();
    let scope = dash.html[tabs..profile]
        .split("id=\"profile-heading\"")
        .next()
        .unwrap();
    for tab in [
        "Instructions",
        "Data feeds",
        "Scan schedule",
        "Private files",
    ] {
        assert!(scope.contains(&format!(">{tab}</a>")));
    }
    assert!(!scope.contains("Working hours") && !scope.contains("Alerts"));
    assert!(dash.html[tabs..].contains("Provider access"));
    assert!(dash.html[tabs..].contains(r##"href="#/schedule""##));
    assert_eq!(dash.html.matches(r#"class="feed-group""#).count(), 6);
    assert!(!dash.html.contains("QQQ benchmark only"));
    for etf in ["QQQ", "SPY", "DIA", "IWM"] {
        assert!(
            dash.html
                .contains(&format!(r#"name="benchmark" value="{etf}""#))
        );
    }
    assert!(dash.html.contains("<h1>Market <em>research.</em></h1>"));

    for asset in [
        "logo.svg",
        "favicon.svg",
        "mo-solo.png",
        "Inter.woff2",
        "Mono.woff2",
        "Source.woff2",
        "style.css",
        "app.js",
        "files.js",
        "projects.js",
        "workflow.js",
        "schedule.js",
        "feed-catalog.js",
        "activity.js",
        "swarm.js",
        "timeline.js",
        "reports.js",
        "validation.js",
    ] {
        let bytes = dash
            .get_raw(&format!("/{asset}"))?
            .error_for_status()?
            .bytes()?;
        assert!(!bytes.is_empty(), "empty asset: {asset}");
    }

    let list = roster(&dash)?;
    assert_eq!(list.as_array().unwrap().len(), 3);
    let insights = &list[2];
    assert_eq!(insights["enabled"], true);
    assert_eq!(insights["settings"]["interval"], 300);
    assert!(dash.get_raw("/market.js")?.status().is_success());
    assert_eq!(list[0]["enabled"], false);
    let starter = &list[1];
    assert_eq!(starter["enabled"], true);
    assert_eq!(
        starter["settings"]["markets"],
        json!(["prediction-markets"])
    );
    assert_eq!(
        starter["settings"]["extras"],
        json!(["event-moves", "event-news"])
    );
    assert_eq!(starter["settings"]["interval"], 600);
    let presets = dash
        .html
        .split(r#"id="scan-presets""#)
        .nth(1)
        .unwrap()
        .split("</div>")
        .next()
        .unwrap();
    for minutes in [10, 15] {
        assert!(presets.contains(&format!(
            r#"value="{}">{minutes} min</button>"#,
            minutes * 60
        )));
    }
    for key in ["stocks", "commodities", "event_ids", "rss", "topics"] {
        assert_eq!(starter["settings"][key], json!([]));
    }

    // Without weights or OpenShell, a movement-only watch starts and stops cleanly.
    let research = |action: &str| -> Result<Value> {
        Ok(dash
            .post_json(
                "/api/research",
                &json!({"action": action, "previous": "enabled"}),
            )?
            .error_for_status()?
            .json::<Value>()?["research"]
            .clone())
    };
    let started = research("start")?;
    let stopped = research("stop")?;
    assert_eq!(started["watching"], true);
    assert_eq!(stopped["mode"], "stopped");

    // Toggling and copying starters preserve the original settings.
    for built in [starter, insights] {
        assert_eq!(built["built_in"], true);
        let toggle = |watch: &Value, enabled: bool| -> Result<Value> {
            Ok(dash
                .post_json(
                    "/api/mandates",
                    &json!({"action":"enable", "id":watch["id"],
                "revision":watch["revision"],"enabled":enabled}),
                )?
                .error_for_status()?
                .json()?)
        };
        let paused = toggle(built, false)?;
        assert_eq!(paused["enabled"], false);
        setup_starter_profile(home)?;
        assert!(roster(&dash)?.as_array().unwrap().contains(&paused));
        assert_eq!(toggle(&paused, true)?, *built);
        let copy: Value = dash
            .post_json(
                "/api/mandates",
                &json!({"action":"create","from":built["id"],
            "revision":built["revision"],"name":"Editable copy","question":built["question"]}),
            )?
            .error_for_status()?
            .json()?;
        assert_ne!(copy["built_in"], true);
        assert_eq!(copy["enabled"], false);
        assert_eq!(copy["settings"], built["settings"]);
        let mut settings = copy["settings"].clone();
        settings["interval"] = json!(3600);
        let edited: Value = dash
            .post_json(
                "/api/mandates",
                &json!({"action":"feeds","id":copy["id"],
            "revision":copy["revision"],"settings":settings}),
            )?
            .error_for_status()?
            .json()?;
        assert_eq!(edited["settings"]["interval"], 3600);
        dash.post_json(
            "/api/mandates",
            &json!({"action":"delete","id":edited["id"],
            "revision":edited["revision"]}),
        )?
        .error_for_status()?;
        assert_eq!(roster(&dash)?, list);
    }
    Ok(())
}

#[test]
fn starter_edits_survive_reload_and_reset_only_restores_the_two_defaults() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_starter_profile(home)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let original = roster(&dash)?;
    let mut edited = original.clone();
    let stale_reset = reset_defaults(&original);
    for i in [1, 2] {
        let project = &original[i];
        let renamed = save_project(
            &dash,
            json!({
                "action":"edit", "id":project["id"], "revision":project["revision"],
                "name":format!("Watch {i}"), "question":format!("Custom instructions {i}")
            }),
        )?;
        assert_eq!(renamed["id"], project["id"]);
        assert_eq!(renamed["question"], format!("Custom instructions {i}"));
        assert_eq!(
            dash.post_json("/api/mandates", &delete_project(project))?
                .status(),
            400
        );
        let mut settings = project["settings"].clone();
        settings["interval"] = json!(900);
        if i == 1 {
            settings["extras"] = json!(["event-moves"]);
        } else {
            settings["stocks"] = json!(["AMD"]);
            settings["calendar"] = json!({"days":[1,2,3,4,5],"times":["09:00"]});
        }
        edited[i] = save_project(
            &dash,
            json!({
                "action":"feeds", "id":project["id"], "revision":renamed["revision"], "settings":settings
            }),
        )?;
        assert_eq!(edited[i]["settings"], settings);
        assert_eq!(edited[i]["name"], renamed["name"]);
        assert_eq!(edited[i]["question"], renamed["question"]);
        assert_eq!(edited[i]["enabled"], project["enabled"]);
    }
    setup_starter_profile(home)?;
    assert_eq!(roster(&dash)?, edited);
    assert_eq!(dash.post_json("/api/mandates", &stale_reset)?.status(), 400);
    assert_eq!(roster(&dash)?, edited);
    save_project(&dash, reset_defaults(&edited))?;
    assert_eq!(roster(&dash)?, original);

    // A user copy can have the same name and feeds as a deleted starter.
    // Reset must recognize the default by identity, never adopt the copy.
    // Deleting the middle project opens its successor. Deleting the last
    // project in the list opens the one above it.
    assert_eq!(
        save_project(&dash, delete_project(&original[1]))?,
        original[2]
    );
    assert_eq!(
        save_project(&dash, delete_project(&original[2]))?,
        original[0]
    );
    setup_starter_profile(home)?;
    assert_eq!(roster(&dash)?, json!([original[0]]));
    let copy = save_project(
        &dash,
        json!({
            "action":"create", "from":original[0]["id"], "revision":original[0]["revision"],
            "name":original[1]["name"], "question":"My own watch"
        }),
    )?;
    let copy = save_project(
        &dash,
        json!({
            "action":"feeds", "id":copy["id"], "revision":copy["revision"], "settings":original[1]["settings"]
        }),
    )?;
    save_project(&dash, reset_defaults(&roster(&dash)?))?;
    let restored = roster(&dash)?;
    let all = restored.as_array().unwrap();
    assert_eq!(all.len(), 4);
    assert!(all.contains(&original[0]) && all.contains(&copy));
    for i in [1, 2] {
        let project = all
            .iter()
            .find(|m| m["built_in"] == true && m["settings"] == original[i]["settings"])
            .unwrap();
        assert_ne!(project["id"], original[i]["id"]);
        assert_ne!(project["name"], copy["name"]);
        assert_eq!(project["question"], original[i]["question"]);
        assert_eq!(project["enabled"], false);
    }
    save_project(&dash, reset_defaults(&restored))?;
    assert_eq!(roster(&dash)?, restored);
    Ok(())
}

#[test]
fn legacy_defaults_remain_resettable_after_changing_their_workflows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    setup_starter_profile(dir.path())?;
    // Older profiles stored just the built_in flag. Once the feeds change,
    // neither the monitor type nor the name can identify the original project.
    let path = dir.path().join("mandates.json");
    let mut legacy: Vec<Value> = serde_json::from_slice(&fs::read(&path)?)?;
    for project in &mut legacy {
        project.as_object_mut().unwrap().remove("starter");
        project["enabled"] = json!(false);
    }
    fs::write(path, serde_json::to_vec(&legacy)?)?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let original = roster(&dash)?;
    for i in [1, 2] {
        let project = &original[i];
        save_project(
            &dash,
            json!({
                "action":"feeds", "id":project["id"], "revision":project["revision"],
                "settings":original[0]["settings"]
            }),
        )?;
    }
    let edited = roster(&dash)?;
    assert_eq!(edited[1]["settings"], edited[2]["settings"]);
    save_project(&dash, reset_defaults(&edited))?;
    let restored = roster(&dash)?;
    assert_eq!(restored.as_array().unwrap().len(), 3);
    for i in [1, 2] {
        assert_eq!(restored[i]["id"], original[i]["id"]);
        assert_eq!(restored[i]["settings"], original[i]["settings"]);
        assert_eq!(restored[i]["enabled"], false);
    }
    Ok(())
}

#[test]
fn deleting_main_and_last_project_allows_blank_creation_or_reset() -> Result<()> {
    let dir = tempfile::tempdir()?;
    setup_custom_profile(dir.path())?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let main = &roster(&dash)?[0];
    let attachment = json!({"action":"add","name":"account.txt","content":"QQ==",
        "mandate_id":main["id"],"revision":main["revision"]});
    dash.post_json("/api/files", &attachment)?
        .error_for_status()?;
    let extra = save_project(
        &dash,
        json!({
            "action":"create", "from":main["id"], "revision":main["revision"],
            "name":"Second", "question":"A separate project"
        }),
    )?;
    assert_eq!(save_project(&dash, delete_project(main))?, extra);
    assert_eq!(roster(&dash)?, json!([extra]));
    assert_eq!(dash.post_json("/api/files", &attachment)?.status(), 400);
    let summary = dash.get_json("/api/summary")?;
    assert!(summary["settings"].is_null() && summary["mandate"].is_null());
    assert!(!summary.to_string().contains("PRIVATE TEST"));
    let legacy_text = json!({"previous":"", "mandate":"Do not revive a deleted project"});
    let legacy_feeds = json!({"previous":main["settings"], "settings":main["settings"]});
    assert_eq!(dash.post_json("/api/mandate", &legacy_text)?.status(), 400);
    assert_eq!(
        dash.post_json("/api/collection", &legacy_feeds)?.status(),
        400
    );
    assert_eq!(save_project(&dash, delete_project(&extra))?, json!({}));
    assert_eq!(roster(&dash)?, json!([]));
    assert_eq!(
        dash.post_json("/api/mandates", &delete_project(main))?
            .status(),
        400
    );

    let blank = save_project(
        &dash,
        json!({
            "action":"create", "blank":true, "name":"Fresh start", "question":""
        }),
    )?;
    assert_ne!(blank["id"], main["id"]);
    assert_eq!(blank["enabled"], false);
    assert_eq!(blank["settings"]["markets"], json!([]));
    assert_eq!(roster(&dash)?, json!([blank]));
    save_project(&dash, delete_project(&blank))?;
    save_project(&dash, reset_defaults(&json!([])))?;
    let restored = roster(&dash)?;
    assert_eq!(restored.as_array().unwrap().len(), 2);
    assert!(
        restored
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["built_in"] == true && m["enabled"] == false)
    );
    Ok(())
}

#[test]
fn editing_an_agent_project_requires_explicit_detachment_and_pauses_delivery() -> Result<()> {
    let dir = tempfile::tempdir()?;
    setup_custom_profile(dir.path())?;
    let settings: Value = serde_json::from_slice(&fs::read(dir.path().join("collection.json"))?)?;
    fs::write(
        dir.path().join("mandates.json"),
        json!([{
            "id":"bound", "name":"Original", "question":"Watch AMD", "enabled":true,
            "agent":{"scope":"a".repeat(64)}, "settings":settings
        }])
        .to_string(),
    )?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let original = roster(&dash)?;
    let mut edit = json!({
        "action":"edit", "id":"bound", "revision":original[1]["revision"],
        "name":"Mine", "question":"Track daily changes"
    });
    assert_eq!(dash.post_json("/api/mandates", &edit)?.status(), 400);
    assert_eq!(roster(&dash)?, original);
    edit["detach_agent"] = json!(true);
    let project = save_project(&dash, edit)?;
    assert_eq!(project["id"], "bound");
    assert!(project["agent"].is_null());
    assert_eq!(project["enabled"], false);
    assert_eq!(project["name"], "Mine");
    assert_eq!(roster(&dash)?, json!([original[0], project]));
    Ok(())
}

#[test]
fn workflow_reads_only_the_matching_projects_alert_preferences() -> Result<()> {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    assert!(
        cli_command(home)
            .args(["setup", "--non-interactive", "--model", "inkling-2-mini"])
            .output()?
            .status
            .success()
    );
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let projects = roster(&dash)?;
    let folder = home.join("state/attention");
    fs::create_dir_all(&folder)?;
    for (m, prefix) in [(&projects[0], "research-"), (&projects[2], "")] {
        let key = hex::encode(Sha256::digest(m["id"].as_str().unwrap().as_bytes()));
        let file = folder.join(format!("{prefix}{key}.json"));
        let request = json!({"id":m["id"],"revision":m["revision"]});
        let preview = || -> Result<Value> {
            Ok(dash
                .post_json("/api/workflow", &request)?
                .error_for_status()?
                .json()?)
        };
        let mut saved = json!({"revision":"other", "recent_alerts":["private"],
            "communication_plan":{"focus":"Price moves", "style":"Brief", "extra":"private"}});
        fs::write(&file, saved.to_string())?;
        assert!(preview()?["communication"].is_null());
        saved["revision"] = m["revision"].clone();
        fs::write(&file, saved.to_string())?;
        let result = preview()?;
        assert_eq!(
            result["communication"],
            json!({"focus":"Price moves","style":"Brief"})
        );
        assert!(!result.to_string().contains("private"));
        assert!(result["needs"]["checks"].is_array());
        assert!(
            !dash
                .post_json("/api/workflow", &json!({"id":m["id"],"revision":"stale"}))?
                .status()
                .is_success()
        );
    }
    Ok(())
}

#[test]
fn mandates_support_crud_optimistic_locking_and_feed_suggestions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;

    let profile = fs::read(home.join("profile.json"))?;
    let collection_path = home.join("collection.json");
    let previous: Value = serde_json::from_slice(&fs::read(&collection_path)?)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    // Saved movement-only settings are not silently altered by evidence analysis.
    let mut events = previous.clone();
    events["markets"] = json!(["prediction-markets"]);
    events["extras"] = json!(["event-moves"]);
    events["hacker_news"] = json!(false);
    let evidence: Value = dash
        .post_json(
            "/api/evidence",
            &json!({"question": "Polymarket, gold and AI news", "settings": events, "saved": true}),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(evidence["settings"], events);
    assert_eq!(evidence["changed"], false);
    assert_eq!(evidence["needs"]["extras"], json!(["event-moves"]));

    // Create, edit, update feeds, reject stale revisions and retention changes, enable, delete.
    let initial = roster(&dash)?;
    assert_eq!(initial.as_array().unwrap().len(), 1);
    assert_eq!(initial[0]["question"], "PRIVATE TEST");
    assert_eq!(initial[0]["enabled"], true);

    let created: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "create",
                "from": "default",
                "revision": initial[0]["revision"],
                "name": "Second",
                "question": "Private metals question",
                "enabled": true
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(created["enabled"], false);
    let id = &created["id"];

    let renamed: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "edit",
                "id": id,
                "revision": created["revision"],
                "name": "Commodities",
                "question": "Track silver"
            }),
        )?
        .error_for_status()?
        .json()?;

    let mut metals = previous.clone();
    metals["markets"] = json!(["commodities"]);
    metals["commodities"] = json!(["SI=F"]);
    metals["interval"] = json!(1800);
    metals["news_interval"] = json!(3600);
    let saved: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "feeds",
                "id": id,
                "revision": renamed["revision"],
                "settings": metals
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(saved["settings"]["interval"], 1800);
    assert_eq!(saved["settings"]["news_interval"], 3600);

    let mut bad_retention = metals.clone();
    bad_retention["retention_days"] = json!(7);
    assert!(
        !dash
            .post_json(
                "/api/mandates",
                &json!({
                    "action": "feeds",
                    "id": id,
                    "revision": saved["revision"],
                    "settings": bad_retention
                }),
            )?
            .status()
            .is_success()
    );
    // Stale revision must be rejected.
    assert!(
        !dash
            .post_json(
                "/api/mandates",
                &json!({
                    "action": "enable",
                    "id": id,
                    "revision": renamed["revision"],
                    "enabled": true
                }),
            )?
            .status()
            .is_success()
    );

    let active: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "enable",
                "id": id,
                "revision": saved["revision"],
                "enabled": true
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(active["enabled"], true);
    assert_eq!(active["settings"], metals);
    assert_eq!(roster(&dash)?, json!([initial[0], active]));

    dash.post_json(
        "/api/mandates",
        &json!({"action": "delete", "id": id, "revision": active["revision"]}),
    )?
    .error_for_status()?;
    assert_eq!(roster(&dash)?, initial);
    assert_eq!(fs::read(home.join("profile.json"))?, profile);

    // Deterministic feed inference during creation starts paused and inherits schedule.
    let inferred: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "create",
                "from": "default",
                "revision": initial[0]["revision"],
                "name": "Infrastructure",
                "suggest_feeds": true,
                "question": "OpenAI users, CoreWeave loans and Oracle financing news"
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(inferred["settings"]["stocks"], json!(["CRWV", "ORCL"]));
    assert_eq!(inferred["settings"]["markets"], json!(["stocks"]));
    assert_eq!(inferred["settings"]["topics"], json!([]));
    assert_eq!(inferred["settings"]["interval"], previous["interval"]);
    assert_eq!(inferred["enabled"], false);
    dash.post_json(
        "/api/mandates",
        &json!({"action": "delete", "id": inferred["id"], "revision": inferred["revision"]}),
    )?
    .error_for_status()?;

    // Evidence suggestions never leak private question text or overwrite collection.json.
    let suggestion: Value = dash
        .post_json(
            "/api/evidence",
            &json!({
                "question": "Does CPI lead ticker XYZ and gold? private canary",
                "settings": previous
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(suggestion["needs"]["stocks"], json!(["XYZ"]));
    assert_eq!(suggestion["needs"]["commodities"], json!(["GC=F"]));
    assert!(!suggestion["settings"].to_string().contains("canary"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&collection_path)?)?,
        previous
    );
    Ok(())
}

#[test]
fn saved_review_is_distinct_from_current_rankings_and_leads() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let summary = || dash.get_json("/api/summary");
    let empty = summary()?;
    assert!(empty["saved_review"].is_null());
    let mandate = &empty["mandates"][0];
    let put = |id: &str, revision: &Value, verdict: &str| {
        let card = json!({
            "card_id": id, "mandate_id": mandate["id"], "mandate_revision": revision,
            "verdict": verdict, "analyst_summary": "<script>sample</script>"
        });
        fs::write(
            home.join(format!("state/cards/{id}.json")),
            card.to_string(),
        )
    };
    put("card-history", &json!("old"), "REVIEW")?;
    let waiting = summary()?;
    assert_eq!(waiting["count"], 0);
    assert_eq!(waiting["filters"]["reviews"], 1);
    assert!(waiting["lead"].is_null());
    assert_eq!(waiting["html"], "");
    let saved = waiting["saved_review"].as_str().unwrap();
    assert!(saved.contains("#/reports/card-history"));
    assert!(!saved.contains("<script>"));

    put("card-current", &mandate["revision"], "REJECT")?;
    let current = summary()?;
    assert_eq!(current["count"], 1);
    assert_eq!(current["filters"]["reviews"], 1);
    assert!(current["saved_review"].is_null());
    assert!(
        current["html"]
            .as_str()
            .unwrap()
            .contains("#/reports/card-current")
    );
    Ok(())
}

#[test]
fn reports_and_cards_isolate_private_traces_and_reject_bad_ids() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    assert_eq!(dash.get_json("/api/reports")?, json!([]));

    let study = home.join("state/research/study-demo");
    fs::create_dir_all(&study)?;
    fs::write(
        study.join("study.json"),
        r#"{"question":"private question"}"#,
    )?;
    fs::write(
        study.join("report.json"),
        r#"{"automated":true,"discovery":{"scheduled_quotes":25},"contributions":[{"text":"<script>test</script>"}]}"#,
    )?;

    let index = dash.get_json("/api/reports")?;
    assert_eq!(index[0]["id"], "study-demo");
    assert!(!index.to_string().contains("private question"));
    let detail = dash.get_json("/api/reports/study-demo")?;
    assert_eq!(detail["question"], "private question");
    assert_eq!(
        detail["report"]["contributions"][0]["text"],
        "<script>test</script>"
    );
    assert_eq!(
        dash.get_raw("/api/reports/study-demo/study.json")?.status(),
        400
    );

    // Two verdicts on the same block must never share a trace, delivery, or settlement.
    let state = home.join("state");
    for sub in ["cards", "traces", "memory", "audit"] {
        fs::create_dir_all(state.join(sub))?;
    }
    for id in ["card-first", "card-second"] {
        let card = json!({
            "card_id": id,
            "snapshot_id": "same",
            "block": 42,
            "analyst_summary": "<img> private reason",
            "verdict": "REJECT",
            "runtime": {"session_id": id}
        });
        fs::write(state.join(format!("cards/{id}.json")), card.to_string())?;
    }
    let trace = json!({
        "card_id": "card-first",
        "session": "card-first",
        "snapshot": {"snapshot_id": "same", "block": 42},
        "trace": {"task": "private prompt"}
    });
    for id in ["card-first", "card-second"] {
        fs::write(state.join(format!("traces/{id}.json")), trace.to_string())?;
    }
    fs::write(
        state.join("audit/dex_alerts.jsonl"),
        b"\xff\n{\"card_id\":\"card-first\",\"sent\":false,\"delivery\":\"not-validated\"}",
    )?;
    fs::write(
        state.join("memory/settlements.jsonl"),
        r#"{"card_id":"card-second","snapshot_id":"same","block":42,"outcome_class":"INELIGIBLE"}"#,
    )?;

    let index = dash.get_json("/api/reports")?;
    assert_eq!(index.as_array().unwrap().len(), 3);
    assert!(!index.to_string().contains("private"));

    let summary = dash.get_json("/api/summary")?;
    for id in ["card-first", "card-second"] {
        assert!(
            summary["html"]
                .as_str()
                .unwrap()
                .contains(&format!("#/reports/{id}"))
        );
    }

    let first = dash.get_json("/api/reports/card-first")?;
    let second = dash.get_json("/api/reports/card-second")?;
    assert_eq!(first["evidence"], trace);
    assert_eq!(first["delivery"]["sent"], false);
    assert!(first["settlement"].is_null());
    assert!(second["evidence"].is_null() && second["delivery"].is_null());
    assert_eq!(second["settlement"]["outcome_class"], "INELIGIBLE");

    std::os::unix::fs::symlink(
        state.join("cards/card-first.json"),
        state.join("cards/card-link.json"),
    )?;
    for bad_id in [
        "card-link",
        "card-first%2F",
        "card-first.json",
        "card-second/extra",
    ] {
        assert_eq!(
            dash.get_raw(&format!("/api/reports/{bad_id}"))?.status(),
            400,
            "expected 400 for {bad_id}"
        );
    }
    Ok(())
}

#[test]
fn validation_mandate_and_offline_runs_enforce_csrf_and_privacy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    let summary = dash.get_json("/api/summary")?;
    assert!(summary["settings"].get("min_samples").is_none());
    assert_eq!(
        dash.post_with_headers("/api/validation", &dash.url, "", &json!({}))?
            .status(),
        400
    );

    let before = dash.get_json("/api/validation")?["mandate"].clone();
    let mut updated = before.clone();
    updated["min_seconds"] = json!(86400);
    let payload = json!({"previous": before, "mandate": updated});
    assert_eq!(
        dash.post_json("/api/validation/mandate", &payload)?
            .status(),
        200
    );
    assert_eq!(
        dash.post_json("/api/validation/mandate", &payload)?
            .status(),
        400
    );

    let run = |idea: Value| {
        dash.post_json(
            "/api/validation",
            &json!({
                "idea": idea,
                "holdout_from": "2026-12-05T00:45:00Z",
                "as_of": "2026-12-05T00:47:00Z",
                "offline": true
            }),
        )
    };
    assert_eq!(run(json!({"name": "bad", "score": 99}))?.status(), 400);
    let accepted: Value = run(json!({"name": "small", "horizon_seconds": 60}))?
        .error_for_status()?
        .json()?;

    let mut finished = Value::Null;
    wait_until(Duration::from_secs(5), || {
        let item = dash.get_json("/api/validation").unwrap()["runs"][0].clone();
        assert_eq!(item["id"], accepted["id"]);
        if item["status"] != "RUNNING" {
            finished = item;
            true
        } else {
            false
        }
    });
    assert_eq!(finished["status"], "OUTSIDE_MANDATE");
    assert_eq!(finished["mode"], "host-only");
    assert_eq!(finished["frozen"]["case"]["mandate"], updated);
    assert!(!finished.to_string().contains("PRIVATE TEST"));
    Ok(())
}

#[test]
fn collection_preview_and_save_require_origin_token_and_revision() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;

    let profile = fs::read(home.join("profile.json"))?;
    let path = home.join("collection.json");
    let previous: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let mut settings = previous.clone();
    settings["stocks"] = json!(["NVDA"]);
    let payload = json!({"settings": settings, "previous": previous});
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    assert_eq!(
        dash.post_with_headers("/api/collection", &dash.url, "", &payload)?
            .status(),
        400
    );
    assert_eq!(
        dash.post_with_headers(
            "/api/collection",
            "http://example.invalid",
            &dash.token,
            &payload
        )?
        .status(),
        400
    );

    let preview: Value = dash
        .post_json("/api/preview", &payload)?
        .error_for_status()?
        .json()?;
    assert_eq!(preview["plan"]["stocks"], settings["stocks"]);
    assert!(!preview.to_string().contains("PRIVATE"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?,
        previous
    );

    dash.post_json("/api/collection", &payload)?
        .error_for_status()?;
    assert_eq!(dash.post_json("/api/collection", &payload)?.status(), 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?,
        settings
    );
    assert_eq!(fs::read(home.join("profile.json"))?, profile);
    Ok(())
}

#[test]
fn alert_settings_require_authorized_owner_and_single_use_code() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;

    fs::create_dir_all(home.join(".openclaw"))?;
    let openclaw_config = home.join(".openclaw/openclaw.json");
    fs::write(
        &openclaw_config,
        r#"{"commands":{"ownerAllowFrom":["telegram:12345678"]},"channels":{"telegram":{"dmPolicy":"allowlist","allowFrom":["12345678"]}}}"#,
    )?;
    let mut profile: Value = serde_json::from_slice(&fs::read(home.join("profile.json"))?)?;
    profile["notifications"] =
        json!({"mode": "openclaw-channel", "channel": "telegram", "target": "12345678"});
    fs::write(home.join("profile.json"), profile.to_string())?;

    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let current = dash.get_json("/api/alerts")?;
    assert_eq!(current["authorized"], true);
    assert!(!current.to_string().contains("12345678"));

    let issue_code = || -> Result<Value> {
        let out = cli_command(home).args(["alerts", "code"]).output()?;
        assert!(out.status.success(), "{out:?}");
        Ok(json!(String::from_utf8(out.stdout)?.trim()))
    };

    let mut change = json!({
        "delivery": "daily",
        "private": true,
        "min_score": 81,
        "cooldown_seconds": 1200,
        "revision": current["revision"],
        "code": "wrong"
    });
    assert_eq!(dash.post_json("/api/alerts", &change)?.status(), 400);

    change["code"] = issue_code()?;
    let mut unsafe_change = change.clone();
    unsafe_change["target"] = json!("98765432");
    assert_eq!(dash.post_json("/api/alerts", &unsafe_change)?.status(), 400);

    for invalid in [
        "Unsafe\nMessage",
        "https://example.com",
        "**spoof**",
        "  ",
        "a very very long title with over forty characters",
    ] {
        let mut invalid_change = change.clone();
        invalid_change["titles"] = json!({"default":invalid});
        assert_eq!(
            dash.post_json("/api/alerts", &invalid_change)?.status(),
            400
        );
    }
    change["titles"] = json!({"default":"Energy & Finance"});
    change["market_insights"] = json!(true);
    let saved: Value = dash
        .post_json("/api/alerts", &change)?
        .error_for_status()?
        .json()?;
    assert_eq!(saved["delivery"], "daily");
    assert_eq!(saved["titles"]["default"], "Energy & Finance");
    assert_eq!(dash.get_json("/api/alerts")?["market_insights"], true);

    // Reusing a spent code or using an expired code must fail.
    change["revision"] = saved["revision"].clone();
    assert_eq!(dash.post_json("/api/alerts", &change)?.status(), 400);

    change["code"] = issue_code()?;
    let code_file = home.join("alert-code.json");
    let mut key: Value = serde_json::from_slice(&fs::read(&code_file)?)?;
    key["expires"] = json!(1);
    fs::write(&code_file, key.to_string())?;
    assert_eq!(dash.post_json("/api/alerts", &change)?.status(), 400);

    fs::remove_file(openclaw_config)?;
    assert_eq!(dash.get_json("/api/alerts")?["authorized"], false);
    assert!(
        !cli_command(home)
            .args(["alerts", "test"])
            .output()?
            .status
            .success()
    );
    Ok(())
}

#[test]
fn schedule_providers_when_creating_a_mandate_and_recheck_permissions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let registry = dash.get_json("/api/feed-catalog")?;
    let providers = registry["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 34);
    assert!(
        providers
            .iter()
            .all(|p| p["actions"].as_array().is_some_and(|a| !a.is_empty()))
    );
    assert!(!registry.to_string().contains("fetch_page"));
    let initial = roster(&dash)?;
    let plugins =
        json!([{"provider":"fred","action":"fred_signal","params":{"series_id":"DGS10"}}]);
    let create = json!({"action":"create","from":"default","revision":initial[0]["revision"],
        "name":"Yield changes","question":"PRIVATE TEST AMD","suggest_feeds":true,"plugins":plugins});
    let new: Value = dash
        .post_json("/api/mandates", &create)?
        .error_for_status()?
        .json()?;
    assert_eq!(new["enabled"], false);
    assert_eq!(new["settings"]["plugins"], plugins);
    assert_eq!(new["settings"]["markets"], json!([]));
    assert_eq!(roster(&dash)?[1], new);
    let preview = json!({"settings":new["settings"]});
    let plan: Value = dash
        .post_json("/api/preview", &preview)?
        .error_for_status()?
        .json()?;
    assert_eq!(plan["plan"]["plugins"], plugins);
    assert!(!plan["plan"].to_string().contains("PRIVATE"));
    let mut settings = new["settings"].clone();
    settings["markets"] = json!(["stocks"]);
    settings["interval"] = json!(900);
    let save =
        json!({"id":new["id"],"action":"feeds","revision":new["revision"],"settings":settings});
    let mixed: Value = dash
        .post_json("/api/mandates", &save)?
        .error_for_status()?
        .json()?;
    assert_eq!(mixed["settings"], settings);
    assert_eq!(roster(&dash)?[0], initial[0]);
    fs::create_dir_all(home.join("sources"))?;
    fs::write(home.join("sources/providers.json"), r#"["fed_funds"]"#)?;
    let registry = dash.get_json("/api/feed-catalog")?;
    let fed = registry["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "fed_funds")
        .unwrap();
    assert_eq!(fed["actions"][0]["missing"], json!(["yahoo"]));
    let enable =
        json!({"id":new["id"],"action":"enable","revision":mixed["revision"],"enabled":true});
    assert_eq!(dash.post_json("/api/mandates", &enable)?.status(), 400);
    assert_eq!(dash.post_json("/api/preview", &preview)?.status(), 400);
    assert_eq!(roster(&dash)?[1], mixed);
    Ok(())
}

#[test]
fn validate_yahoo_period_before_creating_or_editing_a_mandate() -> Result<()> {
    let dir = tempfile::tempdir()?;
    setup_custom_profile(dir.path())?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let initial = roster(&dash)?;
    let mut create = json!({"action":"create","from":"default","revision":initial[0]["revision"],
    "name":"History","question":"Compare readings","plugins":[{
        "provider":"yahoo","action":"get_history","params":{"symbol":"AAPL","period":"banana"}
    }]});
    let invalid = dash.post_json("/api/mandates", &create)?;
    assert_eq!(invalid.status(), 400);
    assert!(invalid.text()?.contains("3mo"));
    assert_eq!(roster(&dash)?, initial);
    create["plugins"][0]["params"]
        .as_object_mut()
        .unwrap()
        .remove("period");
    let new: Value = dash
        .post_json("/api/mandates", &create)?
        .error_for_status()?
        .json()?;
    assert_eq!(new["settings"]["plugins"], create["plugins"]);
    let mut edit = json!({"action":"feeds","id":new["id"],"revision":new["revision"],"settings":new["settings"]});
    edit["settings"]["plugins"][0]["params"]["period"] = json!("banana");
    for route in ["/api/preview", "/api/mandates"] {
        assert_eq!(dash.post_json(route, &edit)?.status(), 400);
    }
    assert_eq!(roster(&dash)?[1], new);
    edit["settings"]["plugins"][0]["params"]["period"] = json!("3mo");
    let saved: Value = dash
        .post_json("/api/mandates", &edit)?
        .error_for_status()?
        .json()?;
    assert_eq!(saved["settings"], edit["settings"]);
    // An older release could persist a bad period. Keep the editor usable
    // for correcting it, but don't propagate it into a new mandate.
    let path = dir.path().join("mandates.json");
    let mut legacy: Value = serde_json::from_slice(&fs::read(&path)?)?;
    legacy[0]["settings"]["plugins"][0]["params"]["period"] = json!("banana");
    fs::write(path, legacy.to_string())?;
    let old = roster(&dash)?[1].clone();
    let copy = json!({"action":"create","from":old["id"],"revision":old["revision"],
        "name":"Copy","question":"Compare readings"});
    assert_eq!(dash.post_json("/api/mandates", &copy)?.status(), 400);
    edit["revision"] = old["revision"].clone();
    dash.post_json("/api/mandates", &edit)?.error_for_status()?;
    assert_eq!(roster(&dash)?[1], saved);
    Ok(())
}

#[test]
fn default_projects_can_store_and_remove_their_own_files_without_changing_schedules() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    setup_starter_profile(dir.path())?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let before = roster(&dash)?;
    let path = "/api/files";
    for i in [1, 2] {
        let project = &before[i];
        assert_eq!(project["accepts_files"], true);
        assert_eq!(project["uses_private_files"], false);
        let mut request = json!({"action":"add","name":"notes.txt","content":"QQ==",
            "mandate_id":project["id"],"revision":project["revision"]});
        let added: Value = dash.post_json(path, &request)?.error_for_status()?.json()?;
        assert_eq!(added["allowed"], true);
        assert_eq!(added["files"][0]["name"], "notes.txt");
        request["action"] = json!("list");
        assert_eq!(
            dash.post_json(path, &request)?
                .error_for_status()?
                .json::<Value>()?,
            added
        );
        request["action"] = json!("remove");
        request["id"] = added["files"][0]["id"].clone();
        let removed: Value = dash.post_json(path, &request)?.error_for_status()?.json()?;
        assert_eq!(removed["files"], json!([]));
    }
    assert_eq!(roster(&dash)?, before);
    Ok(())
}

#[test]
fn private_files_require_origin_and_session_and_never_return_bytes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    setup_custom_profile(dir.path())?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    assert!(!dash.html.contains("file-question") && !dash.html.contains("file-study"));
    let path = "/api/files";
    let owner = &roster(&dash)?[0];
    let upload = json!({"action":"add","name":"account.txt","content":"U0VDUkVU",
        "mandate_id":owner["id"],"revision":owner["revision"]});
    let expired = dash.post_with_headers(path, &dash.url, "bad", &upload)?;
    assert_eq!(expired.status(), 400);
    assert_eq!(expired.json::<Value>()?["expired_session"], true);
    let foreign =
        dash.post_with_headers(path, "https://untrusted.invalid", &dash.token, &upload)?;
    assert_eq!(foreign.status(), 400);
    assert_eq!(foreign.json::<Value>()?["expired_session"], false);
    assert!(!dir.path().join("private_files").exists());
    let body = dash.post_json(path, &upload)?.error_for_status()?.text()?;
    assert!(!body.contains("SECRET") && !body.contains("U0VDUkVU"));
    let file = &serde_json::from_str::<Value>(&body)?["files"][0];
    for invalid in [
        json!({"action":"list"}),
        json!({"action":"list","mandate_id":"unknown","revision":owner["revision"]}),
        json!({"action":"add","mandate_id":owner["id"],"revision":"stale","name":"invalid.txt","content":"QQ=="}),
        json!({"action":"sync","mandate_id":owner["id"],"revision":owner["revision"],"folder":"/tmp"}),
        json!({"action":"study","mandate_id":owner["id"],"revision":owner["revision"],"ids":file["id"],"question":"read everything"}),
    ] {
        assert_eq!(dash.post_json(path, &invalid)?.status(), 400);
    }
    let copy: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action":"create","from":owner["id"],"revision":owner["revision"],
                "name":"Same feeds","question":"Compare readings"
            }),
        )?
        .error_for_status()?
        .json()?;
    let mut request = json!({"mandate_id":copy["id"],"revision":copy["revision"],"action":"list"});
    let empty: Value = dash.post_json(path, &request)?.error_for_status()?.json()?;
    assert_eq!(empty["files"], json!([]));
    request["action"] = json!("remove");
    request["id"] = file["id"].clone();
    assert_eq!(dash.post_json(path, &request)?.status(), 400);
    let mut second = upload.clone();
    second["mandate_id"] = copy["id"].clone();
    second["revision"] = copy["revision"].clone();
    second["content"] = json!("QQ==");
    let other: Value = dash.post_json(path, &second)?.error_for_status()?.json()?;
    assert_ne!(other["files"][0]["id"], file["id"]);
    assert_eq!(other["files"][0]["bytes"], 1);
    assert!(
        !dash
            .get_json("/api/summary")?
            .to_string()
            .contains("account.txt")
    );
    dash.post_json(
        "/api/mandates",
        &json!({"action":"delete","id":copy["id"],"revision":copy["revision"]}),
    )?
    .error_for_status()?;
    assert_eq!(dash.post_json(path, &second)?.status(), 400);
    assert_eq!(fs::read_dir(dir.path().join("private_files"))?.count(), 1);
    let removed: Value = dash
        .post_json(path, &json!({"mandate_id":owner["id"],"revision":owner["revision"],"action":"remove","id":file["id"]}))?
        .error_for_status()?
        .json()?;
    assert_eq!(removed["files"], json!([]));
    Ok(())
}

#[test]
fn projects_can_start_without_instructions_and_chat_requires_the_current_selection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    setup_custom_profile(dir.path())?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let first = &roster(&dash)?[0];
    let project: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action":"create", "from":"default", "revision":first["revision"],
                "name":"Questions", "question":""
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(project["enabled"], false);
    let before = roster(&dash)?;
    assert_eq!(dash.post_json("/api/mandates", &json!({
        "action":"enable", "id":project["id"], "revision":project["revision"], "enabled":true
    }))?.status(),400);
    let mut body = json!({"id":project["id"], "revision":project["revision"],
        "question":"", "model":dash.get_json("/api/summary")?["model"], "history":[]});
    assert_eq!(
        dash.post_with_headers("/api/chat", &dash.url, "wrong", &body)?
            .status(),
        400
    );
    assert_eq!(dash.post_json("/api/chat", &body)?.status(), 400);
    body["question"] = json!("question");
    body["revision"] = first["revision"].clone();
    assert_eq!(dash.post_json("/api/chat", &body)?.status(), 400);
    body["revision"] = project["revision"].clone();
    body["model"] = json!("unexpected");
    assert_eq!(dash.post_json("/api/chat", &body)?.status(), 400);
    assert_eq!(
        dash.post_json("/api/chat/prepare", &json!({"model":"unexpected"}))?
            .status(),
        400
    );
    let stream = |token: &str| {
        dash.client
            .post(format!("{}/api/chat", dash.url))
            .header("Origin", &dash.url)
            .header("X-EdgeForager", token)
            .header("Accept", "application/x-ndjson")
            .json(&body)
            .send()
    };
    assert_eq!(stream("wrong")?.status(), 400);
    let reply = stream(&dash.token)?.error_for_status()?;
    assert_eq!(reply.headers()["content-type"], "application/x-ndjson");
    assert_eq!(reply.headers()["cache-control"], "no-store");
    let event: Value = reply.json()?;
    assert!(event["error"].as_str().unwrap().contains("model changed"));
    assert!(event.get("result").is_none());
    assert_eq!(roster(&dash)?, before);
    Ok(())
}

#[test]
fn chat_does_not_substitute_old_data_if_the_snapshot_refresh_fails() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("models.local.json"),
        json!({"test":{
            "role":"chat","backend":"external-openai","display_name":"Offline","alias":"test",
            "base_url":"http://127.0.0.1:1","context_window":32768
        }})
        .to_string(),
    )?;
    let out = cli_command(dir.path())
        .args([
            "setup",
            "--non-interactive",
            "--model",
            "test",
            "--markets",
            "stocks",
            "--stocks",
            "AMD",
            "--mandate",
            "PRIVATE TEST",
        ])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let before = roster(&dash)?;
    let first = &before[0];
    let body = json!({"id":first["id"],"revision":first["revision"],"model":"test",
        "question":"What’s happening with NVIDIA right now?","history":[]});
    let response = dash.post_json("/api/chat", &body)?;
    assert_eq!(response.status(), 400);
    let message = response.text()?;
    assert!(
        message.contains("No saved prices were substituted"),
        "{message}"
    );
    assert!(!message.contains("PRIVATE TEST"));
    assert_eq!(roster(&dash)?, before);
    Ok(())
}

#[test]
fn a_paused_project_can_save_a_schedule_before_choosing_feeds() -> Result<()> {
    let dir = tempfile::tempdir()?;
    setup_starter_profile(dir.path())?;
    let dash = DashboardHarness::spawn(dir.path(), Path::new(""))?;
    let first = &roster(&dash)?[0];
    let project = save_project(
        &dash,
        json!({
            "action":"create", "from":first["id"], "revision":first["revision"],
            "blank":true, "name":"Morning update", "question":"Check markets"
        }),
    )?;
    let mut settings = project["settings"].clone();
    settings["calendar"] = json!({"days":[1,2,3,4,5],"times":["08:00"]});
    let saved = save_project(
        &dash,
        json!({
            "action":"feeds", "id":project["id"], "revision":project["revision"], "settings":settings
        }),
    )?;
    assert_eq!(saved["settings"], settings);
    assert_eq!(saved["enabled"], false);
    assert_eq!(saved["settings"]["markets"], json!([]));
    assert!(roster(&dash)?.as_array().unwrap().contains(&saved));
    let enable =
        json!({"action":"enable", "id":saved["id"], "revision":saved["revision"], "enabled":true});
    assert_eq!(dash.post_json("/api/mandates", &enable)?.status(), 400);
    Ok(())
}

#[test]
fn chat_schedule_is_a_private_draft_until_approved() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let out = cli_command(home)
        .args([
            "setup",
            "--non-interactive",
            "--model",
            "inkling-2-mini",
            "--markets",
            "stocks",
            "--stocks",
            "AMD",
            "--mandate",
            "PRIVATE TEST",
        ])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let initial = roster(&dash)?;
    let first = &initial[0];
    let project: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action":"create","from":first["id"],"revision":first["revision"],
                "blank":true,"name":"NVDA check","question":""
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(project["enabled"], false);
    assert_eq!(project["settings"]["markets"], json!([]));
    assert_eq!(project["settings"]["stocks"], json!([]));
    assert_eq!(project["question"], "");
    assert_eq!(project["accepts_files"], true);
    let before = roster(&dash)?;
    assert_eq!(before.as_array().unwrap().len(), 2);
    // An agent request has no authority to select another project or
    // inject a provider. Reject both before any model or network access.
    let mut body = json!({"id":project["id"],"revision":project["revision"],"model":"inkling-2-mini",
        "question":"Compare NVIDIA","history":[],"draft":{"plugins":["external"]}});
    assert_eq!(dash.post_json("/api/chat", &body)?.status(), 400);
    body["draft"] = json!({"id":first["id"]});
    assert_eq!(dash.post_json("/api/chat", &body)?.status(), 400);
    assert_eq!(roster(&dash)?, before);
    let mut draft = project.clone();
    draft["settings"]["stocks"] = json!(["NVDA"]);
    draft["settings"]["markets"] = json!(["stocks"]);
    draft["settings"]["interval"] = json!(600);
    draft["settings"]["news_interval"] = json!(600);
    draft["question"] = json!("Check NVDA and report changes.");
    let payload = json!({"action":"activate","id":project["id"],"revision":project["revision"],
        "model":"inkling-2-mini","name":draft["name"],"question":draft["question"],"settings":draft["settings"],
        "active":[],"alerts":"local","confirm":"start","window":null});
    assert_eq!(
        dash.post_with_headers("/api/schedules", &dash.url, "wrong", &payload)?
            .status(),
        400
    );
    // The active roster was not reviewed. Even a valid draft must not start it.
    assert_eq!(dash.post_json("/api/schedules", &payload)?.status(), 400);
    assert_eq!(roster(&dash)?, before);
    // Hold the same gate as an active watcher, without running a collector.
    let watcher = fs::File::create(home.join("state/watch.lock"))?;
    watcher.lock()?;
    let mut approved = payload;
    approved["confirm"] = json!("add");
    approved["active"] = json!([first["revision"]]);
    let mut obsolete = approved.clone();
    obsolete["action"] = json!("create");
    assert_eq!(dash.post_json("/api/schedules", &obsolete)?.status(), 400);
    let mut invalid = approved.clone();
    invalid["settings"]["calendar"] = json!({"days":[1,2,8],"times":["08:00"]});
    assert_eq!(dash.post_json("/api/schedules", &invalid)?.status(), 400);
    assert_eq!(roster(&dash)?, before);
    let saved: Value = dash
        .post_json("/api/schedules", &approved)?
        .error_for_status()?
        .json()?;
    assert_eq!(saved["project"]["enabled"], true);
    assert_eq!(saved["project"]["settings"], draft["settings"]);
    assert_eq!(saved["project"]["id"], project["id"]);
    let after = roster(&dash)?;
    assert_eq!(after[0], *first);
    assert_eq!(after.as_array().unwrap().len(), 2);
    // A replay or second click cannot duplicate the approved schedule.
    assert_eq!(dash.post_json("/api/schedules", &approved)?.status(), 400);
    assert_eq!(roster(&dash)?, after);

    // Confirming an edited calendar persists the visible values, never a
    // model draft or generated script. Calendar data stays off the wire.
    approved["action"] = json!("update");
    approved["confirm"] = json!("update");
    approved["revision"] = saved["project"]["revision"].clone();
    approved["name"] = json!("Morning digest");
    approved["question"] = json!("Summarize NVIDIA and label any delayed quotes.");
    approved["settings"]["calendar"] = json!({"days":[1,2,3,4,5],"times":["08:00","14:30"]});
    approved["settings"]["interval"] = json!(86400);
    approved["settings"]["news_interval"] = json!(86400);
    approved["settings"]["briefing"] = json!(true);
    let result: Value = dash
        .post_json("/api/schedules", &approved)?
        .error_for_status()?
        .json()?;
    let digest = &result["project"];
    assert_eq!(digest["settings"], approved["settings"]);
    assert_eq!(digest["question"], approved["question"]);
    assert_eq!(digest["name"], approved["name"]);
    assert_eq!(digest["accepts_files"], true);
    assert_eq!(digest["uses_private_files"], false);
    assert_eq!(roster(&dash)?[1], *digest);

    // An old cross-project request cannot select another project.
    let before_edit = roster(&dash)?;
    let request =
        json!({"schedule":true,"id":first["id"],"question":"Move my morning briefing to 9 am"});
    assert_eq!(dash.post_json("/api/chat", &request)?.status(), 400);
    let mut plan = digest.clone();
    plan["settings"]["calendar"]["times"] = json!(["09:00", "14:30"]);
    let update = json!({"action":"update","confirm":"update","id":digest["id"],"revision":digest["revision"],
        "settings":plan["settings"],"name":plan["name"],"question":plan["question"],"window":null,"alerts":"local"});
    let mut invalid = update.clone();
    invalid["confirm"] = json!("add");
    assert_eq!(dash.post_json("/api/schedules", &invalid)?.status(), 400);
    assert_eq!(roster(&dash)?, before_edit);
    let saved: Value = dash
        .post_json("/api/schedules", &update)?
        .error_for_status()?
        .json()?;
    let mut expected = before_edit.clone();
    expected[1]["settings"] = plan["settings"].clone();
    expected[1]["revision"] = saved["project"]["revision"].clone();
    assert_eq!(roster(&dash)?, expected);
    assert_eq!(dash.post_json("/api/schedules", &update)?.status(), 400);
    assert_eq!(roster(&dash)?, expected);
    Ok(())
}

#[test]
fn project_insights_show_saved_readings_outside_hours_but_respect_manual_pause() -> Result<()> {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let out = cli_command(home)
        .args(["setup", "--non-interactive", "--model", "inkling-2-mini"])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let m = &roster(&dash)?[2];
    let key = hex::encode(Sha256::digest(m["id"].as_str().unwrap().as_bytes()));
    let endpoint = format!("/api/market-insights/{key}/snapshot");
    let state = home.join("state");
    let folder = state.join("market-insights");
    fs::create_dir_all(&folder)?;
    let now = chrono::Utc::now();
    let hours = json!({"start":(now+chrono::Duration::hours(2)).format("%H:%M").to_string(),
        "end":(now+chrono::Duration::hours(3)).format("%H:%M").to_string()});
    fs::write(state.join("research-hours.json"), hours.to_string())?;
    fs::write(
        folder.join(format!("{key}.json")),
        json!({"revision":m["revision"],
        "snapshot":{"end":now.timestamp()/300,"status":"complete","rows":[]}})
        .to_string(),
    )?;
    let saved = dash.get_json(&endpoint)?;
    assert_eq!(saved["outsideHours"], true);
    assert_eq!(saved["status"], "complete");
    fs::write(state.join("research-mode.json"), r#""paused""#)?;
    assert_eq!(dash.get_json(&endpoint)?, json!({"status":"paused"}));
    Ok(())
}
