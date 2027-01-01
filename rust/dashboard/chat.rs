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
    let mut context = json!({
        "project": project.name, "instructions": project.question,
        "schedule_enabled": project.enabled, "interval_seconds": project.settings.interval,
        "markets": project.settings.markets, "stocks": project.settings.stocks,
        "commodities": project.settings.commodities, "feeds": project.settings.extras,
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

pub(super) fn evict_idle() {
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

pub(super) fn answer(data: &V) -> Result<V> {
    // Leave blocking workers available for status, edits and stop requests.
    let mut slot = SESSION
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Another answer is in progress. Try again shortly."))?;
    let (input, project) = resolve(data)?;
    // Validate the route and question before making any external request.
    analyst::validate_route(&input.model, input.region.as_deref())?;
    let spec = &analyst::models()?[&input.model];
    let managed = spec["backend"] == "llama-server";
    ensure!(
        !managed || spec["installed"] == true,
        "Install the selected chat model before sending."
    );
    let cached = slot
        .take()
        .filter(|m| managed && m.id == input.model && input.region.is_none());
    // Only the public collector and local runtime startup can overlap.
    // Frozen inputs are staged after collection, before the OpenClaw turn.
    let (model, sandbox, capture) = std::thread::scope(|scope| -> Result<_> {
        let setup = scope.spawn(analyst::Sandbox::create);
        let load = scope.spawn(|| match cached {
            Some(m) => Ok(m.model),
            None => analyst::Analyst::new(&input.model, input.region.as_deref()),
        });
        let capture = (!project.settings.unconfigured())
            .then(|| market::load(&project))
            .transpose();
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
    let response = agent::run(&model, sandbox, &input, &project, managed, capture);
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
fn conversation_includes_only_matching_evidence_and_plain_turns() -> Result<()> {
    let project = crate::mandates::Mandate {
        id: "one".into(),
        name: "Watch".into(),
        built_in: false,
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
