#![cfg(analyst_host)]

mod common;
use anyhow::Result;
use common::cli_command;
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn run(dir: &Path, args: &[&str]) -> Result<V> {
    let result = cli_command(dir).args(args).arg("--json").output()?;
    assert!(result.status.success(), "{result:?}");
    assert!(!String::from_utf8_lossy(&result.stdout).contains("SECRET"));
    Ok(serde_json::from_slice(&result.stdout)?)
}

fn record(dir: &Path, name: &str, data: V) -> Result<()> {
    let path = dir.join("state").join(name);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, data.to_string())?;
    Ok(())
}

fn card(
    dir: &Path,
    id: &str,
    minute: u32,
    snapshot: &str,
    symbol: &str,
    verdict: &str,
) -> Result<()> {
    record(
        dir,
        &format!("cards/{id}.json"),
        json!({
            "card_id":id,"snapshot_id":snapshot,"mandate_id":"tech","mandate_revision":"v1",
            "strategy_id":"watch","source_mode":"live-openshell-a","block":17,
            "created_utc":format!("2026-01-02T12:{minute:02}:00Z"),
            "observed_utc":"2026-01-02T11:59:00Z","verdict":verdict,"model_verdict":"REVIEW",
            "runtime":{"private":"SECRET"},"next_check":"Next close",
            "alpha_metrics":{"instrument":symbol,"ranked_universe":[{"symbol":symbol,"price":100+minute}]}
        }),
    )
}

#[test]
fn unconfigured_reports_do_not_create_a_workspace() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("empty");
    let status = run(&home, &["status"])?;
    assert_eq!(status["research"]["configured"], false);
    assert_eq!(status["enabled"], 0);
    assert_eq!(run(&home, &["history"])?["decisions"], json!([]));
    for args in [
        vec!["why", "--last-scan"],
        vec!["why", "--last-scan", "ABC"],
        vec!["why"],
        vec!["diff"],
        vec!["history", "--limit", "0"],
    ] {
        assert!(!cli_command(&home).args(args).output()?.status.success());
    }
    assert!(!home.exists());
    Ok(())
}

#[test]
fn status_only_uses_current_revision_and_existing_locks() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let init = cli_command(home)
        .args(["setup", "--non-interactive", "--model", "inkling-2-mini"])
        .output()?;
    assert!(init.status.success(), "{init:?}");
    let mut roster: V = serde_json::from_slice(&fs::read(home.join("mandates.json"))?)?;
    roster[0]["question"] = json!("SECRET");
    fs::write(home.join("mandates.json"), roster.to_string())?;
    let id = roster[0]["id"].as_str().unwrap();
    let hash = hex::encode(Sha256::digest(id.as_bytes()));
    let mut current = json!({"time":"2026-01-01T12:00:00Z","status":"Completed","mandate_id":id,"revision":"old","private":"SECRET","feed_errors":1});
    let file = format!("audit/runs/{hash}.json");
    record(home, &file, current.clone())?;
    assert_eq!(run(home, &["status"])?["mandates"][1]["latest"], V::Null);
    current["revision"] = json!(hex::encode(Sha256::digest(roster[0].to_string())));
    record(home, &file, current)?;
    let lock = fs::File::create(home.join("state/watch.lock"))?;
    lock.lock()?;
    let status = run(home, &["status"])?;
    assert_eq!(status["research"]["watching"], true);
    assert_eq!(status["enabled"], 2);
    assert_eq!(
        status["mandates"][1]["latest"]["feed_errors"], 1,
        "{status}"
    );
    assert!(!home.join("state/validation.lock").exists());
    Ok(())
}

#[test]
fn decisions_are_compared_in_scope_and_receipts_do_not_guess() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    card(home, "card-a", 1, "s1", "XYZ", "REVIEW")?;
    card(home, "card-b", 2, "s2", "XYZ", "REVIEW")?;
    card(home, "card-c", 3, "s2", "XYZ", "REJECT")?;
    card(home, "card-d", 4, "s3", "ABC", "REJECT")?;
    record(
        home,
        "delivery/card-a.json",
        json!({"card_id":"card-a","reason":"sent","sent":true,"target":"SECRET"}),
    )?;
    record(
        home,
        "delivery/card-b.json",
        json!({"card_id":"card-b","reason":"pending","sent":false}),
    )?;
    record(
        home,
        "delivery/card-c.json",
        json!({"card_id":"card-c","reason":"not-validated","sent":false}),
    )?;
    record(
        home,
        "delivery/card-d.json",
        json!({"card_id":"card-a","reason":"sent","sent":true}),
    )?;
    record(
        home,
        "memory/settlements.jsonl",
        json!({"card_id":"card-a","snapshot_id":"s1","block":17,"outcome_class":"HIT","manual_lesson":"SECRET"}),
    )?;
    fs::write(home.join("state/cards/card-bad.json"), b"{")?;
    std::os::unix::fs::symlink(
        home.join("state/cards/card-c.json"),
        home.join("state/cards/card-link.json"),
    )?;
    let hist = run(
        home,
        &["history", "xyz", "--mandate", "tech", "--limit", "2"],
    )?;
    assert_eq!(hist["skipped_cards"], 2);
    assert_eq!(hist["decisions"][0]["card_id"], "card-c");
    assert_eq!(hist["decisions"][1]["card_id"], "card-b");
    assert_eq!(run(home, &["why", "card-a"])?["delivery"]["state"], "sent");
    assert_eq!(
        run(home, &["why", "card-b"])?["delivery"]["state"],
        "unknown"
    );
    assert_eq!(run(home, &["why", "xyz"])?["delivery"]["state"], "withheld");
    assert_eq!(run(home, &["why", "ABC"])?["delivery"]["state"], "unknown");
    let diff = run(home, &["diff", "xyz"])?;
    assert_eq!(diff["before"]["card_id"], "card-a");
    assert_eq!(diff["after"]["card_id"], "card-c");
    let changes = diff["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|v| v["field"] == "verdict" && v["after"] == "REJECT")
    );
    assert!(
        changes
            .iter()
            .any(|v| v["field"] == "settlement.outcome_class" && v["before"] == "HIT")
    );
    assert_eq!(diff, run(home, &["diff", "card-a", "card-c"])?);
    for args in [
        ["diff", "card-a", "card-d"],
        ["diff", "card-c", "card-a"],
        ["diff", "card-b", "card-c"],
    ] {
        assert!(!cli_command(home).args(args).output()?.status.success());
    }
    Ok(())
}

#[test]
fn watch_history_handles_corrupt_lines_and_price_only_checks() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let run1 = json!({"time":"2026-01-02T01:01:00+01:00","mandate_id":"prices","snapshot_id":"snap1","status":"Completed","event_moves":{"compared":0,"triggered":0}});
    let run2 = json!({"time":"2026-01-02T00:04:00Z","mandate_id":"prices","snapshot_id":"snap2","status":"Completed","raw":"SECRET","event_moves":{"compared":4,"price_moves":2,"thin":2,"triggered":0,"sent":0,"delivery":[]}});
    let hash = hex::encode(Sha256::digest(b"prices"));
    record(home, &format!("audit/runs/{hash}.json"), run2.clone())?;
    fs::write(
        home.join("state/audit/mandate_runs.jsonl"),
        format!("{run2}\ncorrupt\n{run1}\n"),
    )?;
    let v = run(home, &["history", "--scans"])?;
    assert_eq!(v["skipped_checks"], 1);
    assert_eq!(v["scans"].as_array().unwrap().len(), 2);
    assert_eq!(v["scans"][0]["snapshot_id"], "snap2");
    let last = run(home, &["why", "--last-scan"])?;
    assert_eq!(last["event_moves"]["thin"], 2);
    assert!(last["explanation"].as_str().unwrap().contains("liquidity"));
    assert!(
        run(home, &["why", "snap1"])?["explanation"]
            .as_str()
            .unwrap()
            .contains("baseline")
    );
    Ok(())
}

#[test]
fn checks_require_exact_card_scope_and_respect_batch_receipts() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    card(home, "card-linked", 1, "s1", "XYZ", "REVIEW")?;
    record(
        home,
        "delivery/card-linked.json",
        json!({"card_id":"card-linked","reason":"sent","sent":true}),
    )?;
    let mut check = json!({"time":"2026-01-02T12:01:00Z","mandate_id":"tech","snapshot_id":"s1","status":"Completed","card_id":"card-linked","revision":"v1"});
    let last = |check: &V| -> Result<V> {
        record(home, "audit/mandate_runs.jsonl", check.clone())?;
        run(home, &["why", "--last-scan"])
    };
    assert_eq!(last(&check)?["decision"]["delivery"]["state"], "sent");
    check["revision"] = json!("v2");
    assert!(last(&check)?["decision"].is_null());
    check["card_id"] = V::Null;
    for (receipt, sent, phrase) in [
        ("sent", 1, "confirmed"),
        ("local", 0, "stayed local"),
        ("unconfirmed", 0, "unknown"),
        ("sent", 0, "Conflicting"),
    ] {
        check["event_moves"] = json!({"triggered":2,"sent":sent,"delivery":[receipt]});
        assert!(
            last(&check)?["explanation"]
                .as_str()
                .unwrap()
                .contains(phrase)
        );
    }
    Ok(())
}

#[test]
fn comparisons_do_not_mix_contracts_or_absent_candidates() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut pair = json!({"card_id":"card-a","snapshot_id":"s1","created_utc":"2026-01-01T01:00:00Z",
        "alpha_metrics":{"instrument":"none"}});
    let update = |c: &V| -> Result<()> {
        record(dir, "cards/card-a.json", c.clone())?;
        let mut next = c.clone();
        next["snapshot_id"] = json!("s2");
        next["card_id"] = json!("card-b");
        next["created_utc"] = json!("2026-01-01T01:02:00Z");
        if next["alpha_metrics"]["ranked_universe"].is_array() {
            next["alpha_metrics"]["ranked_universe"][0]["outcome_id"] = json!("no");
        }
        record(dir, "cards/card-b.json", next)?;
        assert!(
            !cli_command(dir)
                .args(["diff", "card-a", "card-b"])
                .output()?
                .status
                .success()
        );
        Ok(())
    };
    update(&pair)?;
    pair["alpha_metrics"] = json!({"instrument":"Event", "ranked_universe":[{"symbol":"XYZ","market_id":"event-1","outcome_id":"yes"}]});
    update(&pair)?;
    Ok(())
}
