use super::{MandateInfo, RunEntry, WarehouseInventory, stamp_dt, stamp_secs};
use chrono::{DateTime, Utc};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(super) struct EvaluateInput<'a> {
    pub generated_utc: DateTime<Utc>,
    pub window_hours: u64,
    pub scale_target: u32,
    pub state_root: &'a str,
    pub mandates: &'a [MandateInfo],
    pub runs: &'a [RunEntry],
    pub cards: &'a HashMap<String, V>,
    pub traces: &'a HashMap<String, V>,
    pub warehouse: &'a WarehouseInventory,
    pub auto_swarm: Option<&'a V>,
    pub trace_runs: usize,
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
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

fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}

fn str_at<'a>(v: &'a V, k: &str) -> &'a str {
    v.get(k).and_then(V::as_str).unwrap_or("")
}

fn u64_at(v: &V, k: &str) -> u64 {
    v.get(k).and_then(V::as_u64).unwrap_or(0)
}

fn f64_at(v: &V, k: &str) -> Option<f64> {
    v.get(k).and_then(V::as_f64)
}

fn is_failed_status(status: &str) -> bool {
    let s = status.to_ascii_lowercase();
    s.contains("fail")
        || s.contains("error")
        || s.contains("temperature")
        || s.contains("partial")
        || s.contains("missing")
        || s.contains("abort")
        || s.contains("timeout")
        || s.contains("stall")
}

fn is_thermal_status(status: &str) -> bool {
    status.to_ascii_lowercase().contains("temperature")
}

fn mandate_kind(m: &MandateInfo, m_runs: &[&RunEntry]) -> &'static str {
    let has_event_moves = m.extras.iter().any(|e| e == "event-moves");
    let all_price_check = !m_runs.is_empty()
        && m_runs
            .iter()
            .all(|r| r.verdict.as_deref() == Some("PRICE_CHECK"));
    if has_event_moves || all_price_check {
        "price_monitor"
    } else {
        "llm_research"
    }
}

fn matching_warehouse_rows(m: &MandateInfo, wh: &WarehouseInventory) -> u64 {
    let mut symbols: BTreeSet<String> = BTreeSet::new();
    for s in &m.symbols {
        symbols.insert(s.to_ascii_uppercase());
    }
    let mut total = 0u64;
    for sym in symbols {
        if let Some(&cnt) = wh.by_symbol.get(&sym) {
            total += cnt;
        }
    }
    total
}

fn auto_swarm_is_fresh(
    auto_swarm: Option<&V>,
    now: DateTime<Utc>,
    window_hours: u64,
) -> (bool, String) {
    let Some(s) = auto_swarm else {
        return (false, "auto_swarm.json missing".to_owned());
    };
    let last_ok = stamp_dt(s.get("last_success_utc"));
    let reason = str_at(s, "reason").to_owned();
    let max_age_hours = if window_hours == 0 {
        24
    } else {
        window_hours.max(24)
    };
    match last_ok {
        Some(ts) => {
            let age_hours = (now - ts).num_seconds().max(0) as f64 / 3600.0;
            if age_hours <= max_age_hours as f64 {
                (true, format!("last success {:.1}h ago", age_hours))
            } else {
                (
                    false,
                    format!(
                        "stale: last success {:.1}d ago ({})",
                        age_hours / 24.0,
                        if reason.is_empty() {
                            str_at(s, "status")
                        } else {
                            &reason
                        }
                    ),
                )
            }
        }
        None => (
            false,
            format!("no recorded success ({})", str_at(s, "status")),
        ),
    }
}

fn plugin_terms(source: &str, params: &V) -> Vec<String> {
    let mut terms = Vec::new();
    let s_low = source.to_ascii_lowercase();
    let provider = s_low.split('.').next().unwrap_or(&s_low);
    if !provider.is_empty() {
        terms.push(provider.to_owned());
    }
    if provider == "gpu_cloud" {
        terms.extend(
            ["cloud", "median", "on-demand", "on demand"]
                .into_iter()
                .map(str::to_owned),
        );
    } else if provider == "gpu_spot" {
        terms.extend(["spot", "vast"].into_iter().map(str::to_owned));
    } else if provider == "yahoo" {
        if let Some(sym) = params.get("symbol").and_then(V::as_str) {
            terms.push(sym.to_ascii_lowercase());
        }
    }
    for k in ["gpu", "query", "series_ticker", "symbol"] {
        if let Some(val) = params.get(k).and_then(V::as_str)
            && !val.trim().is_empty()
        {
            terms.push(val.to_ascii_lowercase());
        }
    }
    terms
}

fn analyze_card_utilization(card: &V, trace: Option<&V>, wh_rows: u64) -> V {
    let text = format!(
        "{}\n{}\n{}",
        str_at(card, "analyst_summary"),
        str_at(card, "strongest_objection"),
        str_at(card, "next_check")
    )
    .to_ascii_lowercase();

    let snap = trace.and_then(|t| t.get("snapshot"));
    let mut referenced = Vec::new();
    let mut unreferenced = Vec::new();

    // Check staged instruments (symbols)
    let mut instruments_detail = Vec::new();
    if let Some(arr) = snap
        .and_then(|s| s.get("instruments"))
        .and_then(V::as_array)
    {
        for item in arr {
            let sym = str_at(item, "symbol");
            if sym.is_empty() {
                continue;
            }
            let hit = text.contains(&sym.to_ascii_lowercase());
            let label = format!("instrument:{sym}");
            if hit {
                referenced.push(label);
            } else {
                unreferenced.push(label);
            }
            instruments_detail.push(json!({
                "symbol": sym,
                "price": item.get("price").cloned().unwrap_or(V::Null),
                "change_pct": item.get("change_pct").cloned().unwrap_or(V::Null),
                "referenced": hit,
            }));
        }
    } else if let Some(arr) = card
        .get("alpha_metrics")
        .and_then(|a| a.get("ranked_universe"))
        .and_then(V::as_array)
    {
        for item in arr {
            let sym = str_at(item, "symbol");
            if sym.is_empty() {
                continue;
            }
            let hit = text.contains(&sym.to_ascii_lowercase());
            let label = format!("instrument:{sym}");
            if hit {
                referenced.push(label);
            } else {
                unreferenced.push(label);
            }
            instruments_detail.push(json!({
                "symbol": sym,
                "price": item.get("price").cloned().unwrap_or(V::Null),
                "change_pct": item.get("change_pct").cloned().unwrap_or(V::Null),
                "referenced": hit,
            }));
        }
    }

    // Check staged plugins grouped cleanly, plus intact vs truncated counts
    let mut plugins_detail = Vec::new();
    let mut plugins_total = 0usize;
    let mut plugins_intact = 0usize;
    let mut plugins_truncated = 0usize;
    let mut provider_groups: BTreeMap<String, (usize, usize, bool, Vec<String>)> = BTreeMap::new();
    // (total, intact, any_hit, sample_keys)

    if let Some(meas) = snap
        .and_then(|s| s.get("measurements"))
        .and_then(V::as_object)
    {
        let mut keys: Vec<&String> = meas.keys().collect();
        keys.sort();
        for key in keys {
            let val = &meas[key];
            if !val.is_object() {
                continue;
            }
            let source = str_at(val, "source");
            let params = val.get("params").unwrap_or(&V::Null);
            let truncated = val
                .get("data")
                .and_then(|d| d.get("truncated"))
                .and_then(V::as_bool)
                .unwrap_or(false);
            plugins_total += 1;
            if truncated {
                plugins_truncated += 1;
            } else {
                plugins_intact += 1;
            }
            let mut terms = plugin_terms(source, params);
            terms.push(key.to_ascii_lowercase());
            let hit = terms.iter().any(|t| !t.is_empty() && text.contains(t));
            plugins_detail.push(json!({
                "key": key,
                "source": source,
                "params": params,
                "truncated": truncated,
                "referenced": hit,
            }));
            let provider = source.split('.').next().unwrap_or(source).to_owned();
            let entry = provider_groups
                .entry(provider)
                .or_insert_with(|| (0, 0, false, Vec::new()));
            entry.0 += 1;
            if !truncated {
                entry.1 += 1;
            }
            if hit {
                entry.2 = true;
            }
            entry.3.push(key.clone());
        }
    }

    let mut unreferenced_intact_plugins = 0usize;
    for (provider, (tot, intact, hit, _keys)) in &provider_groups {
        let label = format!("plugin:{provider} ({intact}/{tot} intact)");
        if *hit {
            referenced.push(label);
        } else {
            unreferenced.push(label);
            if *intact > 0 {
                unreferenced_intact_plugins += *intact;
            }
        }
    }

    let total_items = referenced.len() + unreferenced.len();
    let coverage_ratio = ratio(referenced.len(), total_items);

    // Tool operations inspection from trace
    let reqs = trace
        .and_then(|t| t.get("trace"))
        .and_then(|tr| tr.get("requests"))
        .and_then(V::as_array);
    let mut operations: Vec<String> = Vec::new();
    let mut tools: Vec<String> = Vec::new();
    let mut b_inference_ms = 0u64;
    let mut b_requests = 0usize;
    let mut used_warehouse = false;
    let mut used_history = false;
    let mut helper_ask_count = 0usize;
    let mut used_help_flag = false;

    if let Some(req_arr) = reqs {
        b_requests = req_arr.len();
        for r in req_arr {
            b_inference_ms += u64_at(r, "latency_ms");
            if let Some(tool_arr) = r.get("tools").and_then(V::as_array) {
                for t in tool_arr {
                    let tname = str_at(t, "tool");
                    if !tname.is_empty() && !tools.contains(&tname.to_owned()) {
                        tools.push(tname.to_owned());
                    }
                    if let Some(ops) = t.get("operations").and_then(V::as_array) {
                        for op in ops {
                            if let Some(s) = op.as_str() {
                                let low = s.to_ascii_lowercase();
                                if low == "warehouse" {
                                    used_warehouse = true;
                                }
                                if low == "history" {
                                    used_history = true;
                                }
                                if low == "ask" {
                                    helper_ask_count += 1;
                                }
                                if low == "--help" || low == "-h" {
                                    used_help_flag = true;
                                }
                                if !operations.contains(&s.to_owned()) {
                                    operations.push(s.to_owned());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let model_verdict = str_at(card, "model_verdict");
    let effective_verdict = if model_verdict.is_empty() {
        str_at(card, "verdict")
    } else {
        model_verdict
    };
    let mut lazy_reasons = Vec::new();
    if effective_verdict == "INSUFFICIENT_EVIDENCE" {
        if wh_rows > 0 && !used_warehouse {
            lazy_reasons.push(format!(
                "warehouse has {wh_rows} matching observations but B never queried warehouse"
            ));
        }
        if plugins_intact > 0 && unreferenced_intact_plugins > 0 {
            let names: Vec<String> = provider_groups
                .iter()
                .filter(|(_, (_, intact, hit, _))| *intact > 0 && !*hit)
                .map(|(p, (_, intact, _, _))| format!("{p} ({intact} intact)"))
                .collect();
            lazy_reasons.push(format!(
                "intact staged plugins not referenced: {}",
                names.join(", ")
            ));
        }
    }
    let lazy_abstention = !lazy_reasons.is_empty();

    json!({
        "instruments": instruments_detail,
        "plugins": plugins_detail,
        "plugins_total": plugins_total,
        "plugins_intact": plugins_intact,
        "plugins_truncated": plugins_truncated,
        "referenced_items": referenced,
        "unreferenced_items": unreferenced,
        "unreferenced_intact_plugins": unreferenced_intact_plugins,
        "coverage_ratio": round4(coverage_ratio),
        "b_requests": b_requests,
        "b_inference_s": round1(b_inference_ms as f64 / 1000.0),
        "tools": tools,
        "operations": operations,
        "used_warehouse": used_warehouse,
        "used_history": used_history,
        "helper_ask_count": helper_ask_count,
        "used_help_flag": used_help_flag,
        "lazy_abstention": lazy_abstention,
        "lazy_abstention_reasons": lazy_reasons,
    })
}

fn build_price_waterfall(run: &RunEntry) -> V {
    let e = run.raw.get("event_moves").unwrap_or(&V::Null);
    let nc = e.get("news_coverage").unwrap_or(&V::Null);
    let tg = e.get("trade_gaps").unwrap_or(&V::Null);
    let poly = u64_at(e, "polymarket");
    let kalshi = u64_at(e, "kalshi");
    let compared = u64_at(e, "compared");
    let moves = u64_at(e, "price_moves");
    let thin = u64_at(e, "thin");
    let depth_unavail = u64_at(e, "depth_unavailable");
    let unverified = u64_at(e, "unverified_trades");
    let triggered = u64_at(e, "triggered");
    let sent = u64_at(e, "sent");
    let partial = e
        .get("partial_prices")
        .and_then(V::as_bool)
        .unwrap_or(false);
    let duration_s = match (
        stamp_secs(run.captured.as_deref()),
        stamp_secs(run.time.as_deref()),
    ) {
        (Some(a), Some(b)) if b >= a => Some(b - a),
        _ => None,
    };

    let delivery: Vec<String> = e
        .get("delivery")
        .and_then(V::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(V::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let s2_reason = format!("{moves} / {compared} contracts cleared price-move threshold");
    let filtered = moves.saturating_sub(triggered);
    let s3_reason = format!(
        "{filtered} / {moves} moves filtered (thin={thin}, depth_unavailable={depth_unavail}, unverified_trades={unverified})"
    );
    let s5_reason = if sent > 0 {
        format!(
            "{triggered} qualified, {sent} delivered ({})",
            delivery.join(", ")
        )
    } else if triggered > 0 {
        format!("{triggered} qualified, 0 delivered (suppressed or deduplicated)")
    } else {
        "0 qualified moves — no alert dispatched".to_owned()
    };

    json!({
        "kind": "price_monitor",
        "snapshot_id": run.snapshot_id,
        "captured_utc": run.captured,
        "completed_utc": run.time,
        "duration_s": duration_s,
        "status": run.status,
        "verdict": run.verdict,
        "stages": {
            "stage1_collection": {
                "name": "Collection (OpenShell A)",
                "polymarket": poly,
                "kalshi": kalshi,
                "partial_prices": partial,
                "feed_errors": run.feed_errors,
                "news_items": u64_at(nc, "items"),
                "news_topics": u64_at(nc, "topics"),
                "news_missing": u64_at(nc, "missing"),
                "news_request_errors": u64_at(nc, "request_errors"),
                "decision_reason": format!(
                    "Collected {poly} Polymarket + {kalshi} Kalshi markets, {} news items ({} feed errors, partial={partial})",
                    u64_at(nc, "items"),
                    run.feed_errors
                ),
            },
            "stage2_price_gate": {
                "name": "Price-Move Gate (Host Deterministic)",
                "compared": compared,
                "price_moves": moves,
                "decision_reason": s2_reason,
            },
            "stage3_liquidity_check": {
                "name": "Liquidity & Trade Verification (Host + Depth Sandbox)",
                "thin": thin,
                "depth_unavailable": depth_unavail,
                "unverified_trades": unverified,
                "trade_gaps": {
                    "missing_history": u64_at(tg, "missing_history"),
                    "stale": u64_at(tg, "stale"),
                    "price_mismatch": u64_at(tg, "price_mismatch"),
                },
                "decision_reason": s3_reason,
            },
            "stage4_research_swarm": {
                "name": "Research & Swarm (OpenShell B / Auto-Swarm)",
                "skipped": true,
                "decision_reason": "Deterministic price monitor — no LLM research or swarm invoked",
            },
            "stage5_final_decision": {
                "name": "Delivery & Final Verdict (Host)",
                "triggered": triggered,
                "sent": sent,
                "delivery": delivery,
                "status": run.status,
                "verdict": run.verdict,
                "duration_s": duration_s,
                "decision_reason": s5_reason,
            },
        }
    })
}

fn diff_secs(a: Option<&V>, b: Option<&V>) -> Option<f64> {
    let ta = stamp_dt(a)?;
    let tb = stamp_dt(b)?;
    let ms = (tb - ta).num_milliseconds();
    if ms >= 0 {
        Some(round1(ms as f64 / 1000.0))
    } else {
        None
    }
}

fn build_llm_waterfall(card: &V, trace: Option<&V>, wh_rows: u64, redundant_replan: bool) -> V {
    let card_id = str_at(card, "card_id");
    let snap_id = str_at(card, "snapshot_id");
    let observed_v = card.get("observed_utc");
    let created_v = card.get("created_utc");
    let first_seen_v = card.get("first_seen_utc");
    let ver = card.get("verification").unwrap_or(&V::Null);
    let planner = ver.get("planner").unwrap_or(&V::Null);
    let rules = ver.get("rules").unwrap_or(&V::Null);
    let agents = ver
        .get("agents")
        .and_then(V::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let auth = card.get("authoritative_numbers").unwrap_or(&V::Null);
    let alpha = card.get("alpha_metrics").unwrap_or(&V::Null);
    let tr = trace.and_then(|t| t.get("trace")).unwrap_or(&V::Null);
    let triage = tr.get("triage").unwrap_or(&V::Null);
    let snap = trace.and_then(|t| t.get("snapshot")).unwrap_or(&V::Null);

    let util = analyze_card_utilization(card, trace, wh_rows);
    let plugins_total = u64_at(&util, "plugins_total") as usize;
    let plugins_intact = u64_at(&util, "plugins_intact") as usize;
    let plugins_truncated = u64_at(&util, "plugins_truncated") as usize;
    let feed_errors_count = snap
        .get("feed_errors")
        .and_then(V::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let cached_headlines = u64_at(snap, "cached_headlines");

    // Stage 2 triage/gate
    let top_mover = auth.get("top_mover").unwrap_or(&V::Null);
    let top_sym = str_at(top_mover, "symbol");
    let top_chg = f64_at(top_mover, "change_pct");
    let triage_decision = str_at(triage, "decision");
    let triage_backend = str_at(triage, "backend");
    let injection_prob = f64_at(triage, "prompt_injection_prob");
    let fits_portfolio = auth
        .get("fits_portfolio")
        .and_then(V::as_bool)
        .unwrap_or(false);
    let eligibility_reasons: Vec<String> = auth
        .get("reasons")
        .and_then(V::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(V::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    // Stage 3 planner
    let plan_q_count = planner
        .get("questions")
        .and_then(V::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let plan_sha = str_at(planner, "plan_sha256");
    let plan_sha_short = if plan_sha.len() >= 12 {
        &plan_sha[..12]
    } else {
        plan_sha
    };
    let retried_plan = planner
        .get("runtime")
        .and_then(|r| r.get("retried_invalid_plan"))
        .and_then(V::as_bool)
        .unwrap_or(false);
    let queue_plus_planner_s = diff_secs(first_seen_v.or(observed_v), planner.get("frozen_utc"));
    let s3_reason = if plan_q_count == 0 {
        "No verification planner questions recorded (default or bypassed planner)".to_owned()
    } else if redundant_replan {
        format!(
            "Generated {plan_q_count} questions for an UNCHANGED mandate_revision (redundant re-plan cache miss)"
        )
    } else {
        format!("Froze {plan_q_count} verification questions before OpenShell B started")
    };

    // Stage 4 research & swarm
    let b_wall_s = diff_secs(tr.get("scored_utc"), tr.get("returned_utc"));
    let rt = card.get("runtime").unwrap_or(&V::Null);
    let model_verdict = str_at(card, "model_verdict");
    let final_verdict = str_at(card, "verdict");
    let lazy_abstention = util
        .get("lazy_abstention")
        .and_then(V::as_bool)
        .unwrap_or(false);
    let used_warehouse = util
        .get("used_warehouse")
        .and_then(V::as_bool)
        .unwrap_or(false);
    let helper_asks = u64_at(&util, "helper_ask_count") as usize;

    let s4_reason = if lazy_abstention {
        let reasons: Vec<String> = util["lazy_abstention_reasons"]
            .as_array()
            .map(|a| a.iter().filter_map(V::as_str).map(str::to_owned).collect())
            .unwrap_or_default();
        format!(
            "Returned {model_verdict} without using available evidence: {}",
            reasons.join("; ")
        )
    } else {
        format!(
            "Returned {model_verdict} after {} requests (warehouse={used_warehouse}, helper_asks={helper_asks}, coverage={:.0}%)",
            u64_at(&util, "b_requests"),
            f64_at(&util, "coverage_ratio").unwrap_or(0.0) * 100.0
        )
    };

    // Stage 5 rules + verifiers + host
    let rules_s = diff_secs(tr.get("returned_utc"), rules.get("checked_utc"));
    let mut verifier_rows = Vec::new();
    let mut prev_ts: Option<&V> = rules.get("checked_utc");
    let mut sum_verifier_s = 0.0f64;
    let mut any_verifier_time = false;
    let mut all_supported = !agents.is_empty();
    let mut omitted_count = 0usize;
    let mut restored_count = 0usize;
    let mut missing_input_count = 0usize;

    for (idx, a) in agents.iter().enumerate() {
        let dur = diff_secs(prev_ts, a.get("returned_utc"));
        if let Some(d) = dur {
            sum_verifier_s += d;
            any_verifier_time = true;
        }
        prev_ts = a.get("returned_utc");
        let st = str_at(a, "status");
        if st != "SUPPORTED" {
            all_supported = false;
        }
        let ri = str_at(a.get("runtime").unwrap_or(&V::Null), "review_input");
        match ri {
            "restored" => restored_count += 1,
            "missing" => missing_input_count += 1,
            _ => {}
        }
        let omitted: Vec<String> = a
            .get("omitted")
            .and_then(V::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(V::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if !omitted.is_empty() {
            omitted_count += 1;
        }
        verifier_rows.push(json!({
            "index": idx + 1,
            "sandbox": str_at(a.get("runtime").unwrap_or(&V::Null), "sandbox"),
            "duration_s": dur,
            "question_count": a.get("questions").and_then(V::as_array).map(Vec::len).unwrap_or(0),
            "review_input": if ri.is_empty() { V::Null } else { json!(ri) },
            "evidence": a.get("evidence").cloned().unwrap_or(V::Null),
            "omitted": omitted,
            "status": st,
            "reason": str_at(a, "reason"),
        }));
    }

    let rubber_stamp_warning = lazy_abstention && all_supported;
    let ver_status = str_at(ver, "status");
    let host_action = if !model_verdict.is_empty() && model_verdict == final_verdict {
        "UPHELD"
    } else {
        "OVERRIDDEN"
    };
    let total_wall_s = diff_secs(observed_v, created_v);
    let active_stage_s = match (b_wall_s, rules_s, any_verifier_time) {
        (Some(b), Some(r), true) => Some(round1(b + r + sum_verifier_s)),
        (Some(b), Some(r), false) => Some(round1(b + r)),
        (Some(b), None, true) => Some(round1(b + sum_verifier_s)),
        _ => b_wall_s,
    };

    let s5_reason = if rubber_stamp_warning {
        format!(
            "Host {host_action} {final_verdict} (rules={}, verifiers={ver_status}, {}/{} agents SUPPORTED despite lazy abstention; restored={restored_count}/{})",
            str_at(rules, "status"),
            agents.len(),
            agents.len(),
            agents.len()
        )
    } else {
        format!(
            "Host {host_action} {final_verdict} (rules={}, verifiers={ver_status}, restored={restored_count}/{}, omitted={omitted_count}/{})",
            str_at(rules, "status"),
            agents.len(),
            agents.len()
        )
    };

    let mut stage1_parts = vec![format!(
        "{} instruments, {plugins_intact}/{plugins_total} plugins intact",
        util["instruments"].as_array().map(Vec::len).unwrap_or(0)
    )];
    if plugins_truncated > 0 {
        stage1_parts.push(format!("{plugins_truncated} truncated"));
    }
    stage1_parts.push(format!("{wh_rows} matching warehouse rows"));
    stage1_parts.push(format!("{feed_errors_count} feed errors"));

    json!({
        "kind": "llm_research",
        "card_id": card_id,
        "snapshot_id": snap_id,
        "mandate_revision": str_at(card, "mandate_revision"),
        "observed_utc": observed_v.cloned().unwrap_or(V::Null),
        "created_utc": created_v.cloned().unwrap_or(V::Null),
        "total_wall_s": total_wall_s,
        "active_stage_s": active_stage_s,
        "model_verdict": model_verdict,
        "verdict": final_verdict,
        "verification_status": ver_status,
        "lazy_abstention": lazy_abstention,
        "rubber_stamp_warning": rubber_stamp_warning,
        "redundant_replan": redundant_replan,
        "utilization": util,
        "stages": {
            "stage1_collection": {
                "name": "Collection (OpenShell A)",
                "source_mode": str_at(card, "source_mode"),
                "observed_utc": observed_v.cloned().unwrap_or(V::Null),
                "feed_errors": feed_errors_count,
                "cached_headlines": cached_headlines,
                "plugins_total": plugins_total,
                "plugins_intact": plugins_intact,
                "plugins_truncated": plugins_truncated,
                "warehouse_rows_matching_mandate": wh_rows,
                "instruments": util["instruments"],
                "plugins": util["plugins"],
                "decision_reason": stage1_parts.join(", "),
            },
            "stage2_gate_triage": {
                "name": "Gate & Triage (Host + Decision Model)",
                "triage_backend": triage_backend,
                "triage_decision": triage_decision,
                "prompt_injection_prob": injection_prob.map(round4),
                "top_mover": top_sym,
                "top_mover_change_pct": top_chg,
                "alpha_score": f64_at(alpha, "alpha_score"),
                "expected_edge_bps": f64_at(alpha, "expected_edge_bps"),
                "modeled_cost_bps": f64_at(alpha, "modeled_cost_bps"),
                "edge_to_cost_ratio": f64_at(alpha, "edge_to_cost_ratio"),
                "fits_portfolio": fits_portfolio,
                "eligibility_reasons": eligibility_reasons,
                "decision_reason": format!(
                    "Triage={triage_decision} (inj_p={}) · top mover {top_sym} ({}) · fits_portfolio={fits_portfolio}",
                    injection_prob.map(|p| format!("{p:.4}")).unwrap_or_else(|| "n/a".into()),
                    top_chg.map(|c| format!("{c:+.2}%")).unwrap_or_else(|| "n/a".into()),
                ),
            },
            "stage3_verification_plan": {
                "name": "Verification Plan (OpenShell C Planner)",
                "sandbox": str_at(planner.get("runtime").unwrap_or(&V::Null), "sandbox"),
                "frozen_utc": planner.get("frozen_utc").cloned().unwrap_or(V::Null),
                "queue_plus_planner_s": queue_plus_planner_s,
                "question_count": plan_q_count,
                "plan_sha256_short": plan_sha_short,
                "retried_invalid_plan": retried_plan,
                "redundant_replan": redundant_replan,
                "decision_reason": s3_reason,
            },
            "stage4_research_swarm": {
                "name": "Research & Swarm (OpenShell B + Auto-Swarm)",
                "model": str_at(rt, "model_id"),
                "sandbox": str_at(rt, "sandbox"),
                "b_wall_s": b_wall_s,
                "b_inference_s": util["b_inference_s"],
                "requests": util["b_requests"],
                "tools": util["tools"],
                "operations": util["operations"],
                "used_warehouse": util["used_warehouse"],
                "used_history": util["used_history"],
                "helper_ask_count": util["helper_ask_count"],
                "coverage_ratio": util["coverage_ratio"],
                "referenced_items": util["referenced_items"],
                "unreferenced_items": util["unreferenced_items"],
                "lazy_abstention": lazy_abstention,
                "lazy_abstention_reasons": util["lazy_abstention_reasons"],
                "model_verdict": model_verdict,
                "analyst_summary": str_at(card, "analyst_summary"),
                "strongest_objection": str_at(card, "strongest_objection"),
                "next_check": str_at(card, "next_check"),
                "decision_reason": s4_reason,
            },
            "stage5_final_decision": {
                "name": "Evaluation & Final Decision (OpenShell C + Host)",
                "rules": {
                    "sandbox": str_at(rules, "sandbox"),
                    "status": str_at(rules, "status"),
                    "checked_utc": rules.get("checked_utc").cloned().unwrap_or(V::Null),
                    "duration_s": rules_s,
                    "sandbox_checks_matched": card.get("sandbox_checks_matched").cloned().unwrap_or(V::Null),
                    "validator_flags": card.get("validator_flags").cloned().unwrap_or_else(|| json!([])),
                },
                "verifiers": verifier_rows,
                "restored_inputs": restored_count,
                "missing_inputs": missing_input_count,
                "omitted_evidence_turns": omitted_count,
                "host_action": host_action,
                "model_verdict": model_verdict,
                "final_verdict": final_verdict,
                "verification_status": ver_status,
                "rubber_stamp_warning": rubber_stamp_warning,
                "total_wall_s": total_wall_s,
                "active_stage_s": active_stage_s,
                "decision_reason": s5_reason,
            },
        }
    })
}

fn score_price_monitor(m: &MandateInfo, m_runs: &[&RunEntry], trace_runs: usize) -> V {
    let total = m_runs.len();
    let failed = m_runs
        .iter()
        .filter(|r| is_failed_status(&r.status))
        .count();
    let completed = total.saturating_sub(failed);
    let partial_count = m_runs
        .iter()
        .filter(|r| {
            r.raw
                .get("event_moves")
                .and_then(|e| e.get("partial_prices"))
                .and_then(V::as_bool)
                .unwrap_or(false)
        })
        .count();
    let feed_error_runs = m_runs.iter().filter(|r| r.feed_errors > 0).count();

    let mut total_compared = 0u64;
    let mut total_moves = 0u64;
    let mut total_thin = 0u64;
    let mut total_triggered = 0u64;
    let mut total_sent = 0u64;
    let mut total_news_missing = 0u64;
    let mut total_news_topics = 0u64;
    let mut total_depth_unavail = 0u64;
    let mut total_unverified_trades = 0u64;
    let mut durations: Vec<f64> = Vec::new();
    let sla_budget_s = ((m.interval_seconds as f64) / 2.0).clamp(60.0, 300.0);
    let mut sla_met = 0usize;

    for r in m_runs {
        let e = r.raw.get("event_moves").unwrap_or(&V::Null);
        let nc = e.get("news_coverage").unwrap_or(&V::Null);
        total_compared += u64_at(e, "compared");
        total_moves += u64_at(e, "price_moves");
        total_thin += u64_at(e, "thin");
        total_triggered += u64_at(e, "triggered");
        total_sent += u64_at(e, "sent");
        total_news_missing += u64_at(nc, "missing");
        total_news_topics += u64_at(nc, "topics");
        total_depth_unavail += u64_at(e, "depth_unavailable");
        total_unverified_trades += u64_at(e, "unverified_trades");
        if let (Some(a), Some(b)) = (
            stamp_secs(r.captured.as_deref()),
            stamp_secs(r.time.as_deref()),
        ) && b >= a
        {
            let d = (b - a) as f64;
            durations.push(d);
            if d <= sla_budget_s {
                sla_met += 1;
            }
        }
    }

    let completion_rate = ratio(completed, total);
    let clean_price_rate = ratio(total.saturating_sub(partial_count), total);
    let clean_feed_rate = ratio(total.saturating_sub(feed_error_runs), total);
    let p1 = 100.0 * (0.50 * completion_rate + 0.30 * clean_price_rate + 0.20 * clean_feed_rate);

    let news_ok_rate = if total_news_topics == 0 {
        1.0
    } else {
        1.0 - (total_news_missing as f64 / total_news_topics as f64).min(1.0)
    };
    let depth_ok_rate = if total_moves == 0 {
        1.0
    } else {
        1.0 - (total_depth_unavail as f64 / total_moves as f64).min(1.0)
    };
    let trade_ok_rate = if total_moves == 0 {
        1.0
    } else {
        1.0 - (total_unverified_trades as f64 / total_moves as f64).min(1.0)
    };
    let p2 = 100.0 * (0.40 * news_ok_rate + 0.35 * depth_ok_rate + 0.25 * trade_ok_rate);

    let sla_rate = ratio(sla_met, durations.len());
    let mean_dur_s = mean(&durations);
    let p4 = 100.0 * sla_rate;

    let composite = (p1 + p2 + p4) / 3.0;

    // Sort newest first for waterfall
    let mut sorted_runs: Vec<&RunEntry> = m_runs.iter().copied().collect();
    sorted_runs.sort_by(|a, b| b.sort_ts.cmp(&a.sort_ts));
    let waterfalls: Vec<V> = sorted_runs
        .iter()
        .take(trace_runs)
        .map(|r| build_price_waterfall(r))
        .collect();

    let non_card_runs: Vec<V> = sorted_runs
        .iter()
        .filter(|r| is_failed_status(&r.status))
        .take(10)
        .map(|r| {
            json!({
                "time": r.time.as_deref().or(r.captured.as_deref()),
                "status": r.status,
                "verdict": r.verdict,
                "feed_errors": r.feed_errors,
                "reason": str_at(&r.raw, "category"),
            })
        })
        .collect();

    json!({
        "id": m.id,
        "name": m.name,
        "kind": "price_monitor",
        "interval_seconds": m.interval_seconds,
        "run_counts": {
            "total": total,
            "completed": completed,
            "failed": failed,
            "cards": 0,
            "provider_only": 0,
            "thermal_aborts": 0,
            "compared_total": total_compared,
            "price_moves_total": total_moves,
            "thin_filtered_total": total_thin,
            "triggered_total": total_triggered,
            "sent_total": total_sent,
        },
        "pillars": {
            "p1_reliability": {
                "score": round1(p1),
                "formula": "100 * (0.50*completion + 0.30*clean_prices + 0.20*clean_feeds)",
                "gold_offline_f1": V::Null,
                "metrics": {
                    "completion_rate": { "value": round4(completion_rate), "num": completed, "den": total },
                    "clean_price_rate": { "value": round4(clean_price_rate), "num": total.saturating_sub(partial_count), "den": total },
                    "clean_feed_rate": { "value": round4(clean_feed_rate), "num": total.saturating_sub(feed_error_runs), "den": total },
                }
            },
            "p2_data_utilization": {
                "score": round1(p2),
                "formula": "100 * (0.40*news_ok + 0.35*depth_ok + 0.25*trade_ok)",
                "metrics": {
                    "news_ok_rate": { "value": round4(news_ok_rate), "missing": total_news_missing, "topics": total_news_topics },
                    "depth_ok_rate": { "value": round4(depth_ok_rate), "unavailable": total_depth_unavail, "moves": total_moves },
                    "trade_ok_rate": { "value": round4(trade_ok_rate), "unverified": total_unverified_trades, "moves": total_moves },
                }
            },
            "p3_swarm": {
                "score": V::Null,
                "note": "N/A — deterministic price monitor (no LLM research or verifier swarm)"
            },
            "p4_efficiency": {
                "score": round1(p4),
                "formula": "100 * sla_attainment_rate",
                "metrics": {
                    "sla_budget_s": sla_budget_s,
                    "sla_attainment_rate": { "value": round4(sla_rate), "num": sla_met, "den": durations.len() },
                    "mean_duration_s": mean_dur_s.map(round1),
                }
            }
        },
        "composite_score": round1(composite),
        "composite_formula": "(P1 + P2 + P4) / 3  [P3 N/A for deterministic monitor]",
        "decision_waterfalls": waterfalls,
        "non_card_runs": non_card_runs,
    })
}

#[allow(clippy::too_many_arguments)]
fn score_llm_mandate(
    m: &MandateInfo,
    m_runs: &[&RunEntry],
    cards: &HashMap<String, V>,
    traces: &HashMap<String, V>,
    wh: &WarehouseInventory,
    auto_swarm: Option<&V>,
    now: DateTime<Utc>,
    window_hours: u64,
    scale_target: u32,
    trace_runs: usize,
) -> V {
    let wh_rows = matching_warehouse_rows(m, wh);
    let (swarm_fresh, swarm_note) = auto_swarm_is_fresh(auto_swarm, now, window_hours);

    let total = m_runs.len();
    let failed = m_runs
        .iter()
        .filter(|r| is_failed_status(&r.status))
        .count();
    let thermal_aborts = m_runs
        .iter()
        .filter(|r| is_thermal_status(&r.status))
        .count();
    let provider_only = m_runs
        .iter()
        .filter(|r| r.card_id.is_none() && r.verdict.is_none() && !is_failed_status(&r.status))
        .count();

    // Gather unique cards belonging to this mandate in chronological order (oldest first for replan detection)
    let mut card_ids: Vec<String> = Vec::new();
    let mut seen_cards: BTreeSet<String> = BTreeSet::new();
    let mut sorted_runs: Vec<&RunEntry> = m_runs.iter().copied().collect();
    sorted_runs.sort_by(|a, b| a.sort_ts.cmp(&b.sort_ts));
    for r in &sorted_runs {
        if let Some(cid) = &r.card_id
            && cards.contains_key(cid)
            && seen_cards.insert(cid.clone())
        {
            card_ids.push(cid.clone());
        }
    }

    let mut seen_revisions: BTreeSet<String> = BTreeSet::new();
    let mut built_waterfalls: Vec<V> = Vec::new();

    let mut ver_pass = 0usize;
    let mut lazy_count = 0usize;
    let mut actionable_count = 0usize;
    let mut review_count = 0usize;
    let mut reject_count = 0usize;
    let mut insufficient_count = 0usize;
    let mut plugins_total_sum = 0usize;
    let mut plugins_intact_sum = 0usize;
    let mut coverage_vals: Vec<f64> = Vec::new();
    let mut wh_used_count = 0usize;
    let mut wh_eligible_count = 0usize;
    let mut verifier_turns_total = 0usize;
    let mut verifier_turns_no_omit = 0usize;
    let mut verifier_turns_complete = 0usize;
    let mut verifier_turns_restored = 0usize;
    let mut multi_verifier_cards = 0usize;
    let mut helper_or_loop_cards = 0usize;
    let mut rubber_stamped_cards = 0usize;
    let mut complete_traces = 0usize;
    let mut follow_ups = 0usize;
    let mut frozen_plans = 0usize;
    let mut valid_reviews = 0usize;
    let mut contradictions = 0usize;
    let mut planned_cards = 0usize;
    let mut redundant_replans = 0usize;
    let mut wall_times: Vec<f64> = Vec::new();
    let mut active_times: Vec<f64> = Vec::new();
    let mut b_wall_times: Vec<f64> = Vec::new();
    let mut verifier_total_times: Vec<f64> = Vec::new();
    let mut rules_times: Vec<f64> = Vec::new();
    let sla_budget_s = ((m.interval_seconds as f64) / 6.0).clamp(120.0, 600.0);
    let mut sla_met = 0usize;

    for cid in &card_ids {
        let card = &cards[cid];
        let trace = traces.get(cid);
        let workflow = super::autonomy::workflow(card, trace.unwrap_or(&V::Null));
        complete_traces += usize::from(workflow["trace_complete"] == true);
        follow_ups += usize::from(workflow["followed_up"] == true);
        frozen_plans += usize::from(workflow["planned"] == true);
        valid_reviews += usize::from(workflow["valid_reviews"] == true);
        contradictions += usize::from(workflow["independent_action"] == "CATCH");
        let rev = str_at(card, "mandate_revision").to_owned();
        let has_plan = card
            .get("verification")
            .and_then(|v| v.get("planner"))
            .and_then(|p| p.get("questions"))
            .and_then(V::as_array)
            .is_some_and(|a| !a.is_empty());
        let is_redundant = if has_plan && !rev.is_empty() {
            planned_cards += 1;
            if !seen_revisions.insert(rev) {
                redundant_replans += 1;
                true
            } else {
                false
            }
        } else {
            false
        };

        let wf = build_llm_waterfall(card, trace, wh_rows, is_redundant);
        let u = &wf["utilization"];
        let s5 = &wf["stages"]["stage5_final_decision"];

        if wf["verification_status"] == "PASS" {
            ver_pass += 1;
        }
        if wf["lazy_abstention"].as_bool() == Some(true) {
            lazy_count += 1;
        }
        if wf["rubber_stamp_warning"].as_bool() == Some(true) {
            rubber_stamped_cards += 1;
        }
        match str_at(&wf, "verdict") {
            "REVIEW" => {
                review_count += 1;
                actionable_count += 1;
            }
            "REJECT" => {
                reject_count += 1;
                actionable_count += 1;
            }
            "INSUFFICIENT_EVIDENCE" => {
                insufficient_count += 1;
            }
            _ => {}
        }

        plugins_total_sum += u64_at(u, "plugins_total") as usize;
        plugins_intact_sum += u64_at(u, "plugins_intact") as usize;
        if let Some(cov) = f64_at(u, "coverage_ratio") {
            coverage_vals.push(cov);
        }
        if wh_rows > 0 {
            wh_eligible_count += 1;
            if u["used_warehouse"].as_bool() == Some(true)
                || u["used_history"].as_bool() == Some(true)
            {
                wh_used_count += 1;
            }
        }
        let helper_asks = u64_at(u, "helper_ask_count") as usize;
        let b_reqs = u64_at(u, "b_requests") as usize;
        let help_flag = u["used_help_flag"].as_bool().unwrap_or(false);
        if helper_asks > 0 || (b_reqs >= 4 && !help_flag) {
            helper_or_loop_cards += 1;
        }

        if let Some(vs) = s5.get("verifiers").and_then(V::as_array) {
            if vs.len() >= 2 {
                multi_verifier_cards += 1;
            }
            let mut vsum = 0.0f64;
            let mut vany = false;
            for v in vs {
                verifier_turns_total += 1;
                if v.get("omitted")
                    .and_then(V::as_array)
                    .is_some_and(Vec::is_empty)
                {
                    verifier_turns_no_omit += 1;
                }
                match v.get("review_input").and_then(V::as_str) {
                    Some("complete") => verifier_turns_complete += 1,
                    Some("restored") => verifier_turns_restored += 1,
                    _ => {}
                }
                if let Some(d) = f64_at(v, "duration_s") {
                    vsum += d;
                    vany = true;
                }
            }
            if vany {
                verifier_total_times.push(vsum);
            }
        }

        if let Some(d) = f64_at(&wf["stages"]["stage4_research_swarm"], "b_wall_s") {
            b_wall_times.push(d);
        }
        if let Some(d) = f64_at(&s5["rules"], "duration_s") {
            rules_times.push(d);
        }
        if let Some(w) = f64_at(&wf, "total_wall_s") {
            wall_times.push(w);
            if w <= sla_budget_s {
                sla_met += 1;
            }
        }
        if let Some(a) = f64_at(&wf, "active_stage_s") {
            active_times.push(a);
        }

        built_waterfalls.push(wf);
    }

    // Reverse so newest run appears first
    built_waterfalls.reverse();
    let card_runs = card_ids.len();

    // Pillar 1: Decision Reliability & Accuracy Proxy
    // Exclude legacy provider-only runs from LLM reliability so they cannot inflate completion rate.
    let llm_runs = total.saturating_sub(provider_only);
    let completion_den = if llm_runs > 0 { llm_runs } else { total };
    let completed_runs = completion_den.saturating_sub(failed);
    let completion_rate = ratio(completed_runs, completion_den);
    let ver_pass_rate = if card_runs == 0 {
        0.0
    } else {
        ver_pass as f64 / card_runs as f64
    };
    let lazy_free_rate = if card_runs == 0 {
        0.0
    } else {
        1.0 - (lazy_count as f64 / card_runs as f64)
    };
    let actionable_rate = if card_runs == 0 {
        0.0
    } else {
        actionable_count as f64 / card_runs as f64
    };
    let p1 = 100.0
        * (0.30 * completion_rate
            + 0.30 * ver_pass_rate
            + 0.25 * lazy_free_rate
            + 0.15 * actionable_rate);

    // Pillar 2: Data Utilization Effectiveness
    let payload_integrity = ratio(plugins_intact_sum, plugins_total_sum);
    let evidence_coverage = mean(&coverage_vals).unwrap_or(0.0);
    let wh_usage_rate = if wh_eligible_count == 0 {
        1.0
    } else {
        wh_used_count as f64 / wh_eligible_count as f64
    };
    let verifier_parity = ratio(verifier_turns_no_omit, verifier_turns_total);
    let p2 = 100.0
        * (0.30 * payload_integrity
            + 0.30 * evidence_coverage
            + 0.25 * wh_usage_rate
            + 0.15 * verifier_parity);

    // Pillar 3: Agent Swarm Utilization (Research + Evaluation)
    let helper_rate = if card_runs == 0 {
        0.0
    } else {
        helper_or_loop_cards as f64 / card_runs as f64
    };
    let research_swarm = 0.60 * helper_rate + 0.40 * if swarm_fresh { 1.0 } else { 0.0 };

    let multi_ver_rate = if card_runs == 0 {
        0.0
    } else {
        multi_verifier_cards as f64 / card_runs as f64
    };
    let clean_read_rate = if verifier_turns_total == 0 {
        0.0
    } else {
        verifier_turns_complete as f64 / verifier_turns_total as f64
    };
    let non_rubber_rate = if card_runs == 0 {
        0.0
    } else {
        1.0 - (rubber_stamped_cards as f64 / card_runs as f64)
    };
    let eval_swarm = 0.35 * multi_ver_rate + 0.35 * clean_read_rate + 0.30 * non_rubber_rate;
    let p3 = 100.0 * (0.50 * research_swarm + 0.50 * eval_swarm);

    // Pillar 4: Implementation Efficiency & Scale Readiness
    let sla_rate = if wall_times.is_empty() {
        0.0
    } else {
        sla_met as f64 / wall_times.len() as f64
    };
    let thermal_ok_rate = if total == 0 {
        1.0
    } else {
        1.0 - (thermal_aborts as f64 / total as f64)
    };
    let plan_reuse_rate = if planned_cards == 0 {
        1.0
    } else {
        1.0 - (redundant_replans as f64 / planned_cards as f64)
    };
    let mean_wall_s = mean(&wall_times);
    let mean_active_s = mean(&active_times);
    let mean_b_s = mean(&b_wall_times);
    let mean_rules_s = mean(&rules_times);
    let mean_ver_s = mean(&verifier_total_times);
    // Estimate per-mandate active time including planner (55s conservative planner estimate when not directly isolated from queue wait)
    let est_planner_s = if planned_cards > 0 { 55.0 } else { 0.0 };
    let est_mandate_s = mean_active_s.map(|a| a + est_planner_s);
    let mean_queue_wait_s = match (mean_wall_s, mean_active_s) {
        (Some(w), Some(a)) => Some((w - a - est_planner_s).max(0.0)),
        _ => None,
    };
    let max_per_hour = est_mandate_s
        .filter(|x| *x > 0.0)
        .map(|x| (3600.0 / x).floor() as u32)
        .unwrap_or(0);
    let scale_ratio = (max_per_hour as f64 / scale_target.max(1) as f64).min(1.0);
    let p4 = 100.0
        * (0.35 * sla_rate + 0.25 * thermal_ok_rate + 0.20 * plan_reuse_rate + 0.20 * scale_ratio);

    let composite = 0.30 * p1 + 0.25 * p2 + 0.25 * p3 + 0.20 * p4;

    // Non-card / failed / aborted runs newest first
    let mut desc_runs = sorted_runs;
    desc_runs.reverse();
    let non_card_runs: Vec<V> = desc_runs
        .iter()
        .filter(|r| r.card_id.is_none() || is_failed_status(&r.status))
        .take(15)
        .map(|r| {
            let mut detail = str_at(&r.raw, "category").to_owned();
            if detail.is_empty()
                && let Some(pc) = r.raw.get("provider_check")
            {
                detail = format!(
                    "received {}/{} provider items",
                    u64_at(pc, "received"),
                    u64_at(pc, "requested")
                );
            }
            if detail.is_empty() && r.card_id.is_none() && r.verdict.is_none() {
                detail = "provider-only / no analyst card".to_owned();
            }
            json!({
                "time": r.time.as_deref().or(r.captured.as_deref()),
                "status": r.status,
                "verdict": r.verdict,
                "card_id": r.card_id,
                "feed_errors": r.feed_errors,
                "detail": detail,
            })
        })
        .collect();

    json!({
        "id": m.id,
        "name": m.name,
        "kind": "llm_research",
        "interval_seconds": m.interval_seconds,
        "warehouse_matching_rows": wh_rows,
        "workflow": {
            "cards": card_ids.len(),
            "complete_traces": complete_traces,
            "research_follow_up": follow_ups,
            "verification_plan": frozen_plans,
            "valid_reviews": valid_reviews,
            "contradictions": contradictions,
        },
        "run_counts": {
            "total": total,
            "llm_runs": llm_runs,
            "completed": completed_runs,
            "failed": failed,
            "cards": card_runs,
            "provider_only": provider_only,
            "thermal_aborts": thermal_aborts,
            "review": review_count,
            "reject": reject_count,
            "insufficient_evidence": insufficient_count,
            "lazy_abstentions": lazy_count,
            "rubber_stamped": rubber_stamped_cards,
        },
        "pillars": {
            "p1_reliability": {
                "score": round1(p1),
                "formula": "100 * (0.30*completion + 0.30*ver_pass + 0.25*lazy_free + 0.15*actionable)",
                "gold_offline_f1": V::Null,
                "metrics": {
                    "run_completion_rate": { "value": round4(completion_rate), "num": completed_runs, "den": completion_den },
                    "verification_pass_rate": { "value": round4(ver_pass_rate), "num": ver_pass, "den": card_runs },
                    "lazy_abstention_free_rate": { "value": round4(lazy_free_rate), "num": card_runs.saturating_sub(lazy_count), "den": card_runs },
                    "actionable_resolution_rate": { "value": round4(actionable_rate), "num": actionable_count, "den": card_runs },
                }
            },
            "p2_data_utilization": {
                "score": round1(p2),
                "formula": "100 * (0.30*payload_integrity + 0.30*evidence_coverage + 0.25*warehouse_use + 0.15*verifier_parity)",
                "metrics": {
                    "payload_integrity_rate": { "value": round4(payload_integrity), "num": plugins_intact_sum, "den": plugins_total_sum },
                    "evidence_coverage_rate": { "value": round4(evidence_coverage), "cards": coverage_vals.len() },
                    "warehouse_usage_rate": { "value": round4(wh_usage_rate), "num": wh_used_count, "den": wh_eligible_count },
                    "verifier_evidence_parity": { "value": round4(verifier_parity), "num": verifier_turns_no_omit, "den": verifier_turns_total },
                }
            },
            "p3_swarm": {
                "score": round1(p3),
                "formula": "100 * (0.50*(0.60*helper_or_loop + 0.40*auto_swarm_fresh) + 0.50*(0.35*multi_ver + 0.35*clean_read + 0.30*non_rubber))",
                "metrics": {
                    "research_swarm_score": round1(research_swarm * 100.0),
                    "eval_swarm_score": round1(eval_swarm * 100.0),
                    "helper_or_loop_rate": { "value": round4(helper_rate), "num": helper_or_loop_cards, "den": card_runs },
                    "auto_swarm_fresh": { "value": swarm_fresh, "note": swarm_note },
                    "multi_verifier_rate": { "value": round4(multi_ver_rate), "num": multi_verifier_cards, "den": card_runs },
                    "clean_challenge_read_rate": { "value": round4(clean_read_rate), "num": verifier_turns_complete, "den": verifier_turns_total, "restored": verifier_turns_restored },
                    "non_rubber_stamp_rate": { "value": round4(non_rubber_rate), "num": card_runs.saturating_sub(rubber_stamped_cards), "den": card_runs },
                }
            },
            "p4_efficiency": {
                "score": round1(p4),
                "formula": "100 * (0.35*sla + 0.25*thermal_ok + 0.20*plan_reuse + 0.20*scale_ratio)",
                "metrics": {
                    "sla_budget_s": sla_budget_s,
                    "sla_attainment_rate": { "value": round4(sla_rate), "num": sla_met, "den": wall_times.len() },
                    "thermal_stability_rate": { "value": round4(thermal_ok_rate), "num": total.saturating_sub(thermal_aborts), "den": total },
                    "plan_reuse_rate": { "value": round4(plan_reuse_rate), "num": planned_cards.saturating_sub(redundant_replans), "den": planned_cards },
                    "mean_wall_s": mean_wall_s.map(round1),
                    "mean_active_s": mean_active_s.map(round1),
                    "mean_queue_wait_s": mean_queue_wait_s.map(round1),
                    "mean_b_s": mean_b_s.map(round1),
                    "mean_rules_s": mean_rules_s.map(round1),
                    "mean_verifiers_s": mean_ver_s.map(round1),
                    "est_planner_s": est_planner_s,
                    "estimated_total_mandate_s": est_mandate_s.map(round1),
                    "max_sustainable_per_hour": max_per_hour,
                    "scale_readiness_ratio": round4(scale_ratio),
                }
            }
        },
        "composite_score": round1(composite),
        "composite_formula": "0.30*P1 + 0.25*P2 + 0.25*P3 + 0.20*P4",
        "decision_waterfalls": built_waterfalls.into_iter().take(trace_runs).collect::<Vec<_>>(),
        "non_card_runs": non_card_runs,
    })
}

fn build_bottlenecks(
    mandates: &[V],
    auto_swarm: Option<&V>,
    now: DateTime<Utc>,
    window_hours: u64,
) -> Vec<V> {
    let llm: Vec<&V> = mandates
        .iter()
        .filter(|m| m["kind"] == "llm_research")
        .collect();
    if llm.is_empty() {
        return Vec::new();
    }
    let mut items: Vec<(f64, V)> = Vec::new();

    let helper_num: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p3_swarm"]["metrics"]["helper_or_loop_rate"],
                "num",
            )
        })
        .sum();
    let helper_den: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p3_swarm"]["metrics"]["helper_or_loop_rate"],
                "den",
            )
        })
        .sum();
    let (swarm_fresh, swarm_note) = auto_swarm_is_fresh(auto_swarm, now, window_hours);
    if helper_den > 0 && (helper_num < helper_den || !swarm_fresh) {
        let lost = 0.25
            * 50.0
            * (0.60 * (1.0 - ratio(helper_num as usize, helper_den as usize))
                + 0.40 * if swarm_fresh { 0.0 } else { 1.0 });
        items.push((
            lost,
            json!({
                "area": "P3 · Research Swarm",
                "composite_points_lost": round1(lost),
                "evidence": format!("helper/deep-loop used on {helper_num}/{helper_den} cards; auto_swarm {swarm_note}"),
                "fix": "Replace 'decide immediately' prompt cap with explicit Investigate->Test->Rival-Critique loop and schedule custom mandates in auto_swarm"
            }),
        ));
    }

    let cr_num: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p3_swarm"]["metrics"]["clean_challenge_read_rate"],
                "num",
            )
        })
        .sum();
    let cr_den: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p3_swarm"]["metrics"]["clean_challenge_read_rate"],
                "den",
            )
        })
        .sum();
    let cr_restored: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p3_swarm"]["metrics"]["clean_challenge_read_rate"],
                "restored",
            )
        })
        .sum();
    if cr_den > 0 && cr_num < cr_den {
        let lost = 0.25 * 50.0 * 0.35 * (1.0 - ratio(cr_num as usize, cr_den as usize));
        items.push((
            lost,
            json!({
                "area": "P3 · Verifier Input Integrity",
                "composite_points_lost": round1(lost),
                "evidence": format!("{cr_restored}/{cr_den} verifier turns required host challenge restoration ({cr_num}/{cr_den} clean reads)"),
                "fix": "Tighten challenge JSON size/format or inline compact canonical summary so C reads complete challenge directly"
            }),
        ));
    }

    let lazy_num: u64 = llm
        .iter()
        .map(|m| u64_at(&m["run_counts"], "lazy_abstentions"))
        .sum();
    let cards_den: u64 = llm.iter().map(|m| u64_at(&m["run_counts"], "cards")).sum();
    let rubber_num: u64 = llm
        .iter()
        .map(|m| u64_at(&m["run_counts"], "rubber_stamped"))
        .sum();
    if cards_den > 0 && lazy_num > 0 {
        let lost = 0.30 * 25.0 * ratio(lazy_num as usize, cards_den as usize)
            + 0.25 * 50.0 * 0.30 * ratio(rubber_num as usize, cards_den as usize);
        items.push((
            lost,
            json!({
                "area": "P1/P3 · Lazy Abstentions & Rubber-Stamping",
                "composite_points_lost": round1(lost),
                "evidence": format!("{lazy_num}/{cards_den} cards abstained with usable data unexamined; {rubber_num}/{cards_den} rubber-stamped SUPPORTED by verifiers"),
                "fix": "Require C to fail INSUFFICIENT_EVIDENCE claims when intact plugins or warehouse history were never inspected"
            }),
        ));
    }

    let pi_num: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p2_data_utilization"]["metrics"]["payload_integrity_rate"],
                "num",
            )
        })
        .sum();
    let pi_den: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p2_data_utilization"]["metrics"]["payload_integrity_rate"],
                "den",
            )
        })
        .sum();
    if pi_den > 0 && pi_num < pi_den {
        let trunc = pi_den - pi_num;
        let lost = 0.25 * 30.0 * (1.0 - ratio(pi_num as usize, pi_den as usize));
        items.push((
            lost,
            json!({
                "area": "P2 · Plugin Payload Truncation",
                "composite_points_lost": round1(lost),
                "evidence": format!("{trunc}/{pi_den} plugin payloads arrived truncated before analysis"),
                "fix": "Persist full plugin readings into warehouse.sqlite3 and pass compact summaries + query tools instead of truncated inline JSON"
            }),
        ));
    }

    let pr_num: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p4_efficiency"]["metrics"]["plan_reuse_rate"],
                "num",
            )
        })
        .sum();
    let pr_den: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p4_efficiency"]["metrics"]["plan_reuse_rate"],
                "den",
            )
        })
        .sum();
    if pr_den > 0 && pr_num < pr_den {
        let replans = pr_den - pr_num;
        let lost = 0.20 * 20.0 * (1.0 - ratio(pr_num as usize, pr_den as usize));
        items.push((
            lost,
            json!({
                "area": "P4 · Redundant Verification Planning",
                "composite_points_lost": round1(lost),
                "evidence": format!("{replans}/{pr_den} verification plans re-ran for an unchanged mandate_revision"),
                "fix": "Cache frozen verification plans keyed by (mandate_revision, planner_prompt_hash)"
            }),
        ));
    }

    let wh_num: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p2_data_utilization"]["metrics"]["warehouse_usage_rate"],
                "num",
            )
        })
        .sum();
    let wh_den: u64 = llm
        .iter()
        .map(|m| {
            u64_at(
                &m["pillars"]["p2_data_utilization"]["metrics"]["warehouse_usage_rate"],
                "den",
            )
        })
        .sum();
    if wh_den > 0 && wh_num < wh_den {
        let lost = 0.25 * 25.0 * (1.0 - ratio(wh_num as usize, wh_den as usize));
        items.push((
            lost,
            json!({
                "area": "P2 · Under-Used PiT Warehouse",
                "composite_points_lost": round1(lost),
                "evidence": format!("warehouse/history queried on {wh_num}/{wh_den} eligible cards despite matching warehouse observations"),
                "fix": "Pre-attach compact warehouse coverage stats per symbol in Stage 1 and require a PiT lookup before claiming no time series exists"
            }),
        ));
    }

    let thermal_sum: u64 = llm
        .iter()
        .map(|m| u64_at(&m["run_counts"], "thermal_aborts"))
        .sum();
    let total_runs: u64 = llm.iter().map(|m| u64_at(&m["run_counts"], "total")).sum();
    if thermal_sum > 0 && total_runs > 0 {
        let lost = 0.20 * 25.0 * ratio(thermal_sum as usize, total_runs as usize);
        items.push((
            lost,
            json!({
                "area": "P4 · Thermal Aborts",
                "composite_points_lost": round1(lost),
                "evidence": format!("{thermal_sum}/{total_runs} runs aborted at application temperature limit"),
                "fix": "Add adaptive cooldown / power-cap pacing and avoid back-to-back cold sandbox + GPU spikes"
            }),
        ));
    }

    items.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    items.into_iter().map(|(_, v)| v).collect()
}

fn build_scale_projection(mandates: &[V], scale_target: u32) -> V {
    let llm: Vec<&V> = mandates
        .iter()
        .filter(|m| m["kind"] == "llm_research")
        .collect();
    let mut est_totals = Vec::new();
    let mut b_vals = Vec::new();
    let mut r_vals = Vec::new();
    let mut v_vals = Vec::new();
    let mut p_vals = Vec::new();
    for m in &llm {
        let em = &m["pillars"]["p4_efficiency"]["metrics"];
        if let Some(x) = f64_at(em, "estimated_total_mandate_s") {
            est_totals.push(x);
        }
        if let Some(x) = f64_at(em, "mean_b_s") {
            b_vals.push(x);
        }
        if let Some(x) = f64_at(em, "mean_rules_s") {
            r_vals.push(x);
        }
        if let Some(x) = f64_at(em, "mean_verifiers_s") {
            v_vals.push(x);
        }
        if let Some(x) = f64_at(em, "est_planner_s") {
            p_vals.push(x);
        }
    }

    let mean_total_s = mean(&est_totals).unwrap_or(0.0);
    let mean_b_s = mean(&b_vals).unwrap_or(0.0);
    let mean_r_s = mean(&r_vals).unwrap_or(0.0);
    let mean_v_s = mean(&v_vals).unwrap_or(0.0);
    let mean_p_s = mean(&p_vals).unwrap_or(0.0);
    let n = scale_target as f64;
    let serial_cycle_min = n * mean_total_s / 60.0;
    let overload_factor = serial_cycle_min / 60.0;

    // Modeled optimizations:
    // 1. Cache verification plan per mandate_revision (planner drops to ~0s steady state)
    let opt1_per_mandate_s = (mean_b_s + mean_r_s + mean_v_s).max(1.0);
    let opt1_cycle_min = n * opt1_per_mandate_s / 60.0;

    // 2. Parallelize 3 verifier turns (3x -> ~1.15x single verifier turn overhead)
    let opt2_per_mandate_s = (mean_b_s + mean_r_s + mean_v_s / 2.6).max(1.0);
    let opt2_cycle_min = n * opt2_per_mandate_s / 60.0;

    // 3. Two-tier triage funnel (only 20% of mandates escalate into heavy LLM loop per hour)
    let opt3_cycle_min = (0.20 * n) * opt2_per_mandate_s / 60.0;

    json!({
        "target_mandates": scale_target,
        "hourly_budget_min": 60.0,
        "current_serial": {
            "mean_planner_s": round1(mean_p_s),
            "mean_b_s": round1(mean_b_s),
            "mean_rules_s": round1(mean_r_s),
            "mean_verifiers_s": round1(mean_v_s),
            "mean_per_mandate_s": round1(mean_total_s),
            "cycle_time_min": round1(serial_cycle_min),
            "overload_vs_60m": round2(overload_factor),
            "max_sustainable_per_hour": if mean_total_s > 0.0 { (3600.0 / mean_total_s).floor() as u32 } else { 0 },
        },
        "modeled_optimizations": {
            "cache_plan_per_revision": {
                "per_mandate_s": round1(opt1_per_mandate_s),
                "cycle_time_min": round1(opt1_cycle_min),
                "max_sustainable_per_hour": (3600.0 / opt1_per_mandate_s).floor() as u32,
            },
            "plus_parallel_verifiers": {
                "per_mandate_s": round1(opt2_per_mandate_s),
                "cycle_time_min": round1(opt2_cycle_min),
                "max_sustainable_per_hour": (3600.0 / opt2_per_mandate_s).floor() as u32,
            },
            "plus_20pct_triage_funnel": {
                "escalated_mandates": (0.20 * n).round() as u32,
                "cycle_time_min": round1(opt3_cycle_min),
                "fits_60m_budget": opt3_cycle_min <= 60.0,
                "headroom_min": round1(60.0 - opt3_cycle_min),
            }
        }
    })
}

pub(super) fn evaluate(input: EvaluateInput<'_>) -> V {
    let mut by_mandate: HashMap<String, Vec<&RunEntry>> = HashMap::new();
    for r in input.runs {
        by_mandate.entry(r.mandate_id.clone()).or_default().push(r);
    }

    let mut mandate_reports = Vec::new();
    for m in input.mandates {
        let m_runs = by_mandate.get(&m.id).map(Vec::as_slice).unwrap_or(&[]);
        let kind = mandate_kind(m, m_runs);
        let rep = if kind == "price_monitor" {
            score_price_monitor(m, m_runs, input.trace_runs)
        } else {
            score_llm_mandate(
                m,
                m_runs,
                input.cards,
                input.traces,
                input.warehouse,
                input.auto_swarm,
                input.generated_utc,
                input.window_hours,
                input.scale_target,
                input.trace_runs,
            )
        };
        mandate_reports.push(rep);
    }

    // Aggregate across LLM research mandates
    let llm: Vec<&V> = mandate_reports
        .iter()
        .filter(|m| m["kind"] == "llm_research")
        .collect();
    let avg = |path: &[&str]| -> Option<f64> {
        let vals: Vec<f64> = llm
            .iter()
            .filter_map(|m| {
                let mut cur = *m;
                for k in path {
                    cur = cur.get(*k)?;
                }
                cur.as_f64()
            })
            .collect();
        mean(&vals).map(round1)
    };
    let llm_p1 = avg(&["pillars", "p1_reliability", "score"]);
    let llm_p2 = avg(&["pillars", "p2_data_utilization", "score"]);
    let llm_p3 = avg(&["pillars", "p3_swarm", "score"]);
    let llm_p4 = avg(&["pillars", "p4_efficiency", "score"]);
    let llm_comp = avg(&["composite_score"]);

    let (swarm_fresh, swarm_note) =
        auto_swarm_is_fresh(input.auto_swarm, input.generated_utc, input.window_hours);
    let bottlenecks = build_bottlenecks(
        &mandate_reports,
        input.auto_swarm,
        input.generated_utc,
        input.window_hours,
    );
    let scale = build_scale_projection(&mandate_reports, input.scale_target);

    json!({
        "schema_version": 1,
        "generated_utc": input.generated_utc.to_rfc3339(),
        "window_hours": input.window_hours,
        "scale_target": input.scale_target,
        "state_root": input.state_root,
        "warehouse_inventory": {
            "present": input.warehouse.present,
            "instruments": input.warehouse.instruments,
            "observations": input.warehouse.observations,
            "documents": input.warehouse.documents,
            "outcomes": input.warehouse.outcomes,
            "coverage_gaps": input.warehouse.coverage_gaps,
        },
        "auto_swarm": {
            "present": input.auto_swarm.is_some(),
            "fresh": swarm_fresh,
            "note": swarm_note,
            "status": input.auto_swarm.map(|s| str_at(s, "status")).unwrap_or("missing"),
            "last_success_utc": input.auto_swarm.and_then(|s| s.get("last_success_utc")).cloned().unwrap_or(V::Null),
            "attempted_block": input.auto_swarm.and_then(|s| s.get("attempted_block")).cloned().unwrap_or(V::Null),
        },
        "summary": {
            "mandates_scored": mandate_reports.len(),
            "llm_mandates": llm.len(),
            "price_monitor_mandates": mandate_reports.len().saturating_sub(llm.len()),
            "llm_composite_score": llm_comp,
            "llm_p1_reliability": llm_p1,
            "llm_p2_data_utilization": llm_p2,
            "llm_p3_swarm": llm_p3,
            "llm_p4_efficiency": llm_p4,
            "top_bottlenecks": bottlenecks,
            "scale_projection": scale,
        },
        "mandates": mandate_reports,
    })
}

pub(super) fn compare(current: &V, baseline: &V) -> V {
    let delta = |a: Option<f64>, b: Option<f64>| -> V {
        match (a, b) {
            (Some(x), Some(y)) => json!(round1(x - y)),
            _ => V::Null,
        }
    };
    let cs = &current["summary"];
    let bs = &baseline["summary"];

    let mut mandate_deltas = Vec::new();
    if let Some(cur_ms) = current["mandates"].as_array() {
        let base_map: HashMap<&str, &V> = baseline["mandates"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m["id"].as_str().map(|id| (id, m)))
                    .collect()
            })
            .unwrap_or_default();
        for cm in cur_ms {
            let id = str_at(cm, "id");
            if let Some(bm) = base_map.get(id) {
                mandate_deltas.push(json!({
                    "id": id,
                    "name": str_at(cm, "name"),
                    "baseline_composite": bm["composite_score"],
                    "current_composite": cm["composite_score"],
                    "delta_composite": delta(f64_at(cm, "composite_score"), f64_at(bm, "composite_score")),
                    "delta_p1": delta(f64_at(&cm["pillars"]["p1_reliability"], "score"), f64_at(&bm["pillars"]["p1_reliability"], "score")),
                    "delta_p2": delta(f64_at(&cm["pillars"]["p2_data_utilization"], "score"), f64_at(&bm["pillars"]["p2_data_utilization"], "score")),
                    "delta_p3": delta(f64_at(&cm["pillars"]["p3_swarm"], "score"), f64_at(&bm["pillars"]["p3_swarm"], "score")),
                    "delta_p4": delta(f64_at(&cm["pillars"]["p4_efficiency"], "score"), f64_at(&bm["pillars"]["p4_efficiency"], "score")),
                }));
            }
        }
    }

    json!({
        "baseline_generated_utc": baseline["generated_utc"],
        "llm_composite": {
            "baseline": bs["llm_composite_score"],
            "current": cs["llm_composite_score"],
            "delta": delta(f64_at(cs, "llm_composite_score"), f64_at(bs, "llm_composite_score")),
        },
        "llm_p1": delta(f64_at(cs, "llm_p1_reliability"), f64_at(bs, "llm_p1_reliability")),
        "llm_p2": delta(f64_at(cs, "llm_p2_data_utilization"), f64_at(bs, "llm_p2_data_utilization")),
        "llm_p3": delta(f64_at(cs, "llm_p3_swarm"), f64_at(bs, "llm_p3_swarm")),
        "llm_p4": delta(f64_at(cs, "llm_p4_efficiency"), f64_at(bs, "llm_p4_efficiency")),
        "mandates": mandate_deltas,
    })
}
