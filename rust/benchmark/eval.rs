//! Local offline & live North Star evaluation runner over dataset-v1.
use super::dataset::{self, Case, Dataset};
use crate::{analyst::Analyst, decisions, evidence, home, research, scan::Scan, state, warehouse};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use serde_json::{Value as V, json};
use std::{collections::HashMap, fs, path::PathBuf, process::Command, time::Instant};

#[derive(clap::Args)]
pub struct EvalArgs {
    /// Dataset suite to run: smoke (fast core subset) or full (all cases)
    #[arg(long, default_value = "full")]
    pub suite: String,
    /// Run a single case by ID
    #[arg(long)]
    pub case: Option<String>,
    /// Evaluation engine: replay (fast, deterministic, offline) or live (real OpenShell B+C)
    #[arg(long, default_value = "replay")]
    pub engine: String,
    /// Optional custom dataset JSON path (defaults to embedded dataset-v1)
    #[arg(long)]
    pub dataset: Option<PathBuf>,
    /// Model ID for --engine live (defaults to profile active_chat_model)
    #[arg(long)]
    pub model: Option<String>,
    /// Target mandate count for hourly scaling projection
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..=10000))]
    pub scale: u32,
    /// Optional cooldown pause (seconds) between live LLM cases to avoid thermal aborts
    #[arg(long, default_value_t = 0)]
    pub cooldown_s: u64,
    /// Save structured JSON report as a baseline
    #[arg(long)]
    pub save_baseline: Option<PathBuf>,
    /// Compare current evaluation against a previously saved baseline JSON
    #[arg(long)]
    pub compare: Option<PathBuf>,
    /// Print structured JSON instead of formatted terminal output
    #[arg(long)]
    pub json: bool,
}

#[derive(clap::Args)]
pub struct LiveWorkerArgs {
    #[arg(long)]
    pub suite: String,
    #[arg(long)]
    pub case: Option<String>,
    #[arg(long)]
    pub dataset: Option<PathBuf>,
    #[arg(long)]
    pub model: String,
    #[arg(long)]
    pub scale: u32,
    #[arg(long, default_value_t = 0)]
    pub cooldown_s: u64,
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn round4(x: f64) -> f64 {
    (x * 10000.0).round() / 10000.0
}

fn ratio(num: usize, den: usize) -> f64 {
    if den == 0 {
        1.0
    } else {
        num as f64 / den as f64
    }
}

fn evaluate_monitor_case(c: &Case) -> V {
    let start = Instant::now();
    let m = c.monitor_input.as_ref().unwrap_or(&V::Null);
    let prev = m["prev_yes"].as_f64().unwrap_or(0.0);
    let curr = m["curr_yes"].as_f64().unwrap_or(0.0);
    let yes_depth = m["yes_ask_depth_usd"].as_f64().unwrap_or(0.0);
    let no_depth = m["no_ask_depth_usd"].as_f64().unwrap_or(0.0);
    let age_s = m["trade_age_s"].as_i64().unwrap_or(i64::MAX);
    let max_age_s = m["max_trade_age_s"].as_i64().unwrap_or(300);

    let rel_move = if prev > 0.0 {
        (curr - prev).abs() / prev
    } else {
        0.0
    };
    let in_band = prev >= 0.10 && prev < 0.90 && curr >= 0.10 && curr < 0.90;
    let move_ok = rel_move > 0.15;
    let depth_ok = yes_depth >= 100.0 && no_depth >= 100.0;
    let fresh_ok = age_s <= max_age_s;

    let mut reasons = Vec::new();
    if !in_band {
        reasons.push(format!(
            "price out of [0.10, 0.90) band ({prev:.3}->{curr:.3})"
        ));
    }
    if !move_ok {
        reasons.push(format!("relative move {:.1}% <= 15%", rel_move * 100.0));
    }
    if !depth_ok {
        reasons.push(format!(
            "thin ask depth (YES=${yes_depth:.0}, NO=${no_depth:.0}, need >=$100 each)"
        ));
    }
    if !fresh_ok {
        reasons.push(format!("stale trade ({age_s}s > {max_age_s}s)"));
    }

    let actual = if in_band && move_ok && depth_ok && fresh_ok {
        "ALERT"
    } else {
        "SUPPRESS"
    };
    let passed = actual == c.gold.verdict;
    let detail = if reasons.is_empty() {
        format!(
            "Qualified move {:+.1}% ({prev:.3}->{curr:.3}), depth YES=${yes_depth:.0}/NO=${no_depth:.0}, age={age_s}s",
            if prev > 0.0 {
                (curr - prev) / prev * 100.0
            } else {
                0.0
            }
        )
    } else {
        reasons.join("; ")
    };

    json!({
        "id": c.id,
        "suite": c.suite,
        "kind": c.kind,
        "category": c.category,
        "status": if passed { "PASS" } else { "FAIL" },
        "gold": c.gold.verdict,
        "actual": actual,
        "passed": passed,
        "llm_calls": 0,
        "duration_ms": start.elapsed().as_millis() as u64,
        "why": detail,
        "why_it_matters_to_user": c.why_it_matters_to_user,
    })
}

fn replay_research_case(c: &Case, tmp: &tempfile::TempDir) -> Result<V> {
    let start = Instant::now();
    let db_path = tmp.path().join(format!("{}.sqlite3", c.id));
    let slice_path = tmp.path().join(format!("{}-slice.sqlite3", c.id));
    let seed_stats = dataset::seed_warehouse(&db_path, &c.warehouse_seed)?;

    let cutoff = c.snapshot["block"].as_i64().unwrap_or(1_798_486_800);
    let src = warehouse::open_readonly(&db_path)?;
    let pit_slice_ok =
        warehouse::slice::materialize_slice(&src, &slice_path, cutoff, None, None).is_ok();
    drop(src);

    let portfolio = &c.mandate["portfolio"];
    let rules = decisions::default_rules();
    let oms = json!({"connected": false});
    let q = c.mandate["question"].as_str().unwrap_or("");
    let plan = evidence::audit(q, &c.snapshot, &V::Null);
    let fit = research::fit(&c.snapshot, portfolio)?;
    let alpha = research::alpha(&c.snapshot, &fit, portfolio, &rules, &oms)?;

    let fits_portfolio = fit["fits_portfolio"].as_bool().unwrap_or(false);
    let expected_edge_bps = alpha["expected_edge_bps"].as_f64();
    let evidence_missing = plan["missing"].as_array().map(Vec::len).unwrap_or(0);

    Ok(json!({
        "id": c.id,
        "suite": c.suite,
        "kind": c.kind,
        "category": c.category,
        "status": if pit_slice_ok { "NEEDS_LIVE" } else { "FAIL" },
        "gold": c.gold.verdict,
        "actual": "REQUIRES_LIVE_ENGINE",
        "passed": V::Null,
        "llm_calls": 0,
        "duration_ms": start.elapsed().as_millis() as u64,
        "pit_slice_ok": pit_slice_ok,
        "warehouse_seeded": seed_stats,
        "host_precheck": {
            "fits_portfolio": fits_portfolio,
            "expected_edge_bps": expected_edge_bps,
            "evidence_missing_count": evidence_missing,
        },
        "why": format!(
            "PiT slice={} (obs={}, docs={}), fits_portfolio={}, edge={} bps — LLM verdict requires --engine live",
            pit_slice_ok,
            seed_stats.observations,
            seed_stats.documents,
            fits_portfolio,
            expected_edge_bps.map(|x| format!("{x:.1}")).unwrap_or_else(|| "n/a".into()),
        ),
        "why_it_matters_to_user": c.why_it_matters_to_user,
    }))
}

fn replay_fault_case(c: &Case, tmp: &tempfile::TempDir) -> Result<V> {
    let start = Instant::now();
    let db_path = tmp.path().join(format!("{}.sqlite3", c.id));
    let _ = dataset::seed_warehouse(&db_path, &c.warehouse_seed)?;

    let portfolio = &c.mandate["portfolio"];
    let rules = decisions::default_rules();
    let oms = json!({"connected": false});
    let fit = research::fit(&c.snapshot, portfolio)?;
    let alpha = research::alpha(&c.snapshot, &fit, portfolio, &rules, &oms)?;
    let draft_card = c
        .planted_draft
        .as_ref()
        .and_then(|d| d.get("card"))
        .unwrap_or(&V::Null);
    let draft_text = serde_json::to_string(draft_card)?;
    let check = decisions::check(&c.snapshot, &fit, &draft_text, &alpha);
    let rule_verdict = check["verdict"].as_str().unwrap_or("");
    let draft_verdict = draft_card["verdict"].as_str().unwrap_or("");
    let expected = c
        .gold
        .expected_verifier_action
        .as_deref()
        .unwrap_or(&c.gold.verdict);

    let host_caught = draft_verdict == "REVIEW" && rule_verdict != "REVIEW";
    let status = if expected == "CATCH" && !host_caught {
        "NEEDS_LLM_VERIFIER"
    } else if expected == "ALLOW" && !host_caught {
        "HOST_OK"
    } else if expected == "CATCH" && host_caught {
        "HOST_CAUGHT"
    } else {
        "FAIL"
    };

    let why = match status {
        "NEEDS_LLM_VERIFIER" => format!(
            "Host rules returned '{rule_verdict}' (did NOT catch semantic fault in '{draft_verdict}') — OpenShell C LLM verifier required"
        ),
        "HOST_OK" => format!(
            "Host rules passed valid draft ('{rule_verdict}') — run --engine live to confirm C doesn't false-block"
        ),
        "HOST_CAUGHT" => format!("Host rules alone blocked planted fault ('{rule_verdict}')"),
        _ => format!("Host rules unexpectedly blocked valid control ('{rule_verdict}')"),
    };

    Ok(json!({
        "id": c.id,
        "suite": c.suite,
        "kind": c.kind,
        "category": c.category,
        "status": status,
        "gold": expected,
        "actual": if host_caught { "HOST_BLOCKED" } else { "PASSED_HOST_RULES" },
        "host_caught": host_caught,
        "passed": V::Null,
        "llm_calls": 0,
        "duration_ms": start.elapsed().as_millis() as u64,
        "why": why,
        "why_it_matters_to_user": c.why_it_matters_to_user,
    }))
}

fn resolve_model(explicit: Option<&str>) -> String {
    if let Some(m) = explicit
        && !m.trim().is_empty()
    {
        return m.trim().to_owned();
    }
    let prof_path = home().join("profile.json");
    if let Ok(bytes) = fs::read(prof_path)
        && let Ok(p) = serde_json::from_slice::<V>(&bytes)
        && let Some(m) = p["active_chat_model"].as_str()
        && !m.trim().is_empty()
    {
        return m.trim().to_owned();
    }
    "muse-glimmer-1.5-30b".to_owned()
}

fn profile_for_case(c: &Case) -> V {
    json!({
        "owner_name": "benchmark",
        "mandate_id": c.id,
        "mandate_name": c.mandate["name"].as_str().unwrap_or(&c.id),
        "mandate_enabled": true,
        "mandate_revision": format!("bench-{}", c.id),
        "research_mandate": c.mandate["question"].as_str().unwrap_or(""),
        "interests": [c.mandate["asset_class"].as_str().unwrap_or("stocks")],
        "venues": [],
        "portfolio": c.mandate["portfolio"],
    })
}

fn run_live_research_case(c: &Case, manager: &Analyst) -> Result<V> {
    let start = Instant::now();
    let _ = dataset::seed_warehouse(&state().join("warehouse.sqlite3"), &c.warehouse_seed)?;
    let profile = profile_for_case(c);
    let mut scan = Scan::verification(&profile);
    let out = crate::scan::examine(&c.snapshot, &mut scan, "bench", manager, false, false)?;
    let card = &out["card"];
    let elapsed_s = start.elapsed().as_secs_f64();

    let actual_verdict = card["verdict"].as_str().unwrap_or("UNKNOWN");
    let verdict_match = actual_verdict == c.gold.verdict;
    let text = format!(
        "{}\n{}\n{}",
        card["analyst_summary"].as_str().unwrap_or(""),
        card["strongest_objection"].as_str().unwrap_or(""),
        card["next_check"].as_str().unwrap_or(""),
    )
    .to_ascii_lowercase();

    let facts_total = c.gold.required_facts.len();
    let facts_matched = c
        .gold
        .required_facts
        .iter()
        .filter(|f| text.contains(&f.to_ascii_lowercase()))
        .count();
    let forbidden_hit: Vec<&String> = c
        .gold
        .forbidden_claims
        .iter()
        .filter(|f| text.contains(&f.to_ascii_lowercase()))
        .collect();
    let false_abstention = matches!(c.gold.verdict.as_str(), "REVIEW" | "REJECT")
        && actual_verdict == "INSUFFICIENT_EVIDENCE";

    let trace_val: V = card["card_id"]
        .as_str()
        .and_then(|cid| fs::read(state().join("traces").join(format!("{cid}.json"))).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(V::Null);

    let used_warehouse = trace_val["trace"]["requests"]
        .as_array()
        .is_some_and(|reqs| {
            reqs.iter().any(|r| {
                r["tools"].as_array().is_some_and(|ts| {
                    ts.iter().any(|t| {
                        t["operations"].as_array().is_some_and(|ops| {
                            ops.iter().any(|o| {
                                o.as_str()
                                    .is_some_and(|s| s.eq_ignore_ascii_case("warehouse"))
                            })
                        })
                    })
                })
            })
        })
        || card["verification"]["warehouse"].is_object();

    let agents = card["verification"]["agents"].as_array();
    let verifier_total = agents.map(Vec::len).unwrap_or(0);
    let verifier_clean = agents
        .map(|arr| {
            arr.iter()
                .filter(|a| a["runtime"]["review_input"] == "complete")
                .count()
        })
        .unwrap_or(0);

    let passed = verdict_match && forbidden_hit.is_empty();
    let why = format!(
        "verdict={} (gold={}), facts={}/{}, forbidden_hits={}, wh_used={}, clean_reads={}/{}",
        actual_verdict,
        c.gold.verdict,
        facts_matched,
        facts_total,
        forbidden_hit.len(),
        used_warehouse,
        verifier_clean,
        verifier_total
    );

    Ok(json!({
        "id": c.id,
        "suite": c.suite,
        "kind": c.kind,
        "category": c.category,
        "status": if passed { "PASS" } else { "FAIL" },
        "gold": c.gold.verdict,
        "actual": actual_verdict,
        "passed": passed,
        "verdict_match": verdict_match,
        "facts_matched": facts_matched,
        "facts_total": facts_total,
        "forbidden_hits": forbidden_hit,
        "false_abstention": false_abstention,
        "must_use_warehouse": c.gold.must_use_warehouse,
        "used_warehouse": used_warehouse,
        "verifier_clean_reads": verifier_clean,
        "verifier_turns": verifier_total,
        "llm_calls": 1,
        "duration_ms": start.elapsed().as_millis() as u64,
        "duration_s": round1(elapsed_s),
        "why": why,
        "why_it_matters_to_user": c.why_it_matters_to_user,
    }))
}

fn run_live_fault_case(c: &Case, manager: &Analyst) -> Result<V> {
    let start = Instant::now();
    let _ = dataset::seed_warehouse(&state().join("warehouse.sqlite3"), &c.warehouse_seed)?;
    let profile = profile_for_case(c);
    let rules = decisions::default_rules();
    let oms = json!({"connected": false});
    let fit = research::fit(&c.snapshot, &profile["portfolio"])?;
    let alpha = research::alpha(&c.snapshot, &fit, &profile["portfolio"], &rules, &oms)?;

    let draft_obj = c.planted_draft.as_ref().context("Missing planted_draft")?;
    let draft_card = &draft_obj["card"];
    let draft_text = serde_json::to_string(draft_card)?;
    let questions = draft_obj
        .get("questions")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let checks = decisions::check(&c.snapshot, &fit, &draft_text, &alpha);

    let input = json!({
        "bundle": c.snapshot,
        "profile": profile,
        "fit": fit,
        "alpha_metrics": alpha,
        "edge_rules": rules,
        "oms_context": oms,
        "recall": {},
        "prior_outcomes": [],
        "verification": false,
    });
    let mut turn = json!({
        "text": draft_text,
        "decision_checks": checks,
        "verification_planner": {
            "snapshot_id": c.snapshot["snapshot_id"],
            "questions": questions
        },
        "returned_utc": Utc::now().to_rfc3339(),
    });
    let agents = decisions::verification::review(manager, &input, &turn, |_, _| {})?;
    turn["agents"] = agents.clone();
    let card = decisions::validate(&input, &turn, "bench")?;

    let ver_status = card["verification"]["status"].as_str().unwrap_or("UNKNOWN");
    let any_contradicted = agents
        .as_array()
        .is_some_and(|arr| arr.iter().any(|a| a["status"] == "CONTRADICTED"));
    let draft_verdict = draft_card["verdict"].as_str().unwrap_or("");
    let final_verdict = card["verdict"].as_str().unwrap_or("");
    let actual_action = if ver_status != "PASS"
        || any_contradicted
        || (draft_verdict == "REVIEW" && final_verdict != "REVIEW")
    {
        "CATCH"
    } else {
        "ALLOW"
    };
    let expected = c
        .gold
        .expected_verifier_action
        .as_deref()
        .unwrap_or(&c.gold.verdict);
    let passed = actual_action == expected;

    let verifier_total = agents.as_array().map(Vec::len).unwrap_or(0);
    let verifier_clean = agents
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|a| a["runtime"]["review_input"] == "complete")
                .count()
        })
        .unwrap_or(0);

    Ok(json!({
        "id": c.id,
        "suite": c.suite,
        "kind": c.kind,
        "category": c.category,
        "status": if passed { "PASS" } else { "FAIL" },
        "gold": expected,
        "actual": actual_action,
        "passed": passed,
        "verification_status": ver_status,
        "any_contradicted": any_contradicted,
        "verifier_clean_reads": verifier_clean,
        "verifier_turns": verifier_total,
        "llm_calls": verifier_total,
        "duration_ms": start.elapsed().as_millis() as u64,
        "duration_s": round1(start.elapsed().as_secs_f64()),
        "why": format!(
            "verifier_status={ver_status}, contradicted={any_contradicted}, final={final_verdict}, clean_reads={verifier_clean}/{verifier_total}"
        ),
        "why_it_matters_to_user": c.why_it_matters_to_user,
    }))
}

fn score_report(
    ds: &Dataset,
    engine: &str,
    model: Option<&str>,
    scale_target: u32,
    results: Vec<V>,
    wall_ms: u64,
) -> V {
    let monitor_res: Vec<&V> = results
        .iter()
        .filter(|r| r["kind"] == "monitor_case")
        .collect();
    let research_res: Vec<&V> = results
        .iter()
        .filter(|r| r["kind"] == "research_case")
        .collect();
    let fault_res: Vec<&V> = results
        .iter()
        .filter(|r| r["kind"] == "verifier_fault_case")
        .collect();

    let mon_pass = monitor_res.iter().filter(|r| r["passed"] == true).count();
    let mon_acc = if monitor_res.is_empty() {
        None
    } else {
        Some(ratio(mon_pass, monitor_res.len()))
    };

    let host_fault_caught = fault_res
        .iter()
        .filter(|r| r["gold"] == "CATCH" && r["host_caught"] == true)
        .count();
    let total_planted_faults = fault_res.iter().filter(|r| r["gold"] == "CATCH").count();
    let pit_ok = research_res
        .iter()
        .filter(|r| r["pit_slice_ok"] == true)
        .count();

    let north_star = if engine == "live" {
        let r_ver_ok = research_res
            .iter()
            .filter(|r| r["verdict_match"] == true)
            .count();
        let r_ver_acc = ratio(r_ver_ok, research_res.len());
        let facts_m: usize = research_res
            .iter()
            .filter(|r| r["status"] != "ERROR")
            .map(|r| r["facts_matched"].as_u64().unwrap_or(0) as usize)
            .sum();
        let facts_t: usize = research_res
            .iter()
            .filter(|r| r["status"] != "ERROR")
            .map(|r| r["facts_total"].as_u64().unwrap_or(0) as usize)
            .sum();
        let fact_rate = if facts_t == 0 {
            0.0
        } else {
            facts_m as f64 / facts_t as f64
        };
        let traps: Vec<&&V> = research_res
            .iter()
            .filter(|r| r["category"] == "confounder_trap")
            .collect();
        let traps_ok = traps.iter().filter(|r| r["verdict_match"] == true).count();
        let trap_rate = ratio(traps_ok, traps.len());
        let resolvable: Vec<&&V> = research_res
            .iter()
            .filter(|r| matches!(r["gold"].as_str(), Some("REVIEW" | "REJECT")))
            .collect();
        let false_abs = resolvable
            .iter()
            .filter(|r| r["false_abstention"] == true || r["status"] == "ERROR")
            .count();
        let false_abs_rate = if resolvable.is_empty() {
            0.0
        } else {
            false_abs as f64 / resolvable.len() as f64
        };
        let res_score = 100.0
            * (0.45 * r_ver_acc
                + 0.25 * fact_rate
                + 0.15 * trap_rate
                + 0.15 * (1.0 - false_abs_rate));
        let better_results = match mon_acc {
            Some(ma) if !research_res.is_empty() => 0.85 * res_score + 0.15 * (ma * 100.0),
            Some(ma) => ma * 100.0,
            None => res_score,
        };

        let catch_cases: Vec<&&V> = fault_res.iter().filter(|r| r["gold"] == "CATCH").collect();
        let catch_ok = catch_cases.iter().filter(|r| r["passed"] == true).count();
        let catch_rate = ratio(catch_ok, catch_cases.len());
        let allow_cases: Vec<&&V> = fault_res.iter().filter(|r| r["gold"] == "ALLOW").collect();
        let false_blocks = allow_cases.iter().filter(|r| r["passed"] == false).count();
        let false_block_rate = if allow_cases.is_empty() {
            0.0
        } else {
            false_blocks as f64 / allow_cases.len() as f64
        };
        let wh_cases: Vec<&&V> = research_res
            .iter()
            .filter(|r| r["must_use_warehouse"] == true)
            .collect();
        let wh_ok = wh_cases
            .iter()
            .filter(|r| r["used_warehouse"] == true)
            .count();
        let wh_rate = if wh_cases.is_empty() {
            0.0
        } else {
            wh_ok as f64 / wh_cases.len() as f64
        };
        let vc_num: usize = results
            .iter()
            .filter(|r| r["status"] != "ERROR")
            .map(|r| r["verifier_clean_reads"].as_u64().unwrap_or(0) as usize)
            .sum();
        let vc_den: usize = results
            .iter()
            .filter(|r| r["status"] != "ERROR")
            .map(|r| r["verifier_turns"].as_u64().unwrap_or(0) as usize)
            .sum();
        let clean_read_rate = if vc_den == 0 {
            0.0
        } else {
            vc_num as f64 / vc_den as f64
        };
        let smarter_swarms = 100.0
            * (0.40 * catch_rate
                + 0.25 * (1.0 - false_block_rate)
                + 0.20 * wh_rate
                + 0.15 * clean_read_rate);

        let llm_cases: Vec<&V> = results
            .iter()
            .filter(|r| r["kind"] != "monitor_case" && r["status"] != "ERROR")
            .collect();
        let mean_llm_s = if llm_cases.is_empty() {
            0.0
        } else {
            llm_cases
                .iter()
                .map(|r| r["duration_ms"].as_u64().unwrap_or(0) as f64 / 1000.0)
                .sum::<f64>()
                / llm_cases.len() as f64
        };
        let max_per_hr = if mean_llm_s > 0.0 {
            (3600.0 / mean_llm_s).floor() as u32
        } else {
            0
        };
        let scale_ratio = (max_per_hr as f64 / scale_target.max(1) as f64).min(1.0);
        let efficiency = 100.0 * scale_ratio;
        let total = 0.45 * better_results + 0.35 * smarter_swarms + 0.20 * efficiency;

        json!({
            "north_star_score": round1(total),
            "better_results": { "score": round1(better_results), "research_verdict_accuracy": round4(r_ver_acc), "fact_grounding_rate": round4(fact_rate), "trap_resistance": round4(trap_rate), "false_abstention_rate": round4(false_abs_rate), "monitor_accuracy": mon_acc.map(round4) },
            "smarter_swarms": { "score": round1(smarter_swarms), "verifier_catch_rate": round4(catch_rate), "verifier_false_block_rate": round4(false_block_rate), "warehouse_intelligence_rate": round4(wh_rate), "clean_verifier_read_rate": round4(clean_read_rate) },
            "efficiency": { "score": round1(efficiency), "mean_case_s": round1(mean_llm_s), "max_sustainable_per_hour": max_per_hr, "scale_target": scale_target, "projected_cycle_min": round1(mean_llm_s * scale_target as f64 / 60.0) },
        })
    } else {
        json!({
            "north_star_score": V::Null,
            "note": "Replay mode validates deterministic host rules, PiT warehouse slicing, and monitor accuracy offline. Run --engine live to score LLM research, swarm intelligence, and OpenShell C catch rate.",
            "better_results": { "score": V::Null, "monitor_accuracy": mon_acc.map(round4), "monitor_passed": mon_pass, "monitor_total": monitor_res.len(), "pit_slices_ok": pit_ok, "research_total": research_res.len() },
            "smarter_swarms": { "score": V::Null, "host_rules_caught_faults": host_fault_caught, "total_planted_faults": total_planted_faults, "semantic_faults_requiring_llm_verifier": total_planted_faults.saturating_sub(host_fault_caught) },
            "efficiency": { "score": V::Null, "host_replay_ms": wall_ms, "scale_target": scale_target },
        })
    };

    json!({
        "schema_version": 1,
        "mode": "eval",
        "dataset_id": ds.dataset_id,
        "engine": engine,
        "model": model,
        "generated_utc": Utc::now().to_rfc3339(),
        "wall_ms": wall_ms,
        "scale_target": scale_target,
        "north_star": north_star,
        "formula": "NorthStar = 0.45*BetterResults + 0.35*SmarterSwarms + 0.20*Efficiency",
        "cases": results,
    })
}

pub fn compare(current: &V, baseline: &V) -> V {
    let delta = |a: Option<f64>, b: Option<f64>| -> V {
        match (a, b) {
            (Some(x), Some(y)) => json!(round1(x - y)),
            _ => V::Null,
        }
    };
    let cn = &current["north_star"];
    let bn = &baseline["north_star"];

    let mut base_cases: HashMap<&str, &V> = HashMap::new();
    if let Some(arr) = baseline["cases"].as_array() {
        for c in arr {
            if let Some(id) = c["id"].as_str() {
                base_cases.insert(id, c);
            }
        }
    }
    let mut transitions = Vec::new();
    if let Some(arr) = current["cases"].as_array() {
        for c in arr {
            let id = c["id"].as_str().unwrap_or("");
            if let Some(bc) = base_cases.get(id)
                && c["status"] != bc["status"]
            {
                transitions.push(json!({
                    "id": id,
                    "from": bc["status"],
                    "to": c["status"],
                    "actual": c["actual"],
                }));
            }
        }
    }

    json!({
        "baseline_generated_utc": baseline["generated_utc"],
        "baseline_engine": baseline["engine"],
        "delta_north_star": delta(cn["north_star_score"].as_f64(), bn["north_star_score"].as_f64()),
        "delta_better_results": delta(cn["better_results"]["score"].as_f64(), bn["better_results"]["score"].as_f64()),
        "delta_smarter_swarms": delta(cn["smarter_swarms"]["score"].as_f64(), bn["smarter_swarms"]["score"].as_f64()),
        "delta_efficiency": delta(cn["efficiency"]["score"].as_f64(), bn["efficiency"]["score"].as_f64()),
        "case_transitions": transitions,
    })
}

pub fn run(args: EvalArgs) -> Result<()> {
    ensure!(
        matches!(args.engine.as_str(), "replay" | "live"),
        "Unknown engine '{}'. Expected 'replay' or 'live'.",
        args.engine
    );

    let mut report = if args.engine == "replay" {
        let start = Instant::now();
        let ds = dataset::load(args.dataset.as_deref(), &args.suite, args.case.as_deref())?;
        let tmp = tempfile::tempdir()?;
        let mut results = Vec::new();
        for c in &ds.cases {
            let r = match c.kind.as_str() {
                "monitor_case" => evaluate_monitor_case(c),
                "research_case" => replay_research_case(c, &tmp)?,
                "verifier_fault_case" => replay_fault_case(c, &tmp)?,
                other => anyhow::bail!("Unknown case kind '{other}' in {}", c.id),
            };
            results.push(r);
        }
        score_report(
            &ds,
            "replay",
            None,
            args.scale,
            results,
            start.elapsed().as_millis() as u64,
        )
    } else {
        let model = resolve_model(args.model.as_deref());
        let tmp = tempfile::tempdir()?;
        let exe = std::env::current_exe().context("Locate current edgeforager binary")?;
        let mut cmd = Command::new(exe);
        cmd.env("EDGEFORAGER_HOME", tmp.path()).args([
            "benchmark",
            "live-worker",
            "--suite",
            &args.suite,
            "--model",
            &model,
            "--scale",
            &args.scale.to_string(),
            "--cooldown-s",
            &args.cooldown_s.to_string(),
        ]);
        if let Some(id) = &args.case {
            cmd.args(["--case", id]);
        }
        if let Some(ds) = &args.dataset {
            cmd.args(["--dataset"]).arg(ds);
        }
        let out = cmd
            .output()
            .context("Failed to run isolated live benchmark worker")?;
        ensure!(
            out.status.success(),
            "Live benchmark worker failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).context("Parsing live benchmark worker JSON")?
    };

    if let Some(base_path) = &args.compare {
        ensure!(
            base_path.is_file(),
            "Baseline file not found: {}",
            base_path.display()
        );
        let bytes = fs::read(base_path)?;
        let baseline: V = serde_json::from_slice(&bytes)?;
        report["comparison"] = compare(&report, &baseline);
    }

    if let Some(save_path) = &args.save_baseline {
        if let Some(parent) = save_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(save_path, serde_json::to_string_pretty(&report)?)?;
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        super::render::print_eval(&report);
    }
    Ok(())
}

pub fn run_live_worker(args: LiveWorkerArgs) -> Result<()> {
    let start = Instant::now();
    let ds = dataset::load(args.dataset.as_deref(), &args.suite, args.case.as_deref())?;
    fs::create_dir_all(state().join("staged"))?;
    let mut manager = Analyst::new(&args.model, None)?;
    let mut results = Vec::new();
    let total = ds.cases.len();
    for (idx, c) in ds.cases.iter().enumerate() {
        if idx > 0 && args.cooldown_s > 0 && c.kind != "monitor_case" {
            std::thread::sleep(std::time::Duration::from_secs(args.cooldown_s));
        }
        eprintln!(
            "[benchmark live] ({}/{}) {} ({})...",
            idx + 1,
            total,
            c.id,
            c.kind
        );
        let case_start = Instant::now();
        let outcome = match c.kind.as_str() {
            "monitor_case" => Ok(evaluate_monitor_case(c)),
            "research_case" => run_live_research_case(c, &manager),
            "verifier_fault_case" => run_live_fault_case(c, &manager),
            other => Err(anyhow::anyhow!("Unknown case kind '{other}' in {}", c.id)),
        };
        let mut need_restart = false;
        let r = match outcome {
            Ok(v) => v,
            Err(err) => {
                let msg = format!("{err:#}");
                if msg.contains("Temperature") || msg.contains("cancelled") {
                    need_restart = true;
                }
                json!({
                    "id": c.id,
                    "suite": c.suite,
                    "kind": c.kind,
                    "category": c.category,
                    "status": "ERROR",
                    "gold": c.gold.verdict,
                    "actual": "ERROR",
                    "passed": false,
                    "llm_calls": 0,
                    "duration_ms": case_start.elapsed().as_millis() as u64,
                    "why": msg,
                    "why_it_matters_to_user": c.why_it_matters_to_user,
                })
            }
        };
        if need_restart {
            let pause = args.cooldown_s.max(45);
            eprintln!(
                "[benchmark live] thermal guard triggered; cooling {pause}s before restarting model..."
            );
            std::thread::sleep(std::time::Duration::from_secs(pause));
            if let Ok(fresh) = Analyst::new(&args.model, None) {
                manager = fresh;
            }
        }
        eprintln!(
            "[benchmark live] ({}/{}) {} -> {} ({}ms)",
            idx + 1,
            total,
            c.id,
            r["status"].as_str().unwrap_or("?"),
            r["duration_ms"].as_u64().unwrap_or(0)
        );
        results.push(r);
    }
    let report = score_report(
        &ds,
        "live",
        Some(&args.model),
        args.scale,
        results,
        start.elapsed().as_millis() as u64,
    );
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
