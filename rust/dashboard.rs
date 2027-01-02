mod chat;
pub(crate) use chat::save_briefing;
mod comparison;
mod filters;
pub(crate) use filters::overview as review_overview;
mod findings;
pub(crate) mod reports;
mod workflow_runs;
use crate::{read_json, research::validation, state};
use anyhow::{Result, ensure};
use serde_json::Value as V;
fn recent_cards(root: &std::path::Path) -> Result<Vec<PathBuf>> {
    let dir = root.join("cards");
    if !dir.try_exists()? || !dir.symlink_metadata()?.is_dir() {
        return Ok(vec![]);
    }
    let mut paths = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| !p.is_symlink() && p.extension().is_some_and(|v| v == "json"))
        .collect::<Vec<_>>();
    paths.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    paths.truncate(100);
    Ok(paths)
}
fn cards() -> Result<Vec<V>> {
    let root = state();
    let cards = recent_cards(&root)?
        .iter()
        .filter_map(|p| reports::saved_card(&root, p.file_stem()?.to_str()?).map(|(c, _)| c))
        .collect::<Vec<_>>();
    Ok(cards)
}
fn rank(cards: &mut Vec<V>, limit: usize) {
    let mut seen = std::collections::HashSet::new();
    cards.retain(|c| observation_key(c).is_none_or(|k| seen.insert(k)));
    cards.sort_by(|a, b| {
        degraded(a)
            .cmp(&degraded(b))
            .then_with(|| score(b).total_cmp(&score(a)))
    });
    cards.truncate(limit);
}
fn degraded(c: &V) -> bool {
    c["alpha_metrics"]["evidence_incomplete"] == true
        || c["verdict"] == "INSUFFICIENT_EVIDENCE"
        || c["rejected_by_validator"] == true
        || c["sandbox_checks_matched"] == false
}
fn observation_key(c: &V) -> Option<(String, String, i64)> {
    if c["source_mode"] != "live-openshell-a" {
        return None;
    }
    let top = &c["alpha_metrics"]["ranked_universe"][0];
    Some((
        c["mandate_id"].as_str()?.to_owned(),
        top["symbol"].as_str()?.to_owned(),
        top["observed_ts"].as_i64()?,
    ))
}
fn fresh_lead(c: &V, clock: i64, max_age: i64) -> bool {
    if degraded(c) {
        return false;
    }
    let observed = c["alpha_metrics"]["ranked_universe"][0]["observed_ts"]
        .as_i64()
        .or_else(|| {
            chrono::DateTime::parse_from_rfc3339(c["observed_utc"].as_str()?)
                .ok()
                .map(|t| t.timestamp())
        });
    observed.is_some_and(|t| (0..=max_age).contains(&clock.saturating_sub(t)))
}

fn score(c: &V) -> f64 {
    c["alpha_metrics"]["alpha_score"]
        .as_f64()
        .unwrap_or_default()
}
fn txt(v: &V) -> &str {
    v.as_str().unwrap_or("—")
}
pub fn run(terminal: bool, limit: usize, port: u16, preview: bool) -> Result<()> {
    if !terminal {
        return serve(port, limit, preview);
    }
    let mut cards = cards()?;
    rank(&mut cards, limit);
    for c in cards {
        println!(
            "{:>5.1}   {:<18} {:<24} {}",
            score(&c),
            txt(&c["verdict"]),
            txt(&c["alpha_metrics"]["instrument"]),
            txt(&c["analyst_summary"])
        )
    }
    Ok(())
}

use crate::{analyst, digest, home, now, plan::Settings, profile, save_json};
use anyhow::Context;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, Response,
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::json;
use std::{
    borrow::Cow,
    fs,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

static SUMMARY_GEN: AtomicU64 = AtomicU64::new(0);

// Only an explicitly started preview accepts refreshes. Use the saved public
// plan exclusively. No model, validation, retention changes or alert delivery.
static PREVIEW: Mutex<Option<&'static str>> = Mutex::new(None);

fn refresh_quotes() -> Result<()> {
    let mut status = PREVIEW.lock().unwrap();
    ensure!(
        status.is_some(),
        "Start the dashboard with --preview to refresh quotes."
    );
    ensure!(*status != Some("collecting"), "Already fetching quotes.");
    let plan = crate::mandates::load()?
        .into_iter()
        .find(|m| m.id == crate::mandates::PRIMARY && m.enabled)
        .context("The preview project is paused or no longer exists.")?
        .settings
        .plan("", true)?;
    *status = Some("collecting");
    std::thread::spawn(move || {
        let result = crate::collection::live(&plan, false);
        let next = match result {
            Ok(_) => "ready",
            Err(e) => {
                eprintln!("Quote collection failed. {e}");
                "failed"
            }
        };
        *PREVIEW.lock().unwrap() = Some(next);
    });
    Ok(())
}

fn cached_ttl(
    cache: &Mutex<Option<(Instant, V)>>,
    ttl: Duration,
    load: impl FnOnce() -> Result<V>,
) -> Result<V> {
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, val)) = guard.as_ref()
            && at.elapsed() < ttl
        {
            return Ok(val.clone());
        }
    }
    let fresh = load()?;
    *cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), fresh.clone()));
    Ok(fresh)
}

#[test]
fn cached_ttl_reuses_value_within_ttl_and_refreshes_after_expiry() -> Result<()> {
    let cache = Mutex::new(None);
    let mut calls = 0;
    let first = cached_ttl(&cache, Duration::from_secs(60), || {
        calls += 1;
        Ok(json!({"call": calls}))
    })?;
    let second = cached_ttl(&cache, Duration::from_secs(60), || {
        calls += 1;
        Ok(json!({"call": calls}))
    })?;
    assert_eq!(first, json!({"call": 1}));
    assert_eq!(second, json!({"call": 1}));
    assert_eq!(calls, 1);

    let refreshed = cached_ttl(&cache, Duration::ZERO, || {
        calls += 1;
        Ok(json!({"call": calls}))
    })?;
    assert_eq!(refreshed, json!({"call": 2}));
    assert_eq!(calls, 2);
    Ok(())
}

fn cached_resources() -> Result<V> {
    static CACHE: Mutex<Option<(Instant, V)>> = Mutex::new(None);
    cached_ttl(&CACHE, Duration::from_secs(3), analyst::resources)
}

fn cached_models() -> Result<V> {
    static CACHE: Mutex<Option<(Instant, V)>> = Mutex::new(None);
    cached_ttl(&CACHE, Duration::from_secs(3), analyst::models)
}

fn summary_bytes(limit: usize) -> Result<Vec<u8>> {
    struct Entry {
        generation: u64,
        activity_key: String,
        limit: usize,
        at: Instant,
        bytes: Vec<u8>,
    }
    static CACHE: Mutex<Option<Entry>> = Mutex::new(None);
    let generation = SUMMARY_GEN.load(Ordering::Acquire);
    let act = activity()?;
    let activity_key = serde_json::to_string(&act)?;
    {
        let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = guard.as_ref()
            && e.generation == generation
            && e.activity_key == activity_key
            && e.limit == limit
            && e.at.elapsed() < Duration::from_secs(2)
        {
            return Ok(e.bytes.clone());
        }
    }
    let bytes = serde_json::to_vec(&summary(limit, act)?)?;
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Entry {
        generation,
        activity_key,
        limit,
        at: Instant::now(),
        bytes: bytes.clone(),
    });
    Ok(bytes)
}
fn latest(path: PathBuf) -> V {
    let Ok(mut file) = fs::File::open(path) else {
        return V::Null;
    };
    let mut s = String::new();
    let _ = file.seek(SeekFrom::End(-65536));
    let _ = file.read_to_string(&mut s);
    s.lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok())
        .unwrap_or_default()
}
fn activity() -> Result<V> {
    let active = crate::activity::snapshot(&state().join("activity"))?;
    let times = [
        "cards",
        "delivery",
        "audit/collector_requests.jsonl",
        "audit/dex_alerts.jsonl",
        "audit/auto_swarm.json",
        "audit/watch_soak.json",
        "audit/mandates",
        "audit/runs",
        "schedule.json",
        "watch-next.json",
        "research-mode.json",
        "research-hours.json",
        "memory/settlements.jsonl",
        "../profile.json",
        "../collection.json",
        "../mandates.json",
    ]
    .map(|p| {
        fs::metadata(state().join(p))
            .and_then(|m| m.modified())
            .ok()
    });
    let preview = *PREVIEW.lock().unwrap();
    let research = crate::control::status()?;
    let timing = (
        &research["watching"],
        &research["scheduled"],
        &research["hours"],
    );
    Ok(
        json!({"preview":preview,"scans":active.scans,"study":active.study,"collecting":active.collectors > 0,
        "collectors":active.collectors,"jobs":active.jobs,"chat_busy":chat::busy(),
        "revision":digest(format!("{times:?}{preview:?}{timing:?}")),
        "research":research}),
    )
}
// Only project public quote fields from a matching live capture. Neither a
// replay nor a missing/expired snapshot should be advertised as a live feed.
fn first_quotes(staged: &std::path::Path, last: &V) -> Option<V> {
    let request = &last["request_descriptor"];
    if request["source_mode"] != "live-openshell-a" || !last["request_capture"].is_object() {
        return None;
    }
    let snapshot = findings::snapshot(
        staged,
        &json!({
            "snapshot_id": last["snapshot_id"], "block": request["block_or_ts"],
            "source_mode":"live-openshell-a"
        }),
    )?;
    let mut prices = vec![];
    if let Some(price) = snapshot["deterministic_calc"]["eth_usd_mid"].as_f64() {
        prices
            .push(json!({"symbol":"ETH / USD mid","price":price,"time":snapshot["observed_utc"]}));
    }
    for item in snapshot["instruments"].as_array().into_iter().flatten() {
        if prices.len() >= 4 {
            break;
        }
        if let (Some(symbol), Some(price), Some(ts)) = (
            item["symbol"].as_str(),
            item["price"].as_f64(),
            item["observed_ts"].as_i64(),
        ) && let Some(time) = chrono::DateTime::from_timestamp(ts, 0)
        {
            prices.push(json!({"symbol":symbol,"price":price,"currency":item["currency"],"time":time.to_rfc3339()}));
        }
    }
    (!prices.is_empty()).then(|| json!(prices))
}

fn provider_notice(m: &crate::mandates::Mandate, bundle: &V) -> String {
    use html_escape::encode_text as escape;
    let mut html = format!(
        r#"<article class="provider-results"><b>{} · Provider readings</b><small>{}</small>"#,
        escape(&m.name),
        escape(txt(&bundle["observed_utc"]))
    );
    for (i, plugin) in m.settings.plugins.iter().enumerate() {
        let data = &bundle["supplement"][format!("plugin_{i}")]["data"];
        let status = if data["unavailable"] == true || data["untrusted"] != true {
            "Unavailable"
        } else if data["truncated"] == true {
            "Sample"
        } else {
            "Received"
        };
        let params = if plugin.params.is_empty() {
            String::new()
        } else {
            json!(plugin.params).to_string()
        };
        let value = serde_json::to_string_pretty(&data["value"]).unwrap_or_default();
        html.push_str(&format!(
            r#"<details data-key="{}-{i}"><summary>{}.{} {} · {status}</summary><pre>{}</pre></details>"#,
            crate::digest(&m.id),
            escape(&plugin.provider),
            escape(&plugin.action),
            escape(&params),
            escape(if data["untrusted"] == true {
                value.as_str()
            } else {
                "No reading returned."
            })
        ));
    }
    html.push_str("</article>");
    html
}

fn summary(limit: usize, act: V) -> Result<V> {
    let mut cards = cards()?;
    let roster = crate::mandates::load()?;
    // A low-scoring or rejected finding can be absent from the ranked list.
    // Still show its delivery decision for the exact saved mandate.
    let mut checks = json!({});
    let mut runs = json!({});
    let mut latest_cards = vec![];
    let mut notices = String::new();
    let mut readings = serde_json::Map::new();
    for m in &roster {
        let revision = m.revision();
        if let Ok(run) = read_json(
            state()
                .join("audit/runs")
                .join(format!("{}.json", crate::digest(&m.id))),
        ) && run["revision"] == revision
        {
            runs[&m.id] = run;
        }
        if m.settings.briefing && !m.settings.model_free() && !m.settings.market_insights() {
            if let Some((brief, _)) = reports::document(
                &state().join("briefings"),
                &format!("{}.json", digest(&m.id)),
            ) && brief["revision"] == revision
            {
                let esc = |s: &str| html_escape::encode_text(s).into_owned();
                let sources = crate::rows(&brief["sources"])
                    .iter()
                    .map(|v| esc(txt(v)))
                    .collect::<Vec<_>>()
                    .join("<br>");
                readings.insert(m.id.clone(),V::String(format!(r#"<article class="empty"><div><b>{}</b><small>{}</small><p>{}</p><small>{sources}</small></div></article>"#,
                    esc(&m.name),esc(txt(&brief["created"])),esc(txt(&brief["answer"])).replace('\n',"<br>"))));
            }
            continue;
        }
        if m.enabled
            && !m.settings.plugins.is_empty()
            && let Some(id) = runs[&m.id]["snapshot_id"].as_str()
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && let Ok(bundle) = read_json(state().join("staged").join(format!("{id}.json")))
        {
            readings.insert(m.id.clone(), json!(provider_notice(m, &bundle)));
            if m.settings.markets.is_empty() {
                continue;
            }
        }
        if m.enabled && m.settings.market_insights() {
            let run = &runs[&m.id];
            let status = if let Some(received) = run["market_insights"]["received"].as_u64() {
                format!("{received} markets with readings · {}", txt(&run["time"]))
            } else {
                run["status"]
                    .as_str()
                    .unwrap_or("Waiting for the first scan")
                    .to_owned()
            };
            readings.insert(m.id.clone(),json!(format!(r#"<article class="empty"><div><b>{}</b><p>{}</p><a class="report-link" href="/market-insights/{}">Open Market Insights →</a></div></article>"#,
                html_escape::encode_text(&m.name),html_escape::encode_text(&status),crate::digest(&m.id))));
            continue;
        }
        if m.enabled
            && m.settings.extras.iter().any(|e| e == "event-moves")
            && let Some(stats) = runs[&m.id]["event_moves"].as_object()
        {
            let run = &runs[&m.id];
            let count = |key: &str| stats.get(key).and_then(V::as_u64).unwrap_or(0);
            let mut details = String::new();
            if let Some(summary) =
                crate::movements::news_summary(&run["event_moves"]["news_coverage"])
            {
                details.push_str(&format!("<p>{summary}</p>"));
            }
            if count("triggered") > 0
                && let Some(id) = run["snapshot_id"].as_str().filter(|id| {
                    id.starts_with("events-rust-")
                        && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
                && let Ok(record) = read_json(
                    state()
                        .join("event-moves")
                        .join(crate::digest(&m.id))
                        .join(format!("{id}.json")),
                )
                && record["revision"] == revision
            {
                details.push_str("<details><summary>View price changes</summary>");
                for item in record["moves"].as_array().into_iter().flatten() {
                    let safe = html_escape::encode_text(txt(&item["line"]));
                    details.push_str(&format!("<p>{}</p>", safe.replace('\n', "<br>")));
                }
                details.push_str("</details>");
            }
            readings.insert(m.id.clone(),V::String(format!(r#"<article class="empty"><div><b>{} · {}</b><p>{} Polymarket and {} Kalshi prices · {} compared · {} qualified · {} below $100 on at least one side · {} books unavailable · {} stale or unverified Kalshi moves · {} messages sent</p><small>{}</small>{details}</div></article>"#,
                html_escape::encode_text(&m.name),html_escape::encode_text(txt(&run["status"])),
                count("polymarket"),count("kalshi"),count("compared"),count("triggered"),count("thin"),count("depth_unavailable"),count("unverified_trades"),count("sent"),
                html_escape::encode_text(txt(&run["time"])))));
            continue;
        }
        let recent = cards
            .iter()
            .find(|c| c["mandate_id"] == m.id && c["mandate_revision"] == revision);
        let indexed;
        let last = if recent.is_some() {
            recent
        } else {
            indexed = reports::latest_for_mandate(&state(), &m.id, &revision);
            indexed.as_ref()
        };
        // Existing installations may have older cards that scored a previous close.
        // Recheck timestamps only for the live display, never edit those cards.
        if m.enabled
            && runs[&m.id]["status"] == "Completed"
            && let Some(card) = last
            && runs[&m.id]["card_id"] == card["card_id"]
            && let Some(b) = findings::snapshot(&state().join("staged"), card)
            && let Some(gap) = crate::scan::prices::gap(&m.settings.plan("", false)?, &b, now())
        {
            for k in [
                "status",
                "closed",
                "stale",
                "missing",
                "oldest_quote",
                "verdict",
            ] {
                runs[&m.id][k] = gap[k].clone();
            }
        }
        if m.enabled
            && !runs[&m.id].is_null()
            && runs[&m.id]["status"] != "Completed"
            && runs[&m.id]["last_fresh_card"].is_null()
        {
            let plan = m.settings.plan("", false)?;
            let mut cursor = last.cloned();
            let history = filters::History::default();
            for _ in 0..64 {
                let Some(card) = cursor else { break };
                if card["source_mode"] == "live-openshell-a"
                    && card["sandbox_checks_matched"] == true
                    && card["rejected_by_validator"] == false
                    && let Some(b) = findings::snapshot(&state().join("staged"), &card)
                    && let Some(clock) = card["first_seen_utc"]
                        .as_str()
                        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    && crate::scan::prices::gap(&plan, &b, clock.timestamp()).is_none()
                {
                    runs[&m.id]["last_fresh_card"] = card["card_id"].clone();
                    runs[&m.id]["last_fresh"] = card["created_utc"].clone();
                    break;
                }
                cursor = history.previous(&state(), &card);
            }
        }
        let run = &runs[&m.id];
        if m.enabled && !run.is_null() && run["status"] != "Completed" {
            let status = txt(&run["status"]);
            let explanation = match status {
                "Stale prices" | "Missing prices" | "Waiting for market" => {
                    "Insufficient evidence. Waiting for fresh quotes."
                }
                "Deferred" => "Analysis deferred until resources are available.",
                _ => "No new decision. See Activity for details.",
            };
            let mut last = String::new();
            if let Some(id) = run["last_fresh_card"].as_str()
                && reports::card_id(id)
                && let Some((c, _)) = reports::saved_card(&state(), id)
                && c["mandate_id"] == m.id
                && c["mandate_revision"] == revision
            {
                last = format!(
                    r##"<a class="report-link" href="#/reports/{id}">Last decision with fresh prices · {}</a>"##,
                    html_escape::encode_text(txt(&c["created_utc"]))
                );
            }
            notices.push_str(&format!(r#"<article class="empty"><div><b>{} · {}</b><p>{explanation}</p>{last}</div></article>"#,html_escape::encode_text(&m.name),html_escape::encode_text(status)));
            continue;
        }
        if let Some(c) = last {
            if m.enabled {
                latest_cards.push(c.clone());
            }
            let id = txt(&c["card_id"]);
            let delivery = reports::delivery(&state(), id).unwrap_or_default();
            checks[&m.id] = json!({"id":id,"time":c["created_utc"],"verdict":c["verdict"],
                "reason":delivery["reason"],"sent":delivery["sent"],"stage":delivery["dex_screen"]["stage"]});
        }
    }
    // Give each active question space even if another mandate generated
    // the last 100 cards. Keep offline examples for a fresh installation.
    if cards.iter().any(|c| c["mandate_id"].is_string())
        || !latest_cards.is_empty()
        || !notices.is_empty()
        || !readings.is_empty()
    {
        cards = latest_cards;
    }
    rank(&mut cards, limit);
    let staged = state().join("staged");
    let history = filters::History::default();
    let mut html = cards
        .iter()
        .map(|card| findings::render(card, &staged, &history))
        .collect::<String>();
    html.push_str(&notices);
    // Keep historical reviews separate from current decisions, counts and live leads.
    let (filters, latest_review) = filters::overview(&state(), &roster)?;
    let saved_review = if cards.is_empty() {
        latest_review
            .and_then(|id| reports::saved_card(&state(), &id))
            .filter(|(card, _)| card["verdict"] == "REVIEW")
            .map(|(card, _)| findings::render(&card, &staged, &history))
    } else {
        None
    };
    let p = if home().join("profile.json").exists() {
        profile()?
    } else {
        V::Null
    };
    let primary = roster.iter().find(|m| m.id == crate::mandates::PRIMARY);
    let settings = primary.map(|m| &m.settings);
    let upcoming = crate::scan::schedule::forecast::estimates(&roster, &act["research"]);
    let mandates = roster
        .iter()
        .map(|m| {
            let mut view = m.view();
            if let Some(time) = upcoming.get(&m.id) {
                // Ship the host offset for this occurrence, even across a DST change.
                view["next_run"] = json!(time.to_rfc3339_opts(chrono::SecondsFormat::Secs, false));
            }
            view
        })
        .collect::<Vec<_>>();
    let last = latest(state().join("audit/collector_requests.jsonl"));
    let quotes = (cards.is_empty() || !act["preview"].is_null())
        .then(|| first_quotes(&staged, &last))
        .flatten();
    let dex = latest(state().join("audit/dex_alerts.jsonl"));
    let swarm = read_json(state().join("audit/auto_swarm.json")).unwrap_or_default();
    let watch = read_json(state().join("audit/watch_soak.json")).unwrap_or_default();
    let mem = latest(state().join("memory/settlements.jsonl"));
    let models = cached_models()?;
    let research_model = crate::team::Role::Research.model(&p).ok();
    let resources = analyst::for_model(
        cached_resources()?,
        &models[research_model.unwrap_or_default()],
    );
    let models: Vec<_> = models
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .map(
            |m| json!({"id":m["id"],"name":m["display_name"],"role":m["role"],"backend":m["backend"],"installed":m["installed"]}),
        )
        .collect();
    let lead = cards
        .iter()
        .filter(|c| {
            c["source_mode"] == "live-openshell-a"
                && c["verdict"] == "REVIEW"
                && c["mandate_id"].as_str().is_some_and(|id| {
                    checks[id]["id"] == c["card_id"]
                        && (runs[id].is_null() || runs[id]["card_id"] == c["card_id"])
                })
                && fresh_lead(
                    c,
                    crate::now(),
                    p["notifications"]["max_age_seconds"]
                        .as_i64()
                        .unwrap_or(1200),
                )
                && c["rejected_by_validator"] == false
                && c["sandbox_checks_matched"] == true
                && (c["asset_class"] != "crypto"
                    || (dex["card_id"] == c["card_id"] && dex["confirmed"] == true))
        })
        .max_by_key(|c| txt(&c["created_utc"]))
        .map(|c| txt(&c["card_id"]));
    Ok(
        json!({"activity":act,"lead":lead,"count":cards.len(),"filters":filters,"saved_review":saved_review,"html":html,"readings":readings,"settings":settings,"mandates":mandates,"mandate_checks":checks,"mandate_runs":runs,"market_telegram":crate::market_insights::telegram_enabled(&p["notifications"]),"model":crate::team::chat(&p).ok(),"research_model":research_model,"alerts":p["notifications"]["mode"],"mandate":primary.map(|m| &m.question),"last":last,"quotes":quotes,"dex":dex,"study":swarm,"watch":{"completed":watch["cycles_completed"],"failed":watch["cycles_failed"],"partial":watch["partial_cycles"]},"memory":mem,"resources":resources,"models":models}),
    )
}
fn update(path: &str, data: &V) -> Result<V> {
    if path == "/api/files" {
        return crate::files::api(data);
    }
    if path == "/api/refresh-quotes" {
        ensure!(
            data == &json!({}),
            "Refresh uses only the saved public feeds."
        );
        refresh_quotes()?;
        return activity();
    }
    if path == "/api/team" {
        return crate::team::update(data);
    }
    if path == "/api/alerts" {
        return crate::decisions::telegram::update(data);
    }
    if path == "/api/validation" {
        return validation::start(data);
    }
    if path == "/api/validation/mandate" {
        return validation::save_mandate(data);
    }
    if path == "/api/research" {
        crate::control::change(data)?;
        return activity();
    }
    if path == "/api/workflow" {
        // Preview the saved project, including paused ones, without waking a
        // model, collecting data or sending the instructions back in the URL.
        let m = crate::mandates::load()?
            .into_iter()
            .find(|m| data["id"] == m.id && data["revision"] == m.revision())
            .context("Project changed. Reopen the workflow.")?;
        return Ok(json!({
            "needs": crate::evidence::requirements(&m.question),
            "communication": crate::attention::project_plan(&m)
        }));
    }
    if path == "/api/evidence" {
        return evidence_preview(data);
    }
    if path == "/api/mandates" {
        return crate::mandates::save(data);
    }
    if path == "/api/schedules" {
        return chat::confirm(data);
    }
    if path == "/api/mandate" {
        let _lock = crate::mandates::lock()?;
        let mut p = profile()?;
        let text = data["mandate"]
            .as_str()
            .context("Missing instructions")?
            .trim();
        ensure!(
            !text.is_empty() && text.len() <= 4096,
            "Write between 1 and 4096 bytes of instructions."
        );
        ensure!(
            p["mandate_deleted"] != true && p["research_mandate"] == data["previous"],
            "Instructions changed. Reload before editing."
        );
        p["research_mandate"] = json!(text);
        save_json(home().join("profile.json"), &p)?;
        return Ok(json!({"mandate":text}));
    }
    let settings: Settings = serde_json::from_value(data["settings"].clone())?;
    let plan = settings.plan("", true)?;
    crate::sources::scheduled::check_access(&plan.plugins)?;
    if path == "/api/collection" {
        let _lock = crate::mandates::lock()?;
        ensure!(
            (!home().join("profile.json").try_exists()? || profile()?["mandate_deleted"] != true)
                && serde_json::to_value(Settings::load()?)? == data["previous"],
            "Settings changed. Reload before editing."
        );
        settings.save()?;
    }
    Ok(json!({"settings":settings,"plan":plan,"ts":now()}))
}
mod stream;
struct Reply {
    events: Option<stream::ChatBody>,
    mime: &'static str,
    body: Cow<'static, [u8]>,
    cache_control: &'static str,
}
impl Reply {
    fn dynamic(mime: &'static str, body: Vec<u8>) -> Self {
        Self {
            mime,
            events: None,
            body: Cow::Owned(body),
            cache_control: "no-store",
        }
    }
    fn asset(mime: &'static str, body: &'static [u8]) -> Self {
        let cache_control = if mime.starts_with("font/") || mime.starts_with("image/") {
            "private, max-age=300"
        } else {
            "no-store"
        };
        Self {
            mime,
            events: None,
            body: Cow::Borrowed(body),
            cache_control,
        }
    }
}
struct HttpError {
    status: u16,
    message: String,
    expired_session: bool,
}
impl HttpError {
    fn new(status: u16, msg: impl Into<String>) -> Self {
        Self {
            status,
            message: msg.into(),
            expired_session: false,
        }
    }
}
impl From<anyhow::Error> for HttpError {
    fn from(err: anyhow::Error) -> Self {
        Self::new(400, err.to_string())
    }
}
impl From<serde_json::Error> for HttpError {
    fn from(err: serde_json::Error) -> Self {
        Self::new(400, err.to_string())
    }
}

async fn handler(
    req: Request<Incoming>,
    port: u16,
    token: Arc<String>,
    limit: usize,
) -> std::result::Result<Reply, HttpError> {
    let header = |name: &'static str| {
        req.headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    };
    let host = header("Host");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return Err(HttpError::new(400, "Invalid host"));
    }
    let path = req.uri().to_string();
    let stream = path == "/api/chat" && header("Accept") == stream::MIME;
    let body = if req.method() == Method::POST {
        let settings_form = path == "/providers"
            && header("Origin") == format!("http://{host}")
            && header("Content-Type") == "application/x-www-form-urlencoded";
        if !settings_form
            && !(matches!(
                path.as_str(),
                "/api/alerts"
                    | "/api/files"
                    | "/api/refresh-quotes"
                    | "/api/collection"
                    | "/api/preview"
                    | "/api/team"
                    | "/api/chat"
                    | "/api/chat/prepare"
                    | "/api/schedules"
                    | "/api/evidence"
                    | "/api/workflow"
                    | "/api/mandate"
                    | "/api/mandates"
                    | "/api/research"
                    | "/api/validation"
                    | "/api/validation/mandate"
            ) && header("Origin") == format!("http://{host}")
                && header("Content-Type") == "application/json")
        {
            return Err(HttpError::new(400, "Invalid local request"));
        }
        if !settings_form && header("X-EdgeForager") != token.as_str() {
            // Only this rejection happens before dispatch and is safe for
            // the file picker to retry with a fresh dashboard session.
            return Err(HttpError {
                status: 400,
                message: "Dashboard session expired. Refresh the page and try again.".into(),
                expired_session: true,
            });
        }
        let max_body = if path == "/api/files" {
            crate::files::MAX_FILE.div_ceil(3) * 4 + 2048
        } else {
            32768
        };
        if !header("Content-Length")
            .parse::<usize>()
            .is_ok_and(|n| n <= max_body)
        {
            return Err(HttpError::new(400, "Settings too large"));
        }
        let body = tokio::time::timeout(
            Duration::from_secs(10),
            Limited::new(req.into_body(), max_body).collect(),
        )
        .await
        .map_err(|_| HttpError::new(408, "Request timed out"))?
        .map_err(|_| HttpError::new(400, "Invalid request body"))?;
        Some(body.to_bytes())
    } else if req.method() == Method::GET {
        None
    } else {
        return Err(HttpError::new(405, "Invalid method"));
    };
    if stream && let Some(bytes) = body.as_ref() {
        return Ok(stream::start(serde_json::from_slice(bytes)?));
    }
    // File reads and local commands must not block the socket event loop.
    tokio::task::spawn_blocking(move || route(&path, body, &token, limit))
        .await
        .map_err(|_| HttpError::new(500, "Dashboard request failed"))?
}

fn route(
    path: &str,
    body: Option<Bytes>,
    token: &str,
    limit: usize,
) -> std::result::Result<Reply, HttpError> {
    if path == "/providers" {
        let page = crate::sources::settings(&home(), token, body.as_deref())?;
        return Ok(Reply::dynamic(
            "text/html; charset=utf-8",
            page.into_bytes(),
        ));
    }
    let json_type = "application/json; charset=utf-8";
    if let Some(body) = body {
        let data: V = serde_json::from_slice(&body)?;
        let out = match path {
            "/api/chat/prepare" => chat::anticipate(&data)?,
            "/api/chat" => chat::answer(&data, Arc::new(|_, _, _| {}))?,
            _ => {
                let result = update(path, &data)?;
                SUMMARY_GEN.fetch_add(1, Ordering::Release);
                result
            }
        };
        return Ok(Reply::dynamic(json_type, serde_json::to_vec(&out)?));
    }
    Ok(match path {
        "/" => Reply::dynamic(
            "text/html; charset=utf-8",
            include_str!("web/index.html")
                .replace(
                    "{{CLI}}",
                    if crate::live::is_installed() {
                        "edgeforager"
                    } else {
                        "./edgeforager"
                    },
                )
                .replace("{{TOKEN}}", token)
                .replace("{{SKY}}", include_str!("web/sky.html"))
                .replace("{{MO}}", include_str!("../src/assets/mo.svg"))
                .replace(
                    "{{PUBLIC_SNAPSHOT}}",
                    &crate::sources::section(&crate::home()),
                )
                .into_bytes(),
        ),
        "/Inter.woff2" => Reply::asset("font/woff2", include_bytes!("web/Inter.woff2")),
        "/Mono.woff2" => Reply::asset("font/woff2", include_bytes!("web/Mono.woff2")),
        "/Source.woff2" => Reply::asset("font/woff2", include_bytes!("web/Source.woff2")),
        "/mo-solo.png" => Reply::asset("image/png", include_bytes!("../src/assets/mo-solo.png")),
        "/style.css" => Reply::asset(
            "text/css",
            concat!(
                include_str!("web/style.css"),
                "\n",
                include_str!("web/feed-catalog.css"),
                "\n",
                include_str!("web/findings.css"),
                "\n",
                include_str!("web/swarm.css"),
                "\n",
                include_str!("web/projects.css")
            )
            .as_bytes(),
        ),
        "/validation.js" => Reply::asset("text/javascript", include_bytes!("web/validation.js")),
        "/swarm.js" => Reply::asset("text/javascript", include_bytes!("web/swarm.js")),
        "/activity.js" => Reply::asset("text/javascript", include_bytes!("web/activity.js")),
        "/research-status.js" => {
            Reply::asset("text/javascript", include_bytes!("web/research-status.js"))
        }
        "/feed-catalog.js" => {
            Reply::asset("text/javascript", include_bytes!("web/feed-catalog.js"))
        }
        "/files.js" => Reply::asset("text/javascript", include_bytes!("web/files.js")),
        "/workflow.js" => Reply::asset("text/javascript", include_bytes!("web/workflow.js")),
        "/team.js" => Reply::asset("text/javascript", include_bytes!("web/team.js")),
        "/projects.js" => Reply::asset("text/javascript", include_bytes!("web/projects.js")),
        "/schedule.js" => Reply::asset("text/javascript", include_bytes!("web/schedule.js")),
        "/app.js" => Reply::asset("text/javascript", include_bytes!("web/app.js")),
        "/timeline.js" => Reply::asset("text/javascript", include_bytes!("web/timeline.js")),
        "/reports.js" => Reply::asset("text/javascript", include_bytes!("web/reports.js")),
        p if p == "/api/reports" || p.starts_with("/api/reports/") => {
            Reply::dynamic(json_type, reports::response(p)?)
        }
        "/logo.svg" => Reply::asset(
            "image/svg+xml",
            include_bytes!("../src/assets/logo-dark.svg"),
        ),
        "/favicon.svg" => {
            Reply::asset("image/svg+xml", include_bytes!("../src/assets/favicon.svg"))
        }
        "/favicon-32.png" | "/favicon.ico" => {
            Reply::asset("image/png", include_bytes!("../src/assets/favicon-32.png"))
        }
        "/favicon-180.png" => {
            Reply::asset("image/png", include_bytes!("../src/assets/favicon-180.png"))
        }
        "/mo.js" => Reply::asset("text/javascript", include_bytes!("../src/assets/mo.js")),
        "/mo.png" => Reply::asset("image/png", include_bytes!("../src/assets/mo.png")),
        "/api/team" => Reply::dynamic(json_type, serde_json::to_vec(&crate::team::settings()?)?),
        "/api/alerts" if !home().join("profile.json").exists() => Reply::dynamic(
            json_type,
            serde_json::to_vec(&json!({"needs_profile":true}))?,
        ),
        "/api/alerts" => Reply::dynamic(
            json_type,
            serde_json::to_vec(&crate::decisions::telegram::summary()?)?,
        ),
        "/api/validation" => Reply::dynamic(json_type, serde_json::to_vec(&validation::list()?)?),
        "/mo.json" => Reply::dynamic(json_type, serde_json::to_vec(&activity()?)?),
        p if p == "/api/workflow-runs" || p.starts_with("/api/workflow-runs?") => Reply::dynamic(
            json_type,
            workflow_runs::page(&state(), p.split_once('?').map_or("", |(_, q)| q))?,
        ),
        p if p.starts_with("/api/findings?") => Reply::dynamic(
            json_type,
            filters::page(
                &state(),
                &p["/api/findings?".len()..],
                limit,
                &crate::mandates::load()?,
            )?,
        ),
        "/api/feed-catalog" => Reply::dynamic(
            json_type,
            serde_json::to_vec(&crate::sources::scheduled::catalogue()?)?,
        ),
        "/market.css" | "/market.js" => {
            let (mime, bytes) = crate::demo::asset(path).unwrap();
            Reply::asset(mime, bytes)
        }
        p if p.starts_with("/market-insights/") => Reply::dynamic(
            "text/html; charset=utf-8",
            crate::demo::page(true).into_bytes(),
        ),
        p if p.starts_with("/api/market-insights/") => {
            let (key, action) = p
                .trim_start_matches("/api/market-insights/")
                .split_once('/')
                .ok_or_else(|| HttpError::new(404, "Unknown route"))?;
            if !matches!(action, "available" | "snapshot") {
                return Err(HttpError::new(404, "Unknown route"));
            }
            Reply::dynamic(
                json_type,
                crate::market_insights::response(Some(key), action == "available")?,
            )
        }
        "/api/summary" => Reply::dynamic(json_type, summary_bytes(limit)?),
        _ => return Err(HttpError::new(404, "Unknown route")),
    })
}
async fn respond(
    req: Request<Incoming>,
    port: u16,
    token: Arc<String>,
    limit: usize,
) -> Result<Response<http_body_util::Either<Full<Bytes>, stream::ChatBody>>, http::Error> {
    let (status, reply) = match handler(req, port, token, limit).await {
        Ok(reply) => (200u16, reply),
        Err(err) => (
            err.status,
            Reply::dynamic(
                "application/json",
                serde_json::to_vec(
                    &json!({"error": err.message, "expired_session": err.expired_session}),
                )
                .unwrap_or_default(),
            ),
        ),
    };
    let bytes = match reply.body {
        Cow::Borrowed(slice) => Bytes::from_static(slice),
        Cow::Owned(vec) => Bytes::from(vec),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", reply.mime)
        .header("Cache-Control", reply.cache_control)
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", "default-src 'self'; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; style-src 'self' 'unsafe-inline'")
        .header("Referrer-Policy", "no-referrer")
        .body(match reply.events {
            Some(stream) => http_body_util::Either::Right(stream),
            None => http_body_util::Either::Left(Full::new(bytes)),
        })
}

fn serve(port: u16, limit: usize, preview: bool) -> Result<()> {
    ensure!(port > 0, "Choose a nonzero dashboard port");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(4)
        .build()?;
    let listener = runtime.block_on(tokio::net::TcpListener::bind(("127.0.0.1", port))).map_err(|e| {
        anyhow::anyhow!("Cannot open the dashboard on 127.0.0.1:{port} ({e}). Choose another port with --preview=18918 on install.sh or --port 18918 on dashboard.")
    })?;
    let token = Arc::new(uuid::Uuid::new_v4().simple().to_string());
    println!("EdgeForager dashboard · http://127.0.0.1:{port}/");
    if preview
        && crate::mandates::load()?
            .iter()
            .any(|m| m.id == crate::mandates::PRIMARY && m.enabled)
    {
        println!("Collecting public quotes. Providers can see requested symbols and topics.");
        *PREVIEW.lock().unwrap() = Some("ready");
        refresh_quotes()?;
    }
    // Browsers open several persistent connections at once. An idle socket
    // must never hold a worker while another socket waits to load a script.
    ctrlc::set_handler(|| crate::STOP.store(true, Ordering::Relaxed))?;
    let result = runtime.block_on(async {
        let mut cleanup = Instant::now();
        while !crate::stopping() {
            if cleanup.elapsed() >= Duration::from_secs(5) {
                tokio::task::spawn_blocking(chat::evict_idle);
                cleanup = Instant::now();
            }
            let Ok(connection) =
                tokio::time::timeout(Duration::from_secs(1), listener.accept()).await
            else {
                continue;
            };
            let (stream, _) = connection?;
            let _ = stream.set_nodelay(true);
            let token = token.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req| respond(req, port, token.clone(), limit));
                let _ = http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(Duration::from_secs(30))
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
        Ok(())
    });
    // Allow in-flight handlers to release the model before dropping its guard.
    drop(runtime);
    chat::shutdown();
    result
}

// At most one background inference per dashboard. Never block the HTTP
// loop or start a model on each keystroke. Results stay in memory and
// belong only to the exact saved question and selected local model.
#[derive(Default)]
struct Planning {
    key: String,
    running: bool,
    hints: V,
}
fn evidence_preview(data: &V) -> Result<V> {
    static JOB: std::sync::Mutex<Option<Planning>> = std::sync::Mutex::new(None);
    let q = data["question"]
        .as_str()
        .context("Missing question")?
        .trim();
    let settings = serde_json::from_value(data["settings"].clone())?;
    let mut result = crate::evidence::suggest(q, &settings, &V::Null)?;
    // Opening Settings outside working hours must not wake a managed model.
    if settings.market_insights()
        || settings.extras.iter().any(|e| e == "event-moves")
        || data["saved"] != true
        || crate::evidence::generic(q)
        || !crate::control::hours::open()?
    {
        return Ok(result);
    }
    let p = profile()?;
    let id = data["id"].as_str().unwrap_or(crate::mandates::PRIMARY);
    if !crate::mandates::load()?
        .iter()
        .any(|m| m.id == id && m.question == q)
    {
        return Ok(result);
    }
    let Ok(id) = crate::team::Role::Planner.model(&p) else {
        return Ok(result);
    };
    let models = crate::analyst::models()?;
    if models[id]["backend"] != "llama-server" || models[id]["installed"] != true {
        return Ok(result);
    }
    let key = digest(json!([q, id]).to_string());
    let mut guard = JOB
        .lock()
        .map_err(|_| anyhow::anyhow!("Planner lock unavailable"))?;
    let job = guard.get_or_insert_with(Planning::default);
    if job.key == key && !job.running && (job.hints.is_object() || data["retry"] != true) {
        if job.hints.is_object() {
            result = crate::evidence::suggest(q, &settings, &job.hints)?
        } else {
            result["fallback"] = json!(true)
        }
        return Ok(result);
    }
    if !job.running {
        *job = Planning {
            key,
            running: true,
            hints: V::Null,
        };
        let (id, q) = (id.to_owned(), q.to_owned());
        std::thread::spawn(move || {
            let answer = crate::analyst::Analyst::new(&id, None).and_then(|a| a.evidence_hints(&q));
            if let Ok(mut guard) = JOB.lock()
                && let Some(job) = guard.as_mut()
            {
                job.running = false;
                job.hints = answer.unwrap_or_default();
            }
        });
    }
    result["pending"] = json!(true);
    Ok(result)
}

#[test]
fn duplicate_stale_prices_cannot_displace_valid_findings() {
    let stale = json!({"source_mode":"live-openshell-a","mandate_id":"a","verdict":"INSUFFICIENT_EVIDENCE","alpha_metrics":{"alpha_score":92.0,"ranked_universe":[{"symbol":"CRWV","observed_ts":100}]}});
    let fresh = json!({"verdict":"REVIEW","alpha_metrics":{"alpha_score":50.0,"ranked_universe":[{"symbol":"ORCL","observed_ts":201}]}});
    let mut cards = vec![stale.clone(), stale.clone(), fresh.clone()];
    rank(&mut cards, 15);
    assert_eq!(cards, vec![fresh.clone(), stale.clone()]);
    assert!(!fresh_lead(&stale, 101, 20));
    assert!(fresh_lead(&fresh, 211, 20));
    assert!(!fresh_lead(&fresh, 222, 20));
}

#[test]
fn preview_only_shows_matching_live_quotes() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("sample.json");
    let mut bundle = json!({"source_mode":"live-openshell-a","block":12,"snapshot_id":"sample",
        "observed_utc":"2026-12-21T12:00:00Z","deterministic_calc":{"eth_usd_mid":12.5},
        "instruments":[{"symbol":"AMD","price":4.0,"observed_ts":12345,"name":"EXCLUDED"}]});
    let last = json!({"snapshot_id":"sample","request_descriptor":{"source_mode":"live-openshell-a","block_or_ts":12},"request_capture":{"request_count":3}});
    assert!(first_quotes(tmp.path(), &last).is_none());
    crate::save_json(&path, &bundle)?;
    let prices = first_quotes(tmp.path(), &last).unwrap();
    assert_eq!(prices[0]["price"], 12.5);
    assert_eq!(prices[1]["symbol"], "AMD");
    assert!(!prices.to_string().contains("EXCLUDED"));
    bundle["source_mode"] = json!("archive");
    crate::save_json(&path, &bundle)?;
    assert!(first_quotes(tmp.path(), &last).is_none());
    Ok(())
}
