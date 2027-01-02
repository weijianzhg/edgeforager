mod admission;
pub(crate) mod prices;
pub(crate) mod schedule;
use crate::{
    activity::{Marker, ScanPhase, Work},
    analyst::{self, Analyst},
    collection, decisions, now,
    plan::{Plan, Settings},
    profile, research, save_json, state,
    team::{
        Role::{Planner, Research, Verifier},
        Session,
    },
};
use anyhow::{Context, Result, ensure};
use clap::Args;
use schedule::Feed;
use serde_json::{Value as V, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
#[derive(Args)]
pub struct Run {
    #[arg(long, default_value = "")]
    asset_class: String,
    #[arg(long)]
    live: bool,
    #[arg(long, default_value_t = 66205625)]
    block: u64,
    #[arg(long)]
    status_note: Option<String>,
    #[arg(long)]
    size_weth: Option<f64>,
    #[arg(long, default_value = "default")]
    strategy: String,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    live_decision: bool,
    /// Explicitly allow this selected Bedrock model to receive private data in AWS
    #[arg(long)]
    bedrock_region: Option<String>,
}
#[derive(Args)]
pub struct Watch {
    /// Print distinct public plans for enabled mandates without starting research.
    #[arg(long)]
    pub(crate) dry_run: bool,
    #[arg(long, default_value = "")]
    asset_class: String,
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..=86400))]
    interval: Option<u64>,
    /// Public scan count, or zero to run continuously. Busy analysts take the newest pending snapshot.
    #[arg(long, default_value_t = 0)]
    cycles: u64,
    /// For a timer service, keep collecting on schedule until the analyst catches up.
    #[arg(long, conflicts_with = "cycles")]
    until_idle: bool,
    #[arg(long, default_value = "watch")]
    strategy: String,
    #[arg(long)]
    no_live_decision: bool,
    #[arg(long)]
    bedrock_region: Option<String>,
}
impl Watch {
    pub fn continuous(&self) -> bool {
        self.cycles == 0 && !self.until_idle
    }
}
fn model(p: &V) -> Result<&str> {
    Research.model(p)
}
fn checks(p: &V, plan: &Plan, strategy: &str) -> Result<()> {
    static STRATEGY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new("^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,79}$").unwrap()
    });
    ensure!(STRATEGY.is_match(strategy), "Invalid strategy");
    if plan.asset() == "crypto" {
        ensure!(
            matches!(
                p["portfolio"]["order_size_weth"].as_f64(),
                Some(0.07 | 0.70)
            ),
            "Set a private size of 0.07 or 0.70 WETH"
        )
    }
    Ok(())
}
fn relative_trigger(q: &str, benchmark: &str) -> Option<f64> {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)\bor\s+diverge(?:s)?\s+(?:at least\s+)?([0-9]+(?:\.[0-9]+)?)\s*(?:pp|percentage points?)\s+(?:from|vs\.?)\s+([a-z]+)\b"
    ).unwrap()
    });
    let caps = RE.captures(q)?;
    if !caps[2].eq_ignore_ascii_case(benchmark) {
        return None;
    }
    caps[1]
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.)
}
#[test]
fn divergence_must_be_an_explicit_alternative() {
    assert_eq!(
        relative_trigger(
            "A stock moves 2% or diverges at least 2.25 pp from QQQ",
            "QQQ"
        ),
        Some(2.25)
    );
    assert_eq!(
        relative_trigger("CRWV or ORCL must diverge from QQQ", "QQQ"),
        None
    );
    assert_eq!(relative_trigger("or diverges 2 pp from QQQ", "SPY"), None);
    assert_eq!(
        relative_trigger("or diverges 2 pp from SPY", "SPY"),
        Some(2.)
    );
}
// Track analyst startup as well as the turn itself. Verification suites
// use synthetic profiles and do not represent a user's running scan.
pub struct Scan<'a> {
    profile: &'a V,
    active: Option<Marker>,
    files: Option<crate::files::MandateFiles>,
}
impl<'a> Scan<'a> {
    pub fn verification(profile: &'a V) -> Self {
        Self {
            profile,
            active: None,
            files: None,
        }
    }
    fn start(profile: &'a V) -> Result<Self> {
        let active = Marker::start(scan_work(profile, ScanPhase::Preparing))?;
        Ok(Self {
            profile,
            active: Some(active),
            files: None,
        })
    }
    fn phase(&mut self, phase: ScanPhase) {
        if let Some(active) = &mut self.active {
            active.update(scan_work(self.profile, phase));
        }
    }
}

fn scan_work(profile: &V, phase: ScanPhase) -> Work {
    Work::Scan {
        phase,
        mandate: profile["mandate_id"].as_str().map(str::to_owned),
    }
}

pub fn examine(
    bundle: &V,
    scan: &mut Scan,
    strategy: &str,
    manager: &Analyst,
    live_decision: bool,
    probe: bool,
) -> Result<V> {
    examine_team(
        bundle,
        scan,
        strategy,
        &mut Session::Fixed(manager),
        live_decision,
        probe,
    )
}

fn examine_team(
    bundle: &V,
    scan: &mut Scan,
    strategy: &str,
    manager: &mut Session<'_>,
    live_decision: bool,
    probe: bool,
) -> Result<V> {
    let p = scan.profile;
    // Authorise the frozen selection and every role before hints, planning,
    // research or review can stage private data or start a model.
    let private_routes = scan
        .files
        .as_ref()
        .map(|files| manager.preflight_private_scan(p, files))
        .transpose()?;
    let verify = !decisions::production(strategy);
    let rules = if verify {
        decisions::default_rules()
    } else {
        decisions::rules()?
    };
    let oms = if verify {
        json!({"connected":false})
    } else {
        decisions::oms()?
    };
    let mut private = p.clone();
    private
        .as_object_mut()
        .context("Missing profile")?
        .remove("team_models");
    // Don't give the analyst conflicting venue hints from a pre-migration profile.
    if let Some(symbols) = bundle["instruments"].as_array() {
        let mut venues = std::collections::BTreeSet::new();
        let mut interests = std::collections::BTreeSet::new();
        for row in symbols {
            if let Some(v) = row["venue"].as_str() {
                venues.insert(v);
            }
            if let Some(v) = row["asset_class"].as_str() {
                interests.insert(v);
            }
        }
        if bundle["raw_quotes"].is_object() {
            venues.insert("base-dex");
            interests.insert("crypto");
        }
        private["interests"] = json!(interests);
        private["venues"] = json!(venues);
    }
    private
        .as_object_mut()
        .context("Missing profile")?
        .remove("notifications");
    let q = p["research_mandate"].as_str().unwrap_or("").trim();
    if !verify && bundle["source_mode"] == "live-openshell-a" && !crate::evidence::generic(q) {
        // Model-generated feed suggestions belong in the settings preview.
        // Do not turn unrelated suggestions into mandatory live gates.
        let mut plan = crate::evidence::audit(q, bundle, &V::Null);
        // Preserve alias resolution for questions without a recognized target.
        if plan["stocks"] == json!([])
            && plan["commodities"] == json!([])
            && plan["base"] == false
            && plan["events"] == false
            && let Ok(hints) = manager
                .scan_analyst(Planner, private_routes.as_ref(), p, scan.files.as_ref())?
                .scan_hints(q, scan.files.is_some())
        {
            plan = crate::evidence::audit(q, bundle, &hints);
            plan["semantic"] = json!(true);
        } else {
            plan["semantic"] = json!(false);
        }
        private["evidence_plan"] = plan;
    }
    // Allow divergence only when the question explicitly asks for it.
    if bundle["asset_class"] == "stocks"
        && private["portfolio"].is_object()
        && let Some(benchmark) = bundle["supplement"]["tech-index"]["data"]["symbol"].as_str()
        && let Some(min) = relative_trigger(q, benchmark)
    {
        private["portfolio"]["relative_trigger_pp"] = json!(min);
    }
    let portfolio = &private["portfolio"];
    let fit = research::fit(bundle, portfolio)?;
    let mut alpha = research::alpha(bundle, &fit, portfolio, &rules, &oms)?;
    if let Some(gap) = crate::evidence::corroboration_gap(q, bundle, &alpha["ranked_universe"][0])
        && let Some(missing) = private["evidence_plan"]["missing"].as_array_mut()
    {
        missing.push(json!(gap));
    }
    if bundle["supplement"].as_object().is_some_and(|items| {
        items
            .iter()
            .any(|(id, item)| id.starts_with("plugin_") && item["data"]["unavailable"] == true)
    }) {
        if !private["evidence_plan"]["missing"].is_array() {
            private["evidence_plan"]["missing"] = json!([]);
        }
        private["evidence_plan"]["missing"]
            .as_array_mut()
            .unwrap()
            .push(json!("A selected provider action was unavailable."));
    }
    if private["evidence_plan"]["missing"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        alpha["evidence_incomplete"] = json!(true);
        alpha["evidence_gaps"] = private["evidence_plan"]["missing"].clone();
    }
    let (recall, outcomes) = decisions::scan_recall(bundle, strategy, &private)?;
    let input = json!({"bundle":bundle,"profile":private,"fit":fit,"alpha_metrics":alpha,"edge_rules":rules,"oms_context":oms,"recall":recall,"prior_outcomes":outcomes,"verification":verify});
    // Freeze the independent plan before B sees the snapshot. Keep it out of B's inputs.
    let verification = if !verify && !crate::evidence::generic(q) {
        scan.phase(ScanPhase::Planning);
        Some(research::validation::mandate_checks::prepare(
            manager.scan_analyst(Planner, private_routes.as_ref(), p, scan.files.as_ref())?,
            q,
            &input,
        )?)
    } else {
        None
    };
    let scored = chrono::Utc::now();
    scan.phase(ScanPhase::Analyst);
    let (mut turn, workbook) = manager
        .scan_analyst(Research, private_routes.as_ref(), p, scan.files.as_ref())?
        .analyze(
            &input,
            live_decision,
            probe,
            scan.active.as_mut(),
            scan.files.as_ref(),
        )?;
    turn["trace"]["scored_utc"] = json!(scored.to_rfc3339());
    turn["trace"]["returned_utc"] = turn["returned_utc"].take();
    // The verifier borrows the same frozen upload as the analyst.
    if let Some(active) = &mut scan.active {
        active.update(scan_work(p, ScanPhase::Verifier));
    }
    research::validation::check_scan(&input, &mut turn, verification, workbook.as_ref())?;
    turn["checks_utc"] = json!(chrono::Utc::now().to_rfc3339());
    if !verify {
        let (agents, assignments) = decisions::verification::review(
            manager.scan_analyst(Verifier, private_routes.as_ref(), p, scan.files.as_ref())?,
            &input,
            &turn,
            |agent, agents| {
                scan.phase(ScanPhase::Reviewing { agent, agents });
            },
        )?;
        turn["agents"] = agents;
        // Keep task text in local report evidence, outside decision and alert payloads.
        turn["trace"]["private_file_count"] =
            json!(scan.files.as_ref().map_or(0, |files| files.count()));
        turn["trace"]["review_assignments"] = json!(assignments);
        turn["trace"]["evidence_checks"] = input["profile"]["evidence_plan"]["checks"].clone();
    }
    scan.phase(ScanPhase::Finishing);
    let card = decisions::validate(&input, &turn, strategy)?;
    Ok(json!({"card":card,"probes":turn["probes"],"rules":rules}))
}
fn cycle(
    scan: &mut Scan,
    plan: &Plan,
    strategy: &str,
    manager: &mut Session<'_>,
    live_decision: bool,
    mut b: V,
    feed: Option<&Feed>,
) -> Result<V> {
    let p = scan.profile;
    checks(p, plan, strategy)?;
    let priority = fs::File::options()
        .create(true)
        .append(true)
        .open(state().join("scan-priority.lock"))?;
    priority.lock_shared()?;
    ensure!(!crate::stopping(), "Scan cancelled");
    let dex = feed.is_some() && plan.asset() == "crypto" && decisions::production(strategy);
    if feed.is_some() {
        decisions::settle(&b, strategy)?;
    }
    if dex {
        b["deterministic_calc"] = research::snapshot(
            &b["raw_quotes"],
            p["portfolio"]["order_size_weth"]
                .as_f64()
                .context("Missing size")?,
            None,
        )?;
        b["public_content_sha256"] = b
            .as_object_mut()
            .unwrap()
            .remove("content_sha256")
            .unwrap_or_default();
    }
    let result = examine_team(&b, scan, strategy, manager, live_decision, false)?;
    let later = if dex {
        feed.and_then(|f| f.confirmation(&result["card"]))
    } else {
        None
    };
    let rechecked = dex.then(|| chrono::Utc::now().to_rfc3339());
    let settled = match &later {
        Some(v) => decisions::settle(v, strategy)?,
        None => json!([]),
    };
    let mut current = p.clone();
    current["notifications"] = profile()?["notifications"].clone();
    let card = &result["card"];
    ensure!(!crate::stopping(), "Scan cancelled before delivery");
    // A document-backed finding may quote a statement. Keep the existing
    // public-facts alert path, without sending analyst prose to the composer.
    let composed = if scan.files.is_none()
        && decisions::production(strategy)
        && card["verdict"] == "REVIEW"
        && decisions::notifications(&current["notifications"]).is_ok_and(|n| {
            n["mode"] != "local" && n["delivery"] == "instant" && n["scheduled_only"] != true
        }) {
        match crate::attention::compose_research_alert(manager, &current, card) {
            Ok(Some(alert)) => Some(Ok(alert)),
            Ok(None) => Some(Err(())),
            Err(_) => None,
        }
    } else {
        None
    };
    let agent_text = match &composed {
        Some(Ok(alert)) => Some(Some(alert.rendered.as_str())),
        Some(Err(())) => Some(None),
        None => None,
    };
    let delivery = decisions::deliver_with_agent(
        card,
        later.as_ref(),
        &settled,
        &current,
        &result["rules"],
        agent_text,
    )?;
    if delivery["delivered_externally"] == true
        && let Some(Ok(alert)) = &composed
    {
        crate::attention::record_research_alert(alert);
    }
    // Checkpoints can involve several replays, outside the alert deadline.
    research::validation::after_collection(&b);
    let id = card["card_id"].as_str().context("Missing card ID")?;
    // Delivery has already happened. A report write failure must not make
    // this cycle look like a failed scan that should be retried.
    if let Err(err) = save_json(
        state().join("delivery").join(format!("{id}.json")),
        &json!({"card_id":id,"checked_utc":chrono::Utc::now().to_rfc3339(),
            "reason":delivery["reason"],"sent":delivery["delivered_externally"],
            "dex_screen":delivery["dex_screen"],"rechecked_utc":rechecked,"recheck_snapshot":later.as_ref().map(|v| &v["snapshot_id"])}),
    ) {
        eprintln!("Could not save notification details for the report. {err:#}");
    }
    println!(
        "{}",
        json!({"card":card,"delivery":delivery,"feed_errors":b["feed_errors"]})
    );
    Ok(
        json!({"card_id":card["card_id"],"verdict":card["verdict"],"invalid_output":card["rejected_by_validator"]==true || card["sandbox_checks_matched"]==false,"alpha_score":card["alpha_metrics"]["alpha_score"],"delivery_reason":delivery["reason"],"dex_screen":delivery["dex_screen"]}),
    )
}
pub fn run(a: Run) -> Result<()> {
    let mut p = profile()?;
    if let Some(name) = a.model {
        p.as_object_mut()
            .context("Invalid profile")?
            .remove("team_models");
        p["active_chat_model"] = json!(name)
    }
    if let Some(size) = a.size_weth {
        ensure!([0.07, 0.70].contains(&size), "Invalid WETH size");
        p["portfolio"]["order_size_weth"] = json!(size)
    }
    let s = Settings::load()?;
    let plan = s.plan(&a.asset_class, true)?;
    let archived = !a.live && plan.asset() == "crypto";
    ensure!(
        archived || a.status_note.is_none(),
        "Manual status notes require an archive"
    );
    checks(&p, &plan, &a.strategy)?;
    let region = a.bedrock_region.as_deref();
    if !plan.providers_only() {
        analyst::validate_route(model(&p)?, region)?;
    }
    if archived {
        let mut scan = Scan::start(&p)?;
        let mut slot = None;
        cycle(
            &mut scan,
            &plan,
            &a.strategy,
            &mut Session::Routed {
                profile: &p,
                region,
                slot: &mut slot,
            },
            a.live_decision,
            collection::replay(a.block, a.status_note.as_deref())?,
            None,
        )?;
        return Ok(());
    }
    live(
        &p,
        &Watch {
            dry_run: false,
            asset_class: a.asset_class,
            interval: None,
            cycles: 1,
            until_idle: false,
            strategy: a.strategy,
            no_live_decision: !a.live_decision,
            bedrock_region: a.bedrock_region,
        },
        false,
    )
}

pub fn preview_watch(a: &Watch) -> Result<()> {
    profile()?;
    let plans = if a.asset_class.is_empty() {
        schedule::public_plans()?
    } else {
        vec![Settings::load()?.plan(&a.asset_class, true)?]
    };
    let mut preview = Vec::new();
    for plan in plans {
        let mut public = serde_json::to_value(&plan)?;
        if plan.event_moves() {
            public["venues"] = json!(["Polymarket", "Kalshi"]);
            if plan.event_news() {
                public["google_news_topics"] = json!(crate::feed::NEWS_TOPICS);
            }
        }
        preview.push(public);
    }
    println!("{:#}", json!(preview));
    Ok(())
}

pub fn watch(a: Watch) -> Result<()> {
    let p = profile()?;
    let lock = fs::File::options()
        .append(true)
        .create(true)
        .open(state().join("watch.lock"))?;
    lock.try_lock().context("A watcher is already active")?;

    // In roster mode checks run independently for each mandate, so a
    // missing Base order size cannot block an unrelated stock scan.
    if !a.asset_class.is_empty() {
        checks(
            &p,
            &Settings::load()?.plan(&a.asset_class, true)?,
            &a.strategy,
        )?;
    }
    if !a.asset_class.is_empty()
        || a.bedrock_region.is_some()
        || crate::mandates::requires_model_at_start()?
    {
        analyst::validate_route(model(&p)?, a.bedrock_region.as_deref())?;
    }
    // Keep the watcher lock and CLI options overnight. Start with a fresh
    // feed in the morning so no queued quote or Base check crosses the gap.
    loop {
        if a.continuous() && !crate::control::wait_for_hours()? {
            return Ok(());
        }
        let result = live(&p, &a, true);
        if !crate::control::closed_for_hours() {
            return result;
        }
        if !a.continuous() {
            return Ok(());
        }
    }
}

// Unblock the other side even if a worker unwinds during a scan.
struct SignalOnExit<'a>(Option<&'a AtomicBool>);
impl Drop for SignalOnExit<'_> {
    fn drop(&mut self) {
        if let Some(flag) = self.0 {
            flag.store(true, Ordering::Release);
        }
    }
}

fn live(p: &V, a: &Watch, watch: bool) -> Result<()> {
    let specialist = !a.no_live_decision
        && (!watch || (p["use_decision_model"] == true && a.bedrock_region.is_none()));
    // A running watch can gain a model-backed mandate after startup.
    // Check the route and memory before its first collection, even if the
    // watcher started with just a price mandate and no model installed.
    let mut previous = None;
    let mut reserve = None;
    let admission = |persist| -> Result<V> {
        if !watch {
            return Ok(V::Null);
        }
        let current = crate::team::refresh(p)?;
        let route = json!([current["active_chat_model"], current["team_models"]]);
        if previous.as_ref() != Some(&route) {
            let specs = analyst::models()?;
            let mut peak = None;
            for role in [Research, Planner, Verifier] {
                let id = role.model(&current)?;
                analyst::validate_route(id, a.bedrock_region.as_deref())?;
                let spec = &specs[id];
                if spec["backend"] == "llama-server" {
                    peak = peak.max(Some(analyst::model_reserve_bytes(spec)?));
                }
            }
            reserve = peak;
            previous = Some(route);
        }
        match reserve {
            Some(bytes) => admission::check(bytes, specialist, persist),
            None => Ok(V::Null),
        }
    };
    let feed = Feed::new(a.until_idle);
    thread::scope(|scope| {
        let collector = scope.spawn(|| {
            let _close = SignalOnExit(Some(&feed.closed));
            schedule::produce(
                &feed,
                &a.asset_class,
                a.cycles,
                a.interval,
                specialist,
                watch,
                admission,
            )
        });
        let result = {
            let mut cancel = SignalOnExit((a.cycles == 0).then_some(&feed.shutdown));
            let result = consume(&feed, p, a, specialist, watch);
            // A normal timer handoff still owes its last Base checkpoints.
            if feed.draining() {
                cancel.0 = None;
            }
            result
        };
        collector
            .join()
            .map_err(|_| anyhow::anyhow!("Public collector panicked"))??;
        result
    })
}

// A new timer process can inherit heat from previous work. Check the first
// turn too. Admission and the running guard still enforce the hard limits.
fn has_headroom(s: &V) -> bool {
    s["dgx_spark"] != true
        || (s["gpu_temperature_c"].as_f64().is_some_and(|t| t < 60.)
            && s["thermal_temperature_c"].as_f64().is_none_or(|t| t < 70.))
}

fn cool_before_turn() -> Result<()> {
    for _ in 0..30 {
        let s = analyst::resources()?;
        if has_headroom(&s) || crate::stopping() || crate::control::paused()? {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}

fn failure(count: u64, err: &anyhow::Error, captured: bool) -> V {
    let msg = err.to_string();
    let category = if err.is::<crate::team::PrivateScanRoute>() {
        crate::team::PrivateScanRoute::MESSAGE
    } else if err.is::<analyst::GatewayUnavailable>() {
        "OpenShell gateway unavailable"
    } else if msg.contains("Not enough available memory")
        || msg.contains("Elevated macOS memory pressure")
    {
        "Memory pressure"
    } else if msg.contains("No requested instruments") {
        "No instruments returned"
    } else if err
        .root_cause()
        .to_string()
        .contains("Model output token limit reached")
    {
        "Model output token limit reached"
    } else if msg.contains("context window exceeded") {
        "Model context exceeded"
    } else if err.root_cause().to_string() == analyst::TEMPERATURE_LIMIT {
        analyst::TEMPERATURE_LIMIT
    } else if msg.contains("timed out") {
        "Timeout"
    } else if msg.contains("llama-server") {
        "Model startup"
    } else if captured {
        "Analysis failed"
    } else {
        "Collection failed"
    };
    let r = analyst::resources().unwrap_or_default();
    json!({"cycle":count,"ts":now(),"error":category,"category":category,"resources":{
        "available_bytes":r["memory_available_bytes"],"gpu_c":r["gpu_temperature_c"],"thermal_c":r["thermal_temperature_c"]}})
}

fn attempt_status(row: &V, captured: bool) -> &'static str {
    if row["attention"]["unavailable"] == true {
        return match row["status"].as_str() {
            Some("Model required") => "Model required",
            _ => "Review unavailable",
        };
    }
    match row["status"].as_str() {
        Some("Alert delivery incomplete") => return "Alert delivery incomplete",
        Some("Deferred") => return "Deferred",
        Some("Partial provider data") => return "Partial provider data",
        Some("Providers unavailable") => return "Providers unavailable",
        Some("Missing prices") => return "Missing prices",
        Some("Stale prices") => return "Stale prices",
        Some("Waiting for market") => return "Waiting for market",
        _ => {}
    }
    let error = row["error"].as_str();
    match error {
        Some(s) if s.contains("context window exceeded") || s == "Model context exceeded" => {
            "Model context exceeded"
        }
        Some(_) if !captured => "Collection failed",
        Some(analyst::TEMPERATURE_LIMIT) => "Temperature limit reached",
        Some(_) => "Analysis failed",
        None if row["invalid_output"] == true => "Validation failed",
        None => "Completed",
    }
}

#[test]
fn private_route_failure_retains_only_the_safe_category() {
    let err = anyhow::anyhow!("synthetic private diagnostic")
        .context(crate::team::PrivateScanRoute);
    let row = failure(1, &err, true);
    assert_eq!(row["category"], crate::team::PrivateScanRoute::MESSAGE);
    assert_eq!(attempt_status(&row, true), "Analysis failed");
    assert!(!row.to_string().contains("synthetic private diagnostic"));
}

#[test]
fn gateway_failure_retains_only_the_safe_category() {
    let err = anyhow::anyhow!("sensitive endpoint")
        .context(analyst::GatewayUnavailable)
        .context("collector");
    let row = failure(1, &err, false);
    assert_eq!(row["category"], "OpenShell gateway unavailable");
    assert_eq!(attempt_status(&row, false), "Collection failed");
    assert!(!row.to_string().contains("sensitive endpoint"));
}

#[test]
fn watcher_checks_cooling_and_reports_thermal_stops() {
    let mut sample = json!({"dgx_spark":true,"gpu_temperature_c":59,"thermal_temperature_c":69});
    assert!(has_headroom(&sample));
    sample["gpu_temperature_c"] = json!(60);
    assert!(!has_headroom(&sample));
    sample["gpu_temperature_c"] = json!(59);
    sample["thermal_temperature_c"] = json!(70);
    assert!(!has_headroom(&sample));
    assert!(has_headroom(&json!({"dgx_spark":false})));
    let err = anyhow::anyhow!(analyst::TEMPERATURE_LIMIT)
        .context("OpenShell C result verification failed");
    let row = failure(1, &err, true);
    assert_eq!(attempt_status(&row, true), "Temperature limit reached");
    assert_eq!(attempt_status(&row, false), "Collection failed");
    assert_eq!(
        attempt_status(&json!({"error":"private details"}), true),
        "Analysis failed"
    );
}

// The invocation summary is replaced by the next timer tick. Retain a
// per-revision last result and a small, sanitized append-only run ledger.
fn record_attempt(m: &crate::mandates::Mandate, row: &V, snapshot: Option<&V>) -> Result<()> {
    use std::io::Write;
    let path = state()
        .join("audit/runs")
        .join(format!("{}.json", crate::digest(&m.id)));
    let status = attempt_status(row, snapshot.is_some());
    let mut item = json!({"mandate_id":m.id,"revision":m.revision(),"time":chrono::Utc::now().to_rfc3339(),
        "status":status,"card_id":row["card_id"],"verdict":row["verdict"],
        "snapshot_id":snapshot.map(|b|&b["snapshot_id"]),"captured":snapshot.map(|b|&b["first_seen_utc"])});
    if m.settings.markets.is_empty() {
        item["provider_check"] = json!({"requested":m.settings.plugins.len(), "received":row["received"].as_u64().unwrap_or(0)});
    }
    let prior = crate::read_json(&path).unwrap_or_default();
    let same = prior["revision"] == item["revision"];
    let epoch = crate::control::epoch();
    item["epoch"] = json!(epoch);
    if same {
        for k in ["last_success", "last_fresh", "last_fresh_card"] {
            item[k] = prior[k].clone();
        }
    }
    if status == "Completed" {
        item["last_success"] = item["time"].clone();
        item["last_fresh"] = item["time"].clone();
        item["last_fresh_card"] = item["card_id"].clone();
    }
    if status == "Completed" || status == "Waiting for market" {
        item["failures"] = json!(0);
    } else {
        let count = if same && prior["epoch"] == epoch {
            prior["failures"].as_u64().unwrap_or(0)
        } else {
            0
        };
        item["failures"] = json!(count.saturating_add(1));
    }
    for k in [
        "deferred",
        "closed",
        "stale",
        "missing",
        "oldest_quote",
        "category",
        "resources",
        "event_moves",
        "market_insights",
        "attention",
    ] {
        if !row[k].is_null() {
            item[k] = row[k].clone();
        }
    }
    // Count scan attempts, never health timer polls. A failed price capture
    // without a news measurement cannot establish a recovery.
    let gaps = if same && prior["epoch"] == epoch {
        prior["news_failures"].as_u64().unwrap_or(0)
    } else {
        0
    };
    match item["event_moves"]["news_coverage"]["missing"].as_u64() {
        Some(0) => item["news_failures"] = json!(0),
        Some(_) => item["news_failures"] = json!(gaps.saturating_add(1)),
        None if gaps > 0 => item["news_failures"] = json!(gaps),
        None => {}
    }
    item["feed_errors"] = json!(
        snapshot
            .and_then(|b| b["feed_errors"].as_array())
            .map(Vec::len)
    );
    save_json(path, &item)?;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(state().join("audit/mandate_runs.jsonl"))?;
    log.write_all(format!("{item}\n").as_bytes())?;
    Ok(())
}

fn consume(feed: &Feed, p: &V, a: &Watch, specialist: bool, watch: bool) -> Result<()> {
    let mut manager = None;
    let mut count = 0;
    let mut skipped = 0;
    let mut failures = 0;
    let mut report = json!({"started_ts":now(),"cards_generated":[],"price_checks":[],"skipped_checks":[],"errors":[]});
    while !crate::stopping() {
        let done = feed.closed.load(Ordering::Acquire);
        let sample = feed.pending.lock().unwrap().take();
        let Some(sample) = sample else {
            if done {
                break;
            }
            if watch && crate::control::paused()? {
                manager = None;
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        skipped += sample.number - count - 1;
        count = sample.number;
        let mut succeeded = false;
        let mut failed = false;
        let multi = sample.observations.len() > 1;
        let refreshed = watch.then(|| crate::team::refresh(p)).transpose()?;
        let p = refreshed.as_deref().unwrap_or(p);
        for mut observation in sample.observations {
            observation.finish();
            let plan = &observation.plan;
            report["asset_class"] = json!(if multi { "multiple" } else { plan.asset() });
            let mut baselines = crate::snapshots::Batch::default();
            let due = std::mem::take(&mut observation.mandates);
            let shared = std::cell::OnceCell::new();
            for mandate in &due {
                if crate::stopping() || (watch && crate::control::paused()?) {
                    break;
                }

                if let Some(m) = mandate
                    && crate::mandates::current(&m.id, &m.revision())?.is_none()
                {
                    continue;
                }
                let local = mandate.as_ref().map(|m| m.for_analysis(p));
                let scoped = local.as_ref().unwrap_or(p);
                // Keep a shared market capture intact. A newer group is consumed next.
                let newer = mandate
                    .as_ref()
                    .filter(|_| !plan.market_insights() && !plan.event_moves())
                    .and_then(|m| feed.newer(m));
                let (capture, plan, bundle) = match &newer {
                    Some((n, p, b)) => (*n, p, Ok(b)),
                    None => (count, plan, observation.result.as_ref()),
                };
                let result = (|| -> Result<V> {
                    let bundle = bundle.map_err(|err| anyhow::anyhow!("{err:#}"))?;
                    if let Some(m) = mandate
                        && let Some(bps) = m.relative_rule()
                    {
                        return crate::templates::agent::compare(plan, bundle, bps, now());
                    }
                    let mut session = Session::Routed {
                        profile: scoped,
                        region: a.bedrock_region.as_deref(),
                        slot: &mut manager,
                    };
                    if plan.market_insights() {
                        let m = mandate
                            .as_ref()
                            .context("Run Market Insights with the saved mandate schedule")?;
                        let snapshot = &bundle["snapshot"];
                        let notify = watch && decisions::production(&a.strategy);
                        let analyst = if notify && model(scoped).is_ok() {
                            Ok(&mut session)
                        } else {
                            Err("Model required")
                        };
                        let _active = Marker::start(scan_work(scoped, ScanPhase::Insights)).ok();
                        let report = shared
                            .get_or_init(|| {
                                crate::market_insights::Shared::save(&due, snapshot, notify)
                            })
                            .as_ref()
                            .map_err(|e| anyhow::anyhow!("{e:#}"))?
                            .report(m, snapshot, analyst)?;
                        if report["attention"]["unavailable"] == true {
                            manager = None;
                        }
                        return Ok(report);
                    }
                    if plan.providers_only() {
                        let mut summary = json!({"provider_snapshot":bundle["snapshot_id"],"feed_errors":bundle["feed_errors"]});
                        let received = (0..plan.plugins.len())
                            .filter(|i| {
                                bundle["supplement"][format!("plugin_{i}")]["data"]["untrusted"]
                                    == true
                            })
                            .count();
                        summary["received"] = json!(received);
                        if received < plan.plugins.len() {
                            summary["status"] = json!(if received == 0 {
                                "Providers unavailable"
                            } else {
                                "Partial provider data"
                            });
                        }
                        if !watch {
                            println!("{summary}");
                        }
                        ensure!(watch || received > 0, "Providers unavailable");
                        return Ok(summary);
                    }
                    if plan.event_moves()
                        && let Some(m) = mandate
                        && watch
                        && decisions::production(&a.strategy)
                    {
                        let _active = Marker::start(scan_work(scoped, ScanPhase::Prices)).ok();
                        return decisions::movers::check(m, bundle, &mut baselines);
                    }
                    let mut bundle = bundle.clone();
                    if plan.event_moves() {
                        let summary = json!({"contracts":bundle["prices"].as_object().map(|v|v.len()),"feed_errors":bundle["feed_errors"]});
                        println!("{summary}");
                        return Ok(json!({"event_moves":summary}));
                    }
                    if watch
                        && let Some(m) = mandate
                        && m.settings.briefing
                    {
                        if bundle["deferred"].is_object() {
                            return Ok(json!({"status":"Deferred","deferred":bundle["deferred"]}));
                        }
                        if specialist {
                            cool_before_turn()?;
                        }
                        let _active = Marker::start(scan_work(scoped, ScanPhase::Briefing)).ok();
                        crate::dashboard::save_briefing(
                            session.analyst(Research)?,
                            m,
                            plan,
                            &bundle,
                        )?;
                        return Ok(json!({"briefing":true}));
                    }
                    let mut closed = vec![];
                    if watch {
                        if let Some(gap) = prices::gap(plan, &bundle, now()) {
                            decisions::settle(&bundle, &a.strategy)?;
                            return Ok(gap);
                        }
                        if bundle["deferred"].is_object() {
                            manager = None;
                            decisions::settle(&bundle, &a.strategy)?;
                            return Ok(json!({"status":"Deferred","deferred":bundle["deferred"]}));
                        }
                        if specialist {
                            cool_before_turn()?;
                        }
                        if let Some(m) = mandate
                            && crate::mandates::current(&m.id, &m.revision())?.is_none()
                        {
                            return Ok(json!({"paused":true}));
                        }
                        if crate::stopping() || crate::control::paused()? {
                            return Ok(json!({"paused":true}));
                        }
                        closed = match prices::check(plan, &bundle, now()) {
                            Err(gap) => return Ok(gap),
                            Ok(closed) => closed,
                        };
                        prices::restrict(&mut bundle, &closed);
                    }
                    if let Some(m) = mandate
                        && plan.rss.is_empty()
                        && !m.settings.rss.is_empty()
                        && plan.asset() != "crypto"
                    {
                        // Keep cached items separate from public receipts and catalyst scores.
                        if let Ok(items) = research::history::cached_news(&bundle, &m.settings.rss)
                        {
                            bundle["cached_news"] = json!(items);
                        }
                    }
                    checks(scoped, plan, &a.strategy)?;
                    let mut scan = Scan::start(scoped)?;
                    // Freeze private evidence per analyst, never per shared capture.
                    if decisions::production(&a.strategy)
                        && let Some(m) = mandate
                    {
                        scan.files = crate::files::for_scan(m)?;
                    }
                    let mut row = cycle(
                        &mut scan,
                        plan,
                        &a.strategy,
                        &mut session,
                        specialist,
                        bundle,
                        Some(feed),
                    )?;
                    if !closed.is_empty() {
                        row["closed"] = json!(closed);
                    }
                    Ok(row)
                })();
                if !watch {
                    return result.map(|_| ());
                }
                let (field, mut row) = match result {
                    Ok(row) if row["paused"] == true => break,
                    Ok(row) if row["provider_snapshot"].is_string() => {
                        succeeded |= row["status"] != "Providers unavailable";
                        failed |= row["status"].is_string();
                        ("price_checks", row)
                    }
                    Ok(row)
                        if row["briefing"] == true
                            || row["comparison"].is_object()
                            || row["event_moves"].is_object()
                            || row["market_insights"].is_object() =>
                    {
                        if row["status"].is_string() || row["error"].is_string() {
                            failed = true;
                        } else {
                            succeeded = true;
                        }
                        ("price_checks", row)
                    }
                    Ok(row) if row["status"].is_string() => {
                        if row["status"] == "Waiting for market" {
                            succeeded = true;
                        } else {
                            failed = true;
                        }
                        ("skipped_checks", row)
                    }
                    Ok(row) => {
                        if row["invalid_output"] == true {
                            failed = true;
                        } else {
                            succeeded = true;
                        }
                        ("cards_generated", row)
                    }
                    Err(_) if crate::stopping() => break,
                    Err(err) => {
                        manager = None;
                        failed = true;
                        eprintln!("Cycle failed. {err:#}");
                        // Shared observations are borrowed. Keep the original error
                        // chain for classification instead of the formatted copy.
                        (
                            "errors",
                            failure(count, bundle.err().unwrap_or(&err), bundle.is_ok()),
                        )
                    }
                };
                row["collection_cycle"] = json!(capture);
                row["mandate_id"] = scoped["mandate_id"].clone();
                row["asset_class"] = json!(plan.asset());
                if let Some(m) = mandate
                    && let Err(e) = record_attempt(m, &row, bundle.ok())
                {
                    eprintln!("Could not save mandate status. {e}");
                }
                if let Some(m) = mandate
                    && m.agent.is_some()
                    && decisions::production(&a.strategy)
                    && let Err(e) = crate::templates::agent::record(m, &row, bundle.ok())
                {
                    eprintln!("Could not save local agent finding. {e}");
                }
                let items = report[field].as_array_mut().unwrap();
                items.push(row);
                if items.len() > 200 {
                    items.remove(0);
                }
            }
        }
        if !crate::stopping() && decisions::digest_due().is_err() {
            eprintln!("Could not check the alert digest.");
        }
        if !failed && !succeeded {
            skipped += 1;
        }
        if failed && !succeeded {
            failures += 1;
        }
        if failed && succeeded {
            report["partial_cycles"] = json!(report["partial_cycles"].as_u64().unwrap_or(0) + 1);
        }
        report["cycles_completed"] = json!(count - skipped - failures);
        report["cycles_skipped"] = json!(skipped);
        report["cycles_failed"] = json!(failures);
        report["updated_ts"] = json!(now());
        save_json(state().join("audit/watch_soak.json"), &report)?;
        if count == a.cycles || feed.caught_up(count) {
            break;
        }
    }
    // The collector can still be checking both sizes after the last private
    // turn. Advertise the idle model only after it has actually been released.
    drop(manager);
    if let Ok(id) = std::env::var("INVOCATION_ID") {
        report["scan_invocation"] = json!(id);
    }
    report["stopped_utc"] = json!(chrono::Utc::now().to_rfc3339());
    save_json(state().join("audit/watch_soak.json"), &report)?;
    ensure!(
        failures == 0 || failures < count - skipped,
        "All {failures} cycles failed"
    );
    Ok(())
}
