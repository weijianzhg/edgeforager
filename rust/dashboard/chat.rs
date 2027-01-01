//! Interactive questions use the latest full public snapshot. No alert
//! delivery, watch activation, or changes to saved plans and baselines.
mod agent;
mod market;
mod schedule;
use super::*;
pub(super) use schedule::confirm;
use serde::Deserialize;

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    question: String,
    answer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    id: String,
    revision: String,
    model: String,
    region: Option<String>,
    question: String,
    history: Vec<Exchange>,
    #[serde(default)]
    schedule: bool,
    draft: Option<agent::Patch>,
}

// A saved finding can quote an uploaded statement even after its removal.
// Keep analyst prose on the managed local route.
fn saved_finding(root: &std::path::Path, input: &Question, managed: bool) -> V {
    if managed {
        reports::latest_for_mandate(root, &input.id, &input.revision).unwrap_or_default()
    } else {
        V::Null
    }
}

fn context(input: &Question, project: &crate::mandates::Mandate, run: &V, card: &V) -> V {
    // Settings retain tickers and supplemental feeds for disabled markets.
    // Use the collector's selection for chat and briefings, with no feeds
    // for a new project or one whose plan cannot be built.
    let plan = project.settings.plan("", true).unwrap_or_default();
    let mut context = json!({
        "project": project.name, "instructions": project.question,
        "schedule_enabled": project.enabled, "interval_seconds": project.settings.interval,
        "markets": project.settings.markets, "stocks": plan.stocks,
        "commodities": plan.commodities, "feeds": plan.extras,
    });
    if let Some(c) = &project.settings.calendar {
        context["calendar_host_time"] = json!(c);
        context["interval_seconds"] = V::Null;
    }
    if run["revision"] == input.revision {
        context["last_run"] = json!({"time":run["time"], "status":run["status"],
            "markets_received":run["market_insights"]["received"],
            "prices_compared":run["event_moves"]["compared"], "alerts":run["event_moves"]["triggered"]});
    }
    if card["mandate_id"] == input.id && card["mandate_revision"] == input.revision {
        context["saved_finding"] = json!({
            "created":card["created_utc"], "source":card["source_mode"], "verdict":card["verdict"],
            "validated": !super::degraded(card) && card["sandbox_checks_matched"] == true,
            "summary":card["analyst_summary"].as_str().unwrap_or_default().chars().take(1800).collect::<String>(),
        });
    }
    context
}

// An informational briefing can cite a dated close. Use the same evidence
// labels as chat without running a decision or requesting another snapshot.
pub(crate) fn save_briefing(
    model: &analyst::Analyst,
    project: &crate::mandates::Mandate,
    plan: &crate::plan::Plan,
    bundle: &V,
) -> Result<()> {
    let input = Question {
        id: project.id.clone(),
        revision: project.revision(),
        model: String::new(),
        region: None,
        question: project.question.clone(),
        history: vec![],
        schedule: false,
        draft: None,
    };
    let reading = market::reading(plan, project, bundle, now())?;
    let answer = model.briefing(&json!({"project":context(&input,project,&V::Null,&V::Null),"snapshot":reading.evidence,"request":project.question}))?;
    if crate::mandates::current(&input.id, &input.revision)?.is_some() && !crate::control::paused()?
    {
        save_json(
            state()
                .join("briefings")
                .join(format!("{}.json", digest(&input.id))),
            &json!({"revision":input.revision, "created":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,true),
             "sources":reading.sources,"answer":answer}),
        )?;
    }
    Ok(())
}

// Reuse the managed server for follow-ups. Conversation state stays in the
// browser. Hosted and operator-managed routes are resolved afresh each turn.
struct Warm {
    id: String,
    model: analyst::Analyst,
    last_used: Instant,
}
static SESSION: Mutex<Option<Warm>> = Mutex::new(None);

pub(super) fn busy() -> bool {
    matches!(SESSION.try_lock(), Err(std::sync::TryLockError::WouldBlock))
}

const PREPARED_TTL: Duration = Duration::from_secs(45);

// Prepare at most one empty local OpenClaw session. No project information,
// provider request, or previous workspace ever enters this slot. Joining the
// worker on drop ensures shutdown also cleans up in-flight preparation.
struct Spare {
    spec: V,
    since: Instant,
    setup: Option<std::thread::JoinHandle<Result<analyst::Sandbox>>>,
}
static SPARE: Mutex<Option<Spare>> = Mutex::new(None);

impl Drop for Spare {
    fn drop(&mut self) {
        if let Some(setup) = self.setup.take() {
            let _ = setup.join();
        }
    }
}

fn prepare(spec: &V) {
    let Ok(mut slot) = SPARE.try_lock() else {
        return;
    };
    if slot.is_none() && !crate::stopping() {
        let blank = spec.clone();
        *slot = Some(Spare {
            spec: spec.clone(),
            since: Instant::now(),
            setup: Some(std::thread::spawn(move || {
                analyst::Sandbox::prepare_project(&blank, agent::PROMPT)
            })),
        });
    }
}

// A keystroke can start a disposable local workspace. The browser sends no
// text, project ID or history. Never start the model or fetch data here.
pub(super) fn anticipate(data: &V) -> Result<V> {
    let profile = profile()?;
    let model = crate::team::chat(&profile)?;
    ensure!(
        data == &json!({"model":model}),
        "Chat model changed. Reload before sending."
    );
    let spec = analyst::selected_model(model, None)?;
    ensure!(
        spec["backend"] == "llama-server" && spec["installed"] == true,
        "Local chat unavailable"
    );
    if let Ok(_session) = SESSION.try_lock() {
        prepare(&spec);
    }
    Ok(json!({}))
}

fn workspace(spec: &V) -> Result<analyst::Sandbox> {
    let spare = SPARE.lock().unwrap().take();
    if let Some(mut spare) = spare
        && spare.spec == *spec
        && spare.since.elapsed() < PREPARED_TTL
        && let Some(setup) = spare.setup.take()
        && let Ok(Ok(sb)) = setup.join()
    {
        return Ok(sb);
    }
    analyst::Sandbox::prepare_project(spec, agent::PROMPT)
}

pub(super) fn evict_idle() {
    let expired = SPARE
        .try_lock()
        .ok()
        .and_then(|mut slot| slot.take_if(|s| s.since.elapsed() >= PREPARED_TTL));
    drop(expired);
    if let Ok(mut slot) = SESSION.try_lock()
        && slot
            .as_ref()
            .is_some_and(|m| m.last_used.elapsed() >= Duration::from_secs(120))
    {
        slot.take();
    }
}

pub(super) fn shutdown() {
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).take();
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).take();
}

fn resolve(data: &V) -> Result<(Question, crate::mandates::Mandate)> {
    let input: Question = serde_json::from_value(data.clone())?;
    let profile = profile()?;
    ensure!(
        crate::team::chat(&profile)? == input.model,
        "Chat model changed. Reload before sending."
    );
    let project = crate::mandates::load()?
        .into_iter()
        .find(|m| m.id == input.id && m.revision() == input.revision)
        .context("Project changed. Reload before sending.")?;
    let question = input.question.trim();
    ensure!(
        !question.is_empty() && question.len() <= 4096,
        "Use 1 to 4096 bytes for your question."
    );
    ensure!(input.history.len() <= 6, "Too many previous messages.");
    Ok((input, project))
}

pub(super) type Events = Arc<dyn Fn(&'static str, &[String], &str) + Send + Sync>;

pub(super) fn answer(data: &V, events: Events) -> Result<V> {
    // Leave blocking workers available for status, edits and stop requests.
    let mut slot = SESSION
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Another answer is in progress. Try again shortly."))?;
    let (input, project) = resolve(data)?;
    // Validate the route and question before making any external request.
    let spec = analyst::selected_model(&input.model, input.region.as_deref())?;
    let managed = spec["backend"] == "llama-server";
    ensure!(
        !managed || spec["installed"] == true,
        "Install the selected chat model before sending."
    );
    let cached = slot
        .take()
        .filter(|m| managed && m.id == input.model && input.region.is_none());
    // The broker cannot send any data until the full capture has settled.
    events("starting", &[], "");
    let (model, sandbox, capture) = std::thread::scope(|scope| -> Result<_> {
        let setup = scope.spawn(|| {
            let result = workspace(&spec);
            if result.is_ok() {
                events("workspace", &[], "");
            }
            result
        });
        let load = scope.spawn(|| {
            let loaded = match cached {
                Some(m) => Ok(m.model),
                None => analyst::Analyst::new(&input.model, input.region.as_deref()),
            };
            if loaded.is_ok() {
                events("model", &[], "");
            }
            loaded
        });
        let capture = (!project.settings.unconfigured())
            .then(|| market::load(&project, &events))
            .transpose();
        match &capture {
            Ok(Some(r)) => events("snapshot", &r.sources, ""),
            Err(_) => events("unavailable", &[], ""),
            _ => events("context", &[], ""),
        }
        let model = load
            .join()
            .map_err(|_| anyhow::anyhow!("Chat model startup failed"))?;
        let sandbox = setup
            .join()
            .map_err(|_| anyhow::anyhow!("Project workspace startup failed"))?;
        if (model.is_err() || sandbox.is_err())
            && let Err(e) = capture
        {
            return Err(e);
        }
        Ok((model?, sandbox?, capture))
    })?;
    // The guest timeout starts at preparation, before public collection.
    // A slow full snapshot may have consumed the waiting turn's budget.
    // Replace only a blank session, never replay a submitted model request.
    let sandbox = if sandbox.preparation_expired(PREPARED_TTL) {
        drop(sandbox);
        analyst::Sandbox::create()?
    } else {
        sandbox
    };
    // Overlap a single blank follow-up with the current OpenClaw startup.
    // It can also handle a format retry without reusing the failed session.
    if managed {
        prepare(&spec);
    }
    let progress = Arc::new(move |phase, text: &str| events(phase, &[], text));
    let response = agent::run(&model, sandbox, &input, &project, &spec, capture, progress);
    if managed {
        *slot = Some(Warm {
            id: input.model,
            model,
            last_used: Instant::now(),
        });
    }
    response
}

#[test]
fn project_context_excludes_disabled_tickers_and_supplemental_feeds() -> Result<()> {
    let mut project = crate::mandates::Mandate {
        id: "one".into(),
        name: "Watch".into(),
        built_in: false,
        starter: None,
        agent: None,
        enabled: false,
        settings: Settings::defaults()?,
        question: "Check the markets.".into(),
    };
    project.settings.stocks = vec!["NVDA".into()];
    project.settings.commodities = vec!["GC=F".into()];
    project.settings.extras = vec!["reference".into(), "books".into(), "macro".into()];
    for (market, stocks, commodities, feeds) in [
        ("stocks", json!(["NVDA"]), json!([]), json!(["macro"])),
        (
            "commodities",
            json!([]),
            json!(["GC=F"]),
            json!(["reference", "macro"]),
        ),
    ] {
        project.settings.markets = vec![market.into()];
        let input: Question = serde_json::from_value(json!({
            "id":project.id, "revision":project.revision(), "model":"test",
            "question":"What feeds are active?", "history":[]
        }))?;
        let info = context(&input, &project, &V::Null, &V::Null);
        assert_eq!(info["stocks"], stocks);
        assert_eq!(info["commodities"], commodities);
        assert_eq!(info["feeds"], feeds);
    }
    Ok(())
}

#[test]
fn conversation_includes_only_matching_evidence_and_plain_turns() -> Result<()> {
    let project = crate::mandates::Mandate {
        id: "one".into(),
        name: "Watch".into(),
        built_in: false,
        starter: None,
        agent: None,
        enabled: false,
        settings: Settings::defaults()?,
        question: "Compare the two funds.".into(),
    };
    let input: Question = serde_json::from_value(json!({
        "id":"one", "revision":project.revision(), "model":"test", "question":"What changed?",
        "history":[{"question":"Earlier", "answer":"Previous reply"}]
    }))?;
    let run = json!({"revision":"old","status":"outdated"});
    let mut card = json!({"mandate_id":"two","mandate_revision":input.revision,"analyst_summary":"private finding"});
    let system = context(&input, &project, &run, &card).to_string();
    assert!(system.contains(&project.question));
    assert!(!system.contains("outdated") && !system.contains("private finding"));
    assert_eq!(
        json!(input.history)[0],
        json!({"question":"Earlier","answer":"Previous reply"})
    );
    card["mandate_id"] = json!("one");
    card["card_id"] = json!("card-synthetic");
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    save_json(root.join("cards/card-synthetic.json"), &card)?;
    save_json(
        root.join("audit/mandates")
            .join(format!("{}.json", digest(&input.id))),
        &card["card_id"],
    )?;
    assert!(saved_finding(root, &input, false).is_null());
    assert_eq!(saved_finding(root, &input, true), card);
    assert!(
        context(&input, &project, &run, &card)
            .to_string()
            .contains("private finding")
    );
    Ok(())
}
