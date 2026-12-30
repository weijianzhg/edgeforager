#![cfg(analyst_host)]

mod common;
use anyhow::Result;
use chrono::{Duration, Utc};
use common::cli_command;
use rusqlite::{Connection, params};
use serde_json::{Value as V, json};
use std::{fs, path::Path};

fn write_json(path: &Path, data: &V) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_string_pretty(data)?)?;
    Ok(())
}

fn run_json(home: &Path, args: &[&str]) -> Result<V> {
    let out = cli_command(home).args(args).arg("--json").output()?;
    assert!(
        out.status.success(),
        "stderr={} stdout={}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn init_warehouse(path: &Path, seen_ts: i64) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(include_str!("../rust/warehouse/schema.sql"))?;
    conn.execute(
        "INSERT INTO instruments(instrument_id, asset_class, venue, symbol, first_seen_ts)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            "equities-public:NBIS",
            "stocks",
            "equities-public",
            "NBIS",
            seen_ts
        ],
    )?;
    for i in 0..3 {
        conn.execute(
            "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                "equities-public:NBIS",
                seen_ts - i * 3600,
                seen_ts - i * 3600,
                format!("snap-wh-{i}"),
                90.0 + i as f64
            ],
        )?;
    }
    conn.execute(
        "INSERT INTO instruments(instrument_id, asset_class, venue, symbol, first_seen_ts)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            "equities-public:NVDA",
            "stocks",
            "equities-public",
            "NVDA",
            seen_ts
        ],
    )?;
    conn.execute(
        "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            "equities-public:NVDA",
            seen_ts,
            seen_ts,
            "snap-wh-nvda",
            140.0
        ],
    )?;
    Ok(())
}

#[test]
fn unconfigured_home_does_not_fail_or_mutate() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let empty = tmp.path().join("missing-home");
    let report = run_json(&empty, &["benchmark", "audit"])?;
    assert_eq!(report["summary"]["mandates_scored"], 0);
    assert_eq!(report["mandates"], json!([]));
    assert_eq!(report["warehouse_inventory"]["present"], false);
    assert!(!empty.exists());
    Ok(())
}

#[test]
fn inspect_lists_all_dataset_v1_cases() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let empty = tmp.path().join("missing-home");
    let view = run_json(&empty, &["benchmark", "inspect", "--suite", "full"])?;
    assert_eq!(view["dataset_id"], "edgeforager-dataset-v1");
    assert_eq!(view["counts"]["total"], 12);
    assert_eq!(view["counts"]["smoke"], 6);
    assert_eq!(view["counts"]["research_cases"], 6);
    assert_eq!(view["counts"]["monitor_cases"], 2);
    assert_eq!(view["counts"]["verifier_fault_cases"], 4);
    assert!(!empty.exists());
    Ok(())
}

#[test]
fn eval_replay_runs_offline_and_compares_baselines() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let empty = tmp.path().join("missing-home");
    let baseline = tmp.path().join("replay-baseline.json");
    let report = run_json(
        &empty,
        &[
            "benchmark",
            "eval",
            "--suite",
            "full",
            "--engine",
            "replay",
            "--save-baseline",
            baseline.to_str().unwrap(),
        ],
    )?;
    assert_eq!(report["engine"], "replay");
    assert_eq!(report.get("autonomy"), Some(&V::Null));
    assert!(baseline.is_file());
    assert!(!empty.exists());

    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 12);

    // Deterministic monitors pass with 0 LLM calls
    let mon_alert = cases
        .iter()
        .find(|c| c["id"] == "monitor-liquid-alert")
        .unwrap();
    let mon_thin = cases
        .iter()
        .find(|c| c["id"] == "monitor-thin-trap")
        .unwrap();
    assert_eq!(mon_alert["status"], "PASS");
    assert_eq!(mon_alert["actual"], "ALERT");
    assert_eq!(mon_alert["llm_calls"], 0);
    assert_eq!(mon_thin["status"], "PASS");
    assert_eq!(mon_thin["actual"], "SUPPRESS");
    assert_eq!(mon_thin["llm_calls"], 0);

    // All 6 research cases pass PiT warehouse seeding + slicing
    let research_cases: Vec<&V> = cases
        .iter()
        .filter(|c| c["kind"] == "research_case")
        .collect();
    assert_eq!(research_cases.len(), 6);
    for rc in research_cases {
        assert_eq!(
            rc["pit_slice_ok"], true,
            "case {} failed PiT slice",
            rc["id"]
        );
        assert_eq!(rc["status"], "NEEDS_LIVE");
    }

    // Semantic fault (reversed symbols) slips past host rules alone and requires OpenShell C LLM verifier
    let rev = cases
        .iter()
        .find(|c| c["id"] == "fault-reversed-symbols")
        .unwrap();
    assert_eq!(rev["host_caught"], false);
    assert_eq!(rev["status"], "NEEDS_LLM_VERIFIER");

    // Self-compare has zero transitions
    let compared = run_json(
        &empty,
        &[
            "benchmark",
            "eval",
            "--suite",
            "full",
            "--engine",
            "replay",
            "--compare",
            baseline.to_str().unwrap(),
        ],
    )?;
    assert_eq!(compared["comparison"]["case_transitions"], json!([]));
    assert_eq!(compared["comparison"]["delta_autonomy_pp"], V::Null);
    Ok(())
}

#[test]
fn scores_three_mandates_and_explains_stages() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("ef-home");
    let now = Utc::now();
    let ts_cap = (now - Duration::minutes(40)).to_rfc3339();
    let ts_plan = (now - Duration::minutes(39)).to_rfc3339();
    let ts_scored = (now - Duration::minutes(39)).to_rfc3339();
    let ts_ret = (now - Duration::minutes(38)).to_rfc3339();
    let ts_rules = (now - Duration::minutes(37)).to_rfc3339();
    let ts_v1 = (now - Duration::minutes(36)).to_rfc3339();
    let ts_v2 = (now - Duration::minutes(35)).to_rfc3339();
    let ts_done = (now - Duration::minutes(35)).to_rfc3339();

    let ts2_cap = (now - Duration::minutes(12)).to_rfc3339();
    let ts2_plan = (now - Duration::minutes(11)).to_rfc3339();
    let ts2_scored = (now - Duration::minutes(11)).to_rfc3339();
    let ts2_ret = (now - Duration::minutes(10)).to_rfc3339();
    let ts2_rules = (now - Duration::minutes(9)).to_rfc3339();
    let ts2_v1 = (now - Duration::minutes(8)).to_rfc3339();
    let ts2_v2 = (now - Duration::minutes(7)).to_rfc3339();
    let ts2_done = (now - Duration::minutes(7)).to_rfc3339();

    write_json(
        &home.join("profile.json"),
        &json!({ "mandate_enabled": true, "mandate_name": "Politics monitor" }),
    )?;
    write_json(
        &home.join("collection.json"),
        &json!({ "interval": 600, "extras": ["event-moves", "event-news"] }),
    )?;
    write_json(
        &home.join("mandates.json"),
        &json!([
            {
                "id": "mandate-a",
                "name": "Strong research mandate",
                "enabled": true,
                "question": "Compare NVDA vs QQQ",
                "settings": { "interval": 3600, "stocks": ["NVDA"], "extras": [] }
            },
            {
                "id": "mandate-b",
                "name": "Lazy abstention mandate",
                "enabled": true,
                "question": "Compare NBIS and GPU cloud prices",
                "settings": { "interval": 3600, "stocks": ["NBIS"], "extras": [] }
            }
        ]),
    )?;

    init_warehouse(&home.join("state/warehouse.sqlite3"), now.timestamp())?;
    write_json(
        &home.join("state/audit/auto_swarm.json"),
        &json!({
            "status": "waiting",
            "last_success_utc": (now - Duration::days(7)).to_rfc3339(),
            "reason": "Waiting for live scan"
        }),
    )?;

    let card_a = "card-a-1";
    write_json(
        &home.join(format!("state/cards/{card_a}.json")),
        &json!({
            "card_id": card_a, "snapshot_id": "snap-a-1", "mandate_id": "mandate-a", "mandate_revision": "rev-a",
            "source_mode": "live-openshell-a", "observed_utc": ts2_cap, "first_seen_utc": ts2_cap, "created_utc": ts2_done,
            "model_verdict": "REVIEW", "verdict": "REVIEW",
            "analyst_summary": "NVDA rose 2.1% supported by gpu_cloud median pricing in plugin_0 and warehouse history.",
            "strongest_objection": "Single intraday move.", "next_check": "Recheck next hour.",
            "authoritative_numbers": { "fits_portfolio": true, "top_mover": { "symbol": "NVDA", "change_pct": 2.1 }, "reasons": ["ok"] },
            "alpha_metrics": { "alpha_score": 82.0, "expected_edge_bps": 40.0, "modeled_cost_bps": 10.0, "edge_to_cost_ratio": 4.0 },
            "runtime": { "model_id": "test-model", "sandbox": "ef-b-a" },
            "sandbox_checks_matched": true, "validator_flags": [],
            "verification": {
                "status": "PASS",
                "planner": { "snapshot_id": "snap-a-1", "frozen_utc": ts2_plan, "plan_sha256": "1111111111112222", "questions": ["Q1", "Q2"], "runtime": { "sandbox": "ef-c-pa" } },
                "rules": { "checked_utc": ts2_rules, "status": "PASS", "sandbox": "ef-c-ra" },
                "agents": [
                    { "snapshot_id": "snap-a-1", "status": "SUPPORTED", "evidence": "instruments", "omitted": [], "questions": ["Q1"], "reason": "Confirmed", "returned_utc": ts2_v1, "runtime": { "review_input": "complete", "sandbox": "ef-c-a1" } },
                    { "snapshot_id": "snap-a-1", "status": "SUPPORTED", "evidence": "measurements", "omitted": [], "questions": ["Q2"], "reason": "Confirmed", "returned_utc": ts2_v2, "runtime": { "review_input": "complete", "sandbox": "ef-c-a2" } }
                ]
            }
        }),
    )?;
    write_json(
        &home.join(format!("state/traces/{card_a}.json")),
        &json!({
            "card_id": card_a,
            "snapshot": {
                "feed_errors": [], "cached_headlines": 2,
                "instruments": [{ "symbol": "NVDA", "price": 140.0, "change_pct": 2.1 }],
                "measurements": {
                    "plugin_0": { "source": "gpu_cloud.gpu_cloud_signal", "params": { "gpu": "H100" }, "data": { "truncated": false } }
                }
            },
            "trace": {
                "truncated": false, "scored_utc": ts2_scored, "returned_utc": ts2_ret,
                "triage": { "backend": "triage-m", "decision": "ESCALATE_TO_ANALYST", "prompt_injection_prob": 0.01 },
                "requests": [
                    { "latency_ms": 1000, "tools": [{ "tool": "exec", "operations": ["market_overview"] }] },
                    { "latency_ms": 1000, "tools": [{ "tool": "exec", "operations": ["warehouse"] }] },
                    { "latency_ms": 1000, "tools": [] }
                ]
            }
        }),
    )?;

    for (idx, cid, cap, plan, scored, ret, rules, v1, v2, done) in [
        (
            1, "card-b-1", &ts_cap, &ts_plan, &ts_scored, &ts_ret, &ts_rules, &ts_v1, &ts_v2,
            &ts_done,
        ),
        (
            2,
            "card-b-2",
            &ts2_cap,
            &ts2_plan,
            &ts2_scored,
            &ts2_ret,
            &ts2_rules,
            &ts2_v1,
            &ts2_v2,
            &ts2_done,
        ),
    ] {
        write_json(
            &home.join(format!("state/cards/{cid}.json")),
            &json!({
                "card_id": cid, "snapshot_id": format!("snap-b-{idx}"), "mandate_id": "mandate-b", "mandate_revision": "rev-b-same",
                "source_mode": "live-openshell-a", "observed_utc": cap, "first_seen_utc": cap, "created_utc": done,
                "model_verdict": "INSUFFICIENT_EVIDENCE", "verdict": "INSUFFICIENT_EVIDENCE",
                "analyst_summary": "NBIS fell 2% but not enough context.", "strongest_objection": "Unknown.", "next_check": "Retry later.",
                "authoritative_numbers": { "fits_portfolio": true, "top_mover": { "symbol": "NBIS", "change_pct": -2.0 }, "reasons": ["ok"] },
                "alpha_metrics": { "alpha_score": 70.0, "expected_edge_bps": 25.0, "modeled_cost_bps": 10.0, "edge_to_cost_ratio": 2.5 },
                "runtime": { "model_id": "test-model", "sandbox": "ef-b-b" },
                "sandbox_checks_matched": true, "validator_flags": [],
                "verification": {
                    "status": "PASS",
                    "planner": { "frozen_utc": plan, "plan_sha256": "aaaaaaaabbbbcccc", "questions": ["Q1", "Q2"], "runtime": { "sandbox": "ef-c-pb" } },
                    "rules": { "checked_utc": rules, "status": "PASS", "sandbox": "ef-c-rb" },
                    "agents": [
                        { "status": "SUPPORTED", "evidence": "instruments", "omitted": [], "questions": ["Q1"], "reason": "Ok", "returned_utc": v1, "runtime": { "review_input": "restored", "sandbox": "ef-c-b1" } },
                        { "status": "SUPPORTED", "evidence": "instruments", "omitted": [], "questions": ["Q2"], "reason": "Ok", "returned_utc": v2, "runtime": { "review_input": "restored", "sandbox": "ef-c-b2" } }
                    ]
                }
            }),
        )?;
        write_json(
            &home.join(format!("state/traces/{cid}.json")),
            &json!({
                "snapshot": {
                    "feed_errors": [], "cached_headlines": 0,
                    "instruments": [{ "symbol": "NBIS", "price": 92.0, "change_pct": -2.0 }],
                    "measurements": {
                        "plugin_0": { "source": "gpu_cloud.gpu_cloud_signal", "params": { "gpu": "H100" }, "data": { "truncated": false } },
                        "plugin_1": { "source": "gpu_spot.get_vast_quote", "params": { "gpu": "H100" }, "data": { "truncated": true } }
                    }
                },
                "trace": {
                    "scored_utc": scored, "returned_utc": ret,
                    "triage": { "backend": "triage-m", "decision": "ESCALATE_TO_ANALYST", "prompt_injection_prob": 0.02 },
                    "requests": [
                        { "latency_ms": 1500, "tools": [{ "tool": "exec", "operations": ["market_overview"] }] }
                    ]
                }
            }),
        )?;
    }

    let log_path = home.join("state/audit/mandate_runs.jsonl");
    fs::create_dir_all(log_path.parent().unwrap())?;
    let lines = [
        json!({
            "mandate_id": "default", "snapshot_id": "ev-1", "captured": ts2_cap, "time": ts2_ret,
            "status": "Completed", "verdict": "PRICE_CHECK", "feed_errors": 0,
            "event_moves": { "polymarket": 1000, "kalshi": 2000, "compared": 900, "price_moves": 10, "thin": 9, "depth_unavailable": 0, "unverified_trades": 0, "triggered": 1, "sent": 1, "delivery": ["sent"], "partial_prices": false, "news_coverage": { "items": 50, "topics": 5, "missing": 0, "request_errors": 0 }, "trade_gaps": { "missing_history": 0, "stale": 0, "price_mismatch": 0 } }
        }),
        json!({ "mandate_id": "mandate-a", "snapshot_id": "snap-a-1", "captured": ts2_cap, "time": ts2_done, "card_id": card_a, "status": "Completed", "verdict": "REVIEW", "feed_errors": 0 }),
        json!({ "mandate_id": "mandate-b", "snapshot_id": "snap-b-1", "captured": ts_cap, "time": ts_done, "card_id": "card-b-1", "status": "Completed", "verdict": "INSUFFICIENT_EVIDENCE", "feed_errors": 0 }),
        json!({ "mandate_id": "mandate-b", "snapshot_id": "snap-b-2", "captured": ts2_cap, "time": ts2_done, "card_id": "card-b-2", "status": "Completed", "verdict": "INSUFFICIENT_EVIDENCE", "feed_errors": 0 }),
        json!({ "mandate_id": "mandate-b", "snapshot_id": "snap-b-prov-1", "captured": ts_cap, "time": ts_cap, "card_id": null, "status": "Completed", "verdict": null, "feed_errors": 0 }),
        json!({ "mandate_id": "mandate-b", "snapshot_id": "snap-b-therm", "captured": ts2_cap, "time": ts2_done, "card_id": null, "status": "Temperature limit reached", "verdict": null, "feed_errors": 0, "category": "Temperature reached the application limit" }),
    ];
    fs::write(
        &log_path,
        lines
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )?;

    let baseline_path = tmp.path().join("audit-baseline.json");
    let report = run_json(
        &home,
        &[
            "benchmark",
            "audit",
            "--hours",
            "24",
            "--trace-runs",
            "2",
            "--save-baseline",
            baseline_path.to_str().unwrap(),
        ],
    )?;

    let ms = report["mandates"].as_array().unwrap();
    let mon = ms.iter().find(|m| m["id"] == "default").unwrap();
    let ma = ms.iter().find(|m| m["id"] == "mandate-a").unwrap();
    let mb = ms.iter().find(|m| m["id"] == "mandate-b").unwrap();

    assert_eq!(mon["kind"], "price_monitor");
    assert!(mon["workflow"].is_null());
    assert_eq!(
        ma["workflow"],
        json!({"cards":1,"complete_traces":1,"research_follow_up":1,
        "verification_plan":1,"valid_reviews":1,"contradictions":0})
    );
    assert_eq!(mb["workflow"]["complete_traces"], 0);
    assert!(mon["pillars"]["p3_swarm"]["score"].is_null());

    // Provider-only run excluded from LLM run completion denominator (3 llm_runs, not 4 total)
    assert_eq!(mb["run_counts"]["provider_only"], 1);
    assert_eq!(mb["run_counts"]["llm_runs"], 3);
    assert_eq!(
        mb["pillars"]["p1_reliability"]["metrics"]["run_completion_rate"]["den"],
        3
    );
    assert!(mb["pillars"]["p4_efficiency"]["metrics"]["mean_queue_wait_s"].is_number());

    assert_eq!(ma["decision_waterfalls"][0]["lazy_abstention"], false);
    assert_eq!(mb["decision_waterfalls"][0]["lazy_abstention"], true);
    assert_eq!(mb["decision_waterfalls"][0]["rubber_stamp_warning"], true);
    assert_eq!(mb["decision_waterfalls"][0]["redundant_replan"], true);
    assert_eq!(mb["decision_waterfalls"][1]["redundant_replan"], false);

    assert!(ma["composite_score"].as_f64().unwrap() > mb["composite_score"].as_f64().unwrap());

    let compared = run_json(
        &home,
        &[
            "benchmark",
            "audit",
            "--hours",
            "24",
            "--compare",
            baseline_path.to_str().unwrap(),
        ],
    )?;
    assert_eq!(compared["comparison"]["llm_composite"]["delta"], 0.0);
    Ok(())
}

#[test]
fn consistency_requires_fresh_matching_runs_and_success_in_every_trial() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("missing-home");
    let a = tmp.path().join("first.json");
    let b = tmp.path().join("second.json");
    let mut report = json!({
        "engine":"live", "model":"test", "dataset_id":"set", "generated_utc":"2026-12-29T12:00:00Z",
        "autonomy":{"version":1,"case_set_sha256":"sample"},
        "cases":[
            {"id":"a","kind":"research_case","status":"PASS","autonomy":{"research_success":true,"end_to_end_success":true}},
            {"id":"b","kind":"research_case","status":"ERROR"},
            {"id":"c","kind":"verifier_fault_case","status":"PASS","autonomy":{"verification_success":true}},
            {"id":"d","kind":"monitor_case","status":"PASS"}
        ]
    });
    let args = [
        "benchmark",
        "consistency",
        a.to_str().unwrap(),
        b.to_str().unwrap(),
    ];
    write_json(&a, &report)?;
    write_json(&b, &report)?;
    assert!(!cli_command(&home).args(args).output()?.status.success());
    report["generated_utc"] = json!("2026-12-29T14:00:00Z");
    report["cases"][0]["autonomy"]["end_to_end_success"] = json!(false);
    report["cases"][1] = json!({"id":"b","kind":"research_case","status":"PASS","autonomy":{"research_success":true,"end_to_end_success":true}});
    write_json(&b, &report)?;
    let out = run_json(&home, &args)?;
    assert_eq!(out["trials"], 2);
    assert_eq!(
        out["research"],
        json!({"num":1,"den":2,"rate":0.5,"errors":1})
    );
    assert_eq!(out["end_to_end"]["rate"], 0.0);
    assert_eq!(out["verification"]["rate"], 1.0);
    for (path, value) in [
        ("/engine", json!("replay")),
        ("/model", json!("other")),
        ("/cases/0/id", json!("wrong")),
        ("/autonomy/version", json!(2)),
        ("/autonomy/case_set_sha256", json!("different")),
    ] {
        let mut bad = report.clone();
        *bad.pointer_mut(path).unwrap() = value;
        write_json(&b, &bad)?;
        assert!(!cli_command(&home).args(args).output()?.status.success());
    }
    assert!(!home.exists());
    Ok(())
}
