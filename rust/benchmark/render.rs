use serde_json::Value as V;

fn s<'a>(v: &'a V, k: &str) -> &'a str {
    v.get(k).and_then(V::as_str).unwrap_or("")
}

fn fmt_score(v: &V) -> String {
    match v.as_f64() {
        Some(x) => format!("{x:5.1}"),
        None => "  N/A".to_owned(),
    }
}

fn fmt_delta(v: &V) -> String {
    match v.as_f64() {
        Some(x) => format!("{x:+5.1}"),
        None => "  N/A".to_owned(),
    }
}

fn fmt_opt_s(v: &V) -> String {
    match v.as_f64() {
        Some(x) => format!("{x:.1}s"),
        None => "n/a".to_owned(),
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn print_price_waterfall(wf: &V) {
    let st = &wf["stages"];
    println!(
        "  Run {}  captured={}  duration={}  verdict={} ({})",
        s(wf, "snapshot_id"),
        truncate(s(wf, "captured_utc"), 19),
        fmt_opt_s(&wf["duration_s"]),
        s(wf, "verdict"),
        s(wf, "status")
    );
    for key in [
        "stage1_collection",
        "stage2_price_gate",
        "stage3_liquidity_check",
        "stage4_research_swarm",
        "stage5_final_decision",
    ] {
        let stage = &st[key];
        println!(
            "    • {} → {}",
            s(stage, "name"),
            s(stage, "decision_reason")
        );
    }
}

fn print_llm_waterfall(wf: &V) {
    let st = &wf["stages"];
    let mut flags = Vec::new();
    if wf["lazy_abstention"].as_bool() == Some(true) {
        flags.push("LAZY_ABSTENTION");
    }
    if wf["rubber_stamp_warning"].as_bool() == Some(true) {
        flags.push("RUBBER_STAMP");
    }
    if wf["redundant_replan"].as_bool() == Some(true) {
        flags.push("REDUNDANT_REPLAN");
    }
    let flag_str = if flags.is_empty() {
        String::new()
    } else {
        format!("  [{}]", flags.join(", "))
    };
    println!(
        "  Card {}  observed={}  wall={}  active={}  verdict={}{flag_str}",
        s(wf, "card_id"),
        truncate(s(wf, "observed_utc"), 19),
        fmt_opt_s(&wf["total_wall_s"]),
        fmt_opt_s(&wf["active_stage_s"]),
        s(wf, "verdict"),
    );

    let s1 = &st["stage1_collection"];
    println!("    1. {} → {}", s(s1, "name"), s(s1, "decision_reason"));
    let s2 = &st["stage2_gate_triage"];
    println!("    2. {} → {}", s(s2, "name"), s(s2, "decision_reason"));
    let s3 = &st["stage3_verification_plan"];
    println!(
        "    3. {} ({}) → {}",
        s(s3, "name"),
        fmt_opt_s(&s3["queue_plus_planner_s"]),
        s(s3, "decision_reason")
    );
    let s4 = &st["stage4_research_swarm"];
    println!(
        "    4. {} ({} wall / {} llm) → {}",
        s(s4, "name"),
        fmt_opt_s(&s4["b_wall_s"]),
        fmt_opt_s(&s4["b_inference_s"]),
        s(s4, "decision_reason")
    );
    if let Some(ops) = s4["operations"].as_array() {
        let list: Vec<&str> = ops.iter().filter_map(V::as_str).collect();
        println!(
            "       tools={}  warehouse={}  helper_asks={}",
            if list.is_empty() {
                "none".to_owned()
            } else {
                list.join(", ")
            },
            s4["used_warehouse"],
            s4["helper_ask_count"]
        );
    }
    if let Some(unref) = s4["unreferenced_items"].as_array()
        && !unref.is_empty()
    {
        let items: Vec<&str> = unref.iter().filter_map(V::as_str).collect();
        println!("       unreferenced: {}", items.join(", "));
    }
    println!(
        "       summary: {}",
        truncate(s(s4, "analyst_summary"), 140)
    );

    let s5 = &st["stage5_final_decision"];
    println!("    5. {} → {}", s(s5, "name"), s(s5, "decision_reason"));
    if let Some(vs) = s5["verifiers"].as_array() {
        for v in vs {
            let omit = v["omitted"]
                .as_array()
                .map(|a| a.iter().filter_map(V::as_str).collect::<Vec<_>>().join(","))
                .unwrap_or_default();
            println!(
                "       C{} ({}, input={}, ev={}, omit=[{}]) → {} · {}",
                v["index"],
                fmt_opt_s(&v["duration_s"]),
                s(v, "review_input"),
                s(v, "evidence"),
                omit,
                s(v, "status"),
                truncate(s(v, "reason"), 110)
            );
        }
    }
}

pub(super) fn print(report: &V) {
    let wh = &report["warehouse_inventory"];
    let sw = &report["auto_swarm"];
    let sum = &report["summary"];
    let window = report["window_hours"].as_u64().unwrap_or(0);
    let window_label = if window == 0 {
        "all recorded history".to_owned()
    } else {
        format!("last {window}h")
    };

    println!("EdgeForager Mandate Benchmark ({window_label})");
    println!(
        "Generated: {}  |  Target scale: {} mandates/hr  |  State: {}",
        truncate(s(report, "generated_utc"), 19),
        report["scale_target"],
        s(report, "state_root")
    );
    println!(
        "Warehouse: instruments={}  observations={}  documents={}  outcomes={}  gaps={}",
        wh["instruments"], wh["observations"], wh["documents"], wh["outcomes"], wh["coverage_gaps"]
    );
    println!(
        "Auto-Swarm: status={}  fresh={}  ({})",
        s(sw, "status"),
        sw["fresh"],
        s(sw, "note")
    );
    println!();

    // Summary Scorecard Table
    println!(
        "{:<44} {:<10} {:>6} {:>6} {:>6} {:>6} {:>7}",
        "Mandate", "Kind", "P1", "P2", "P3", "P4", "Total"
    );
    println!("{}", "-".repeat(91));
    if let Some(ms) = report["mandates"].as_array() {
        for m in ms {
            let p = &m["pillars"];
            let name = truncate(s(m, "name"), 42);
            let kind = if m["kind"] == "price_monitor" {
                "monitor"
            } else {
                "llm"
            };
            println!(
                "{:<44} {:<10} {:>6} {:>6} {:>6} {:>6} {:>7}",
                name,
                kind,
                fmt_score(&p["p1_reliability"]["score"]),
                fmt_score(&p["p2_data_utilization"]["score"]),
                fmt_score(&p["p3_swarm"]["score"]),
                fmt_score(&p["p4_efficiency"]["score"]),
                fmt_score(&m["composite_score"]),
            );
        }
    }
    println!("{}", "-".repeat(91));
    println!(
        "{:<44} {:<10} {:>6} {:>6} {:>6} {:>6} {:>7}",
        "LLM Mandates Mean",
        "avg",
        fmt_score(&sum["llm_p1_reliability"]),
        fmt_score(&sum["llm_p2_data_utilization"]),
        fmt_score(&sum["llm_p3_swarm"]),
        fmt_score(&sum["llm_p4_efficiency"]),
        fmt_score(&sum["llm_composite_score"]),
    );
    println!();
    println!(
        "Formulas (LLM):    P1=0.30*comp+0.30*ver+0.25*no_lazy+0.15*act | P2=0.30*intact+0.30*cov+0.25*wh+0.15*parity"
    );
    println!(
        "                   P3=0.50*(0.60*helper+0.40*swarm_fresh)+0.50*(0.35*multi+0.35*clean_read+0.30*no_rubber)"
    );
    println!(
        "                   P4=0.35*sla+0.25*thermal+0.20*plan_reuse+0.20*scale | Total=0.30*P1+0.25*P2+0.25*P3+0.20*P4"
    );
    println!(
        "Note: Baseline v0 uses live telemetry proxies (gold_offline_f1=null until ef-bench offline set is run)."
    );
    println!();

    // Detailed per-mandate 5-stage decision waterfall
    println!("=== Stage-by-Stage Decision Waterfalls ===");
    if let Some(ms) = report["mandates"].as_array() {
        for m in ms {
            println!();
            let rc = &m["run_counts"];
            if m["kind"] == "price_monitor" {
                println!(
                    "[MONITOR] {}  (runs={} ok={} fail={}  compared={} moves={} sent={})",
                    s(m, "name"),
                    rc["total"],
                    rc["completed"],
                    rc["failed"],
                    rc["compared_total"],
                    rc["price_moves_total"],
                    rc["sent_total"],
                );
            } else {
                println!(
                    "[LLM] {}  (llm_runs={} ok={} fail={} provider_only={} cards={} thermal={}  REVIEW={} REJECT={} INSUF={} lazy={})",
                    s(m, "name"),
                    rc["llm_runs"],
                    rc["completed"],
                    rc["failed"],
                    rc["provider_only"],
                    rc["cards"],
                    rc["thermal_aborts"],
                    rc["review"],
                    rc["reject"],
                    rc["insufficient_evidence"],
                    rc["lazy_abstentions"],
                );
                let w = &m["workflow"];
                println!(
                    "  Observed across {} cards | B follow-ups on {} of {} complete traces | C plans={} valid review teams={} contradictions={}",
                    w["cards"],
                    w["research_follow_up"],
                    w["complete_traces"],
                    w["verification_plan"],
                    w["valid_reviews"],
                    w["contradictions"]
                );
                let em = &m["pillars"]["p4_efficiency"]["metrics"];
                if em["mean_active_s"].is_number() {
                    println!(
                        "  Timing split: wall={}  active={}  queue_wait={}  (B={}  rules={}  C={})",
                        fmt_opt_s(&em["mean_wall_s"]),
                        fmt_opt_s(&em["mean_active_s"]),
                        fmt_opt_s(&em["mean_queue_wait_s"]),
                        fmt_opt_s(&em["mean_b_s"]),
                        fmt_opt_s(&em["mean_rules_s"]),
                        fmt_opt_s(&em["mean_verifiers_s"]),
                    );
                }
            }
            if let Some(wfs) = m["decision_waterfalls"].as_array() {
                if wfs.is_empty() {
                    println!("  (no completed runs/cards in this window)");
                }
                for wf in wfs {
                    if wf["kind"] == "price_monitor" {
                        print_price_waterfall(wf);
                    } else {
                        print_llm_waterfall(wf);
                    }
                }
            }
            if let Some(nc) = m["non_card_runs"].as_array()
                && !nc.is_empty()
            {
                let failed: Vec<&V> = nc
                    .iter()
                    .filter(|r| s(r, "status") != "Completed")
                    .collect();
                if !failed.is_empty() {
                    println!("  Non-completed runs in window:");
                    for r in failed.iter().take(5) {
                        println!(
                            "    - {}  status={}  verdict={}  {}",
                            truncate(s(r, "time"), 19),
                            s(r, "status"),
                            s(r, "verdict"),
                            s(r, "detail")
                        );
                    }
                }
            }
        }
    }

    // Top Bottlenecks
    if let Some(bns) = sum["top_bottlenecks"].as_array()
        && !bns.is_empty()
    {
        println!();
        println!("=== Top Bottlenecks (ranked by composite point loss) ===");
        for (i, b) in bns.iter().enumerate() {
            println!(
                "  {}. -{:.1} pts  {} — {}",
                i + 1,
                b["composite_points_lost"].as_f64().unwrap_or(0.0),
                s(b, "area"),
                s(b, "evidence"),
            );
            println!("     fix: {}", s(b, "fix"));
        }
    }

    // Scaling projection
    let sc = &sum["scale_projection"];
    let cur = &sc["current_serial"];
    let opt = &sc["modeled_optimizations"];
    println!();
    println!(
        "=== Scaling Projection (target: {} mandates/hr, budget: 60 min) ===",
        sc["target_mandates"]
    );
    println!(
        "  Current serial:           {}s/mandate (plan={}s B={}s rules={}s C={}s) → {} min/cycle ({}x budget, max {}/hr)",
        cur["mean_per_mandate_s"],
        cur["mean_planner_s"],
        cur["mean_b_s"],
        cur["mean_rules_s"],
        cur["mean_verifiers_s"],
        cur["cycle_time_min"],
        cur["overload_vs_60m"],
        cur["max_sustainable_per_hour"],
    );
    println!(
        "  + Cache plan/revision:    {}s/mandate → {} min/cycle (max {}/hr)",
        opt["cache_plan_per_revision"]["per_mandate_s"],
        opt["cache_plan_per_revision"]["cycle_time_min"],
        opt["cache_plan_per_revision"]["max_sustainable_per_hour"],
    );
    println!(
        "  + Parallel verifiers:     {}s/mandate → {} min/cycle (max {}/hr)",
        opt["plus_parallel_verifiers"]["per_mandate_s"],
        opt["plus_parallel_verifiers"]["cycle_time_min"],
        opt["plus_parallel_verifiers"]["max_sustainable_per_hour"],
    );
    println!(
        "  + 20% triage funnel:      {} escalated/hr → {} min/cycle (fits_60m={}, headroom={} min)",
        opt["plus_20pct_triage_funnel"]["escalated_mandates"],
        opt["plus_20pct_triage_funnel"]["cycle_time_min"],
        opt["plus_20pct_triage_funnel"]["fits_60m_budget"],
        opt["plus_20pct_triage_funnel"]["headroom_min"],
    );

    // Optional baseline comparison
    if let Some(cmp) = report.get("comparison") {
        println!();
        println!(
            "=== Comparison vs Baseline ({}) ===",
            truncate(s(cmp, "baseline_generated_utc"), 19)
        );
        println!(
            "  LLM Mean:  Composite {} -> {} ({})  |  ΔP1={} ΔP2={} ΔP3={} ΔP4={}",
            fmt_score(&cmp["llm_composite"]["baseline"]),
            fmt_score(&cmp["llm_composite"]["current"]),
            fmt_delta(&cmp["llm_composite"]["delta"]),
            fmt_delta(&cmp["llm_p1"]),
            fmt_delta(&cmp["llm_p2"]),
            fmt_delta(&cmp["llm_p3"]),
            fmt_delta(&cmp["llm_p4"]),
        );
        if let Some(ms) = cmp["mandates"].as_array() {
            for m in ms {
                println!(
                    "  {:<42} {} -> {} ({})  ΔP1={} ΔP2={} ΔP3={} ΔP4={}",
                    truncate(s(m, "name"), 42),
                    fmt_score(&m["baseline_composite"]),
                    fmt_score(&m["current_composite"]),
                    fmt_delta(&m["delta_composite"]),
                    fmt_delta(&m["delta_p1"]),
                    fmt_delta(&m["delta_p2"]),
                    fmt_delta(&m["delta_p3"]),
                    fmt_delta(&m["delta_p4"]),
                );
            }
        }
    }
}

pub(super) fn print_inspect(view: &V) {
    let counts = &view["counts"];
    println!(
        "Dataset: {} (v{}) — {} cases ({} smoke, {} research, {} monitor, {} verifier-fault)",
        s(view, "dataset_id"),
        view["schema_version"],
        counts["total"],
        counts["smoke"],
        counts["research_cases"],
        counts["monitor_cases"],
        counts["verifier_fault_cases"],
    );
    println!("{}", s(view, "description"));
    println!();
    println!(
        "{:<28} {:<6} {:<20} {:<21} {}",
        "ID", "Suite", "Kind", "Gold", "Why It Matters"
    );
    println!("{}", "-".repeat(120));
    if let Some(cases) = view["cases"].as_array() {
        for c in cases {
            println!(
                "{:<28} {:<6} {:<20} {:<21} {}",
                truncate(s(c, "id"), 27),
                s(c, "suite"),
                s(c, "kind"),
                s(c, "gold_verdict"),
                truncate(s(c, "why_it_matters_to_user"), 62),
            );
        }
    }
}

fn fmt_autonomy(metric: &V) -> String {
    match metric["rate"].as_f64() {
        Some(rate) => format!(
            "{:.1}% ({}/{}, {} errors)",
            rate * 100.0,
            metric["num"],
            metric["den"],
            metric["errors"]
        ),
        None => "N/A".to_owned(),
    }
}

pub(super) fn print_autonomy(a: &V) {
    println!("    Research B         {}", fmt_autonomy(&a["research"]));
    println!(
        "    Verification C     {}",
        fmt_autonomy(&a["verification"])
    );
    println!("    End to end         {}", fmt_autonomy(&a["end_to_end"]));
}

pub(super) fn print_eval(report: &V) {
    let ns = &report["north_star"];
    let engine = s(report, "engine");
    println!(
        "EdgeForager Local Benchmark · {}  (engine={}, cases={}, wall={}ms)",
        s(report, "dataset_id"),
        engine,
        report["cases"].as_array().map(Vec::len).unwrap_or(0),
        report["wall_ms"],
    );
    if let Some(m) = report["model"].as_str() {
        println!("Model: {m}");
    }
    println!();

    if engine == "live" {
        let br = &ns["better_results"];
        let ss = &ns["smarter_swarms"];
        let ef = &ns["efficiency"];
        println!(
            "North Star Score: {}  |  Better Results (45%): {}  |  Smarter Swarms (35%): {}  |  Efficiency (20%): {}",
            fmt_score(&ns["north_star_score"]),
            fmt_score(&br["score"]),
            fmt_score(&ss["score"]),
            fmt_score(&ef["score"]),
        );
        println!(
            "  Results:  verdict_acc={:.0}%  facts={:.0}%  traps={:.0}%  false_abstention={:.0}%",
            br["research_verdict_accuracy"].as_f64().unwrap_or(0.0) * 100.0,
            br["fact_grounding_rate"].as_f64().unwrap_or(0.0) * 100.0,
            br["trap_resistance"].as_f64().unwrap_or(0.0) * 100.0,
            br["false_abstention_rate"].as_f64().unwrap_or(0.0) * 100.0,
        );
        println!(
            "  Swarms:   fault_catch={:.0}%  false_block={:.0}%  warehouse_use={:.0}%  clean_C_read={:.0}%",
            ss["verifier_catch_rate"].as_f64().unwrap_or(0.0) * 100.0,
            ss["verifier_false_block_rate"].as_f64().unwrap_or(0.0) * 100.0,
            ss["warehouse_intelligence_rate"].as_f64().unwrap_or(0.0) * 100.0,
            ss["clean_verifier_read_rate"].as_f64().unwrap_or(0.0) * 100.0,
        );
        println!(
            "  Scale:    mean={}s/case  max={}/hr  projected {} mandates={:.1} min/cycle",
            ef["mean_case_s"],
            ef["max_sustainable_per_hour"],
            ef["scale_target"],
            ef["projected_cycle_min"].as_f64().unwrap_or(0.0),
        );
        let a = &report["autonomy"];
        println!("  Autonomous success (live, unattended)");
        print_autonomy(a);
        let workflow = &a["workflow"];
        println!("  Observed on research cases");
        println!(
            "    B follow-up        {}",
            fmt_autonomy(&workflow["research_follow_up"])
        );
        println!(
            "    C frozen plan      {}",
            fmt_autonomy(&workflow["verification_plan"])
        );
    } else {
        let br = &ns["better_results"];
        let ss = &ns["smarter_swarms"];
        println!("Mode: OFFLINE REPLAY (deterministic host checks only — zero LLM, zero network)");
        println!("  Autonomous success: N/A (requires live agent decisions)");
        println!(
            "  Monitors:       {}/{} PASS  |  PiT Warehouse Slices: {}/{} OK",
            br["monitor_passed"], br["monitor_total"], br["pit_slices_ok"], br["research_total"],
        );
        println!(
            "  Planted Faults: {}/{} caught by host rules alone ({} require OpenShell C LLM verifier via --engine live)",
            ss["host_rules_caught_faults"],
            ss["total_planted_faults"],
            ss["semantic_faults_requiring_llm_verifier"],
        );
        println!(
            "  North Star LLM Score: N/A in replay mode (run --engine live for full Better Results / Smarter Swarms / Efficiency score)"
        );
    }

    println!();
    println!(
        "{:<28} {:<19} {:<21} {:<20} {:>6}  {}",
        "Case", "Status", "Gold", "Actual", "ms", "Why"
    );
    println!("{}", "-".repeat(126));
    if let Some(cases) = report["cases"].as_array() {
        for c in cases {
            println!(
                "{:<28} {:<19} {:<21} {:<20} {:>6}  {}",
                truncate(s(c, "id"), 27),
                s(c, "status"),
                s(c, "gold"),
                truncate(s(c, "actual"), 19),
                c["duration_ms"].as_u64().unwrap_or(0),
                truncate(s(c, "why"), 68),
            );
            let a = &c["autonomy"];
            if a["research_success"].is_boolean() {
                println!(
                    "  B draft={}  grounded={}  trace={}  follow-ups={}  B success={}  C={}  end-to-end={}",
                    s(a, "model_verdict"),
                    a["grounded"],
                    a["trace_complete"],
                    a["follow_up_rounds"],
                    a["research_success"],
                    s(a, "independent_action"),
                    a["end_to_end_success"]
                );
                if c["must_use_warehouse"] == true {
                    if c["used_warehouse"] != true {
                        println!("    Required warehouse lookup missing from B's trace.");
                    } else if a["warehouse_omitted"] == true {
                        println!(
                            "    B queried the warehouse but C's review packet omitted the required evidence."
                        );
                    }
                }
            } else if a["verification_success"].is_boolean() {
                println!(
                    "  C independent action={}  C success={}",
                    s(a, "independent_action"),
                    a["verification_success"]
                );
            }
        }
    }

    if let Some(cmp) = report.get("comparison") {
        println!();
        println!(
            "=== Comparison vs Baseline ({}, engine={}) ===",
            truncate(s(cmp, "baseline_generated_utc"), 19),
            s(cmp, "baseline_engine"),
        );
        println!(
            "  ΔNorthStar={}  ΔResults={}  ΔSmarterSwarms={}  ΔEfficiency={}",
            fmt_delta(&cmp["delta_north_star"]),
            fmt_delta(&cmp["delta_better_results"]),
            fmt_delta(&cmp["delta_smarter_swarms"]),
            fmt_delta(&cmp["delta_efficiency"]),
        );
        if engine == "live" {
            let d = &cmp["delta_autonomy_pp"];
            println!(
                "  ΔAutonomous success (pp)  B={}  C={}  end-to-end={}",
                fmt_delta(&d["research"]),
                fmt_delta(&d["verification"]),
                fmt_delta(&d["end_to_end"])
            );
        }
        if let Some(tr) = cmp["case_transitions"].as_array() {
            if tr.is_empty() {
                println!("  Case status transitions: none");
            } else {
                for t in tr {
                    println!(
                        "  {}: {} -> {} ({})",
                        s(t, "id"),
                        s(t, "from"),
                        s(t, "to"),
                        s(t, "actual")
                    );
                }
            }
        }
    }
}
