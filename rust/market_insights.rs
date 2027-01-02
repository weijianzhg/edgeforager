//! A watch owns its collection schedule. Dashboards read one rolling snapshot
//! and run the same verification and grouping code used by the offline demo.
use crate::{digest, mandates::Mandate, now, plan::Plan, read_json, snapshots, state};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

#[derive(Deserialize, Serialize)]
struct Bar {
    t: i64,
    p: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    volume: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    slot: Option<Slot>,
}

#[derive(Deserialize, Serialize)]
struct Slot {
    count: u8,
    median: f64,
}

pub fn capture(plan: &Plan, data: &Value, id: &str) -> Result<Value> {
    let timestamp = data["collected_ts"].as_i64().context("Missing scan time")?;
    ensure!(
        (now() - 300..=now() + 5).contains(&timestamp),
        "Stale market capture"
    );
    let end = timestamp.min(now()) / 300;
    let universe: Vec<_> = plan.commodities.iter().chain(&plan.stocks).collect();
    let mut rows = Vec::new();
    for symbol in &universe {
        let Some(series) = crate::rows(&data["instruments"])
            .iter()
            .find(|v| v["symbol"] == symbol.as_str())
        else {
            continue;
        };
        let mut bars: Vec<Bar> = serde_json::from_value(series["bars"].clone())?;
        bars.retain(|b| b.t > end - 288 && b.t <= end && b.p > 0.);
        ensure!(
            bars.windows(2).all(|w| w[0].t < w[1].t)
                && bars
                    .iter()
                    .all(|b| b.slot.as_ref().is_none_or(|v| plan.same_time_history
                        && (1..=20).contains(&v.count)
                        && v.median >= 0.)),
            "Invalid market bar order"
        );
        if bars.is_empty() {
            continue;
        }
        let ticker = symbol
            .strip_suffix("-USD")
            .or_else(|| symbol.strip_suffix("=F"))
            .unwrap_or(symbol);
        rows.push(json!({"id":ticker,"bars":bars}));
    }
    ensure!(!rows.is_empty(), "No instruments returned");
    Ok(json!({
        "snapshot_id":format!("markets-{timestamp}-{id}"),
        "first_seen_utc":chrono::Utc::now().to_rfc3339(),
        "request_capture":data["request_capture"],
        "feed_errors":data["errors"],
        "snapshot":{"version":"market-alerts-v1","universe":universe,"rows":rows,"end":end,"status":"complete"}
    }))
}

fn legacy_path(m: &Mandate) -> std::path::PathBuf {
    state()
        .join("market-insights")
        .join(format!("{}.json", digest(&m.id)))
}

pub(crate) fn telegram_enabled(n: &Value) -> bool {
    n["market_insights"]
        .as_bool()
        .unwrap_or_else(|| std::env::var("EDGEFORAGER_MARKET_TELEGRAM").as_deref() == Ok("1"))
}

fn legacy(m: &Mandate) -> Option<Value> {
    let mut old = read_json(legacy_path(m)).ok()?;
    (old["revision"] == m.revision()).then(|| old["snapshot"].take())
}

fn review_path(m: &Mandate) -> std::path::PathBuf {
    state()
        .join("attention")
        .join(format!("{}.json", digest(&m.id)))
}

pub(crate) fn saved_review(m: &Mandate) -> Option<Value> {
    let path = review_path(m);
    let (saved, _) =
        crate::dashboard::reports::document(path.parent()?, path.file_name()?.to_str()?)?;
    (saved["revision"] == m.revision() && saved["epoch"] == crate::control::epoch())
        .then_some(saved)
}

pub(crate) fn saved_plan(m: &Mandate) -> Option<Value> {
    let path = review_path(m);
    let (saved, _) =
        crate::dashboard::reports::document(path.parent()?, path.file_name()?.to_str()?)?;
    (saved["revision"] == m.revision())
        .then(|| {
            saved
                .get("communication_plan")
                .filter(|v| v.is_object())
                .cloned()
        })
        .flatten()
}

pub(crate) struct Shared {
    review: bool,
    previous: HashMap<String, Arc<Value>>,
}

impl Shared {
    // One commit per successful public capture, regardless of watch count.
    pub fn save(due: &[Option<Mandate>], snapshot: &Value, review: bool) -> Result<Self> {
        let mut cache = snapshots::Batch::default();
        let mut previous = HashMap::new();
        let mut active = vec![];
        for m in due.iter().flatten() {
            if crate::mandates::current(&m.id, &m.revision())?.is_none() {
                continue;
            }
            if review && let Some(old) = cache.load(m)?.or_else(|| legacy(m).map(Arc::new)) {
                previous.insert(m.id.clone(), old);
            }
            active.push(m);
        }
        let mut tagged;
        let snapshot = if review {
            tagged = snapshot.clone();
            tagged["reviewRequested"] = json!(true);
            &tagged
        } else {
            snapshot
        };
        snapshots::publish(&active, snapshot)?;
        for m in active {
            let _ = std::fs::remove_file(legacy_path(m));
        }
        Ok(Self { previous, review })
    }

    pub fn report(
        &self,
        m: &Mandate,
        snapshot: &Value,
        analyst: Result<&mut crate::team::Session<'_>, &'static str>,
    ) -> Result<Value> {
        let count = crate::rows(&snapshot["rows"]).len();
        let requested = crate::rows(&snapshot["universe"]).len();
        let mut row = json!({"market_insights":{"received":count,"requested":requested}});
        let max_gap = (m.settings.interval.div_ceil(300) as i64 + 3).min(287);
        let end = snapshot["end"].as_i64().context("Missing market time")?;
        let previous = self.previous.get(&m.id).filter(|s| {
            s["end"]
                .as_i64()
                .is_some_and(|t| (0..=max_gap).contains(&(end - t)))
        });
        let epoch = crate::control::epoch();
        let mut reviewed = None;
        if self.review {
            let old = saved_review(m).unwrap_or_default();
            // Do not notify on the first review, after a pause, or after a
            // failed review. A fresh baseline is needed even with old quotes.
            let prior = previous.filter(|s| {
                old["unavailable"] != true && old["end"] == s["end"] && old["scans"].is_array()
            });
            let mut communication_plan = old
                .get("communication_plan")
                .filter(|v| v.is_object())
                .cloned()
                .or_else(|| saved_plan(m));
            let failure = analyst
                .as_ref()
                .err()
                .copied()
                .unwrap_or("Review unavailable");
            let result = match analyst {
                Ok(analyst) => {
                    if communication_plan.is_none()
                        && let Ok(plan) =
                            crate::attention::plan_communication(analyst, &m.question, snapshot)
                    {
                        communication_plan = Some(plan);
                    }
                    crate::attention::review_market(
                        analyst,
                        &m.question,
                        communication_plan.as_ref(),
                        prior.map(|v| v.as_ref()),
                        snapshot,
                        crate::rows(&old["scans"]),
                    )
                }
                Err(status) => Err(anyhow::anyhow!(status)),
            };
            if epoch != crate::control::epoch()
                || crate::stopping()
                || crate::mandates::current(&m.id, &m.revision())?.is_none()
            {
                return Ok(json!({"paused":true}));
            }
            let mut saved = json!({"revision":m.revision(),"epoch":epoch,"end":end});
            if let Some(plan) = communication_plan {
                saved["communication_plan"] = plan;
            }
            if let Ok(result) = result {
                saved["alerts"] = result["alerts"].clone();
                saved["scans"] = result["scans"].clone();
                if let Some(last) = crate::rows(&result["scans"]).last() {
                    row["attention"] = crate::attention::summary(last);
                }
                reviewed = Some(result);
            } else {
                // Preserve recent verified history through a temporary outage.
                for key in ["scans", "alerts"] {
                    saved[key] = Value::Array(
                        crate::rows(&old[key])
                            .iter()
                            .filter(|row| {
                                row["t"]
                                    .as_i64()
                                    .is_some_and(|t| (end - 287..=end).contains(&t))
                            })
                            .cloned()
                            .collect(),
                    );
                }
                saved["unavailable"] = json!(true);
                row["attention"] = json!({"unavailable":true});
                row["status"] = json!(failure);
            }
            crate::save_json(review_path(m), &saved)?;
            if reviewed.is_none() {
                return Ok(row);
            }
        } else {
            let _ = std::fs::remove_file(review_path(m));
        }
        if previous.is_some()
            && let Some(reviewed) = reviewed.as_ref()
            && let Err(e) = crate::decisions::market::notify(m, reviewed, &mut row, epoch)
        {
            eprintln!("Market notification failed: {e}");
            row["status"] = json!("Alert delivery incomplete");
        }
        Ok(row)
    }
}

// Use the same retention and revision projection as the watcher, without
// creating any files or locking the roster. Only a Market Insights primary
// needs its enable flag, question and name from the profile.
fn enabled(key: Option<&str>) -> Option<Mandate> {
    std::env::var_os("HOME")?;
    let path = crate::home().join("collection.json");
    let main: crate::plan::Settings = if path.try_exists().ok()? {
        crate::read_input_json(path).ok()?
    } else {
        crate::plan::Settings::defaults().ok()?
    };
    let profile = if main.market_insights() {
        read_json(crate::home().join("profile.json")).ok()?
    } else {
        Value::Null
    };
    crate::mandates::entries(&profile, main)
        .ok()?
        .into_iter()
        .find(|m| {
            m.enabled && m.settings.market_insights() && key.is_none_or(|k| digest(&m.id) == k)
        })
}

#[derive(Serialize)]
struct View<'a> {
    #[serde(flatten)]
    snapshot: &'a Value,
    #[serde(rename = "outsideHours", skip_serializing_if = "std::ops::Not::not")]
    outside_hours: bool,
    #[serde(rename = "intervalSeconds")]
    interval: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    attention: Option<Value>,
}

// Quotes are published before the model finishes. Keep earlier decisions
// visible during that interval without treating the new close as reviewed.
fn review_view(saved: Option<Value>, end: i64) -> Value {
    let Some(mut saved) = saved else {
        return json!({"pending":true});
    };
    let Some(last) = saved["end"].as_i64().filter(|&t| t <= end) else {
        return json!({"pending":true});
    };
    let mut scans = saved["scans"].take();
    if let Some(rows) = scans.as_array_mut() {
        rows.retain(|r| r["t"].as_i64().is_some_and(|t| t > end - 288 && t <= last));
    }
    if last < end {
        json!({"pending":true,"scans":scans})
    } else {
        json!({"scans":scans,"unavailable":saved["unavailable"]==true})
    }
}

fn latest(m: &Mandate, project_link: bool) -> Result<Vec<u8>> {
    // The project page can display a dated, revision-matched saved scan
    // outside working hours. A manual stop or pause still closes access.
    let active = crate::control::enabled().unwrap_or(false);
    let outside_hours = !active
        && project_link
        && crate::control::local_status()
            .is_ok_and(|s| s["mode"] == "enabled" && s["hours"]["open"] == false);
    if !active && !outside_hours {
        return Ok(serde_json::to_vec(&json!({"status":"paused"}))?);
    }
    // Recheck the pointer on every request. Reuse immutable content across
    // browser refreshes, even for watches with different scan intervals.
    static CACHE: LazyLock<Mutex<snapshots::Batch<Value>>> = LazyLock::new(Mutex::default);
    let saved = CACHE.lock().unwrap_or_else(|e| e.into_inner()).load(m)?;
    if let Some(snapshot) = saved.or_else(|| legacy(m).map(Arc::new))
        && let Some(end) = snapshot["end"].as_i64()
        && end > now() / 300 - 288
        && end <= now() / 300
    {
        return Ok(serde_json::to_vec(&View {
            snapshot: &snapshot,
            outside_hours,
            interval: m.settings.interval,
            attention: (snapshot["reviewRequested"] == true)
                .then(|| review_view(saved_review(m), end)),
        })?);
    }
    Ok(serde_json::to_vec(
        &json!({"status":if outside_hours {"paused"} else {"waiting"}}),
    )?)
}

#[test]
fn pending_review_keeps_only_past_day_of_completed_decisions() {
    let prior = json!({"t":399,"alert":[["price"]],"watch":[["volume"]]});
    let saved = json!({"end":399,"scans":[{"t":112},prior,{"t":400}],"unavailable":true});
    assert_eq!(
        review_view(Some(saved.clone()), 400),
        json!({"pending":true,"scans":[prior]})
    );
    assert_eq!(review_view(Some(saved.clone()), 399)["unavailable"], true);
    assert_eq!(review_view(Some(saved), 398), json!({"pending":true}));
    assert_eq!(review_view(None, 400), json!({"pending":true}));
}

// Only the availability bit crosses into simulated mode. Recheck the mandate
// on each snapshot request, including when a tab outlives a pause or deletion.
pub fn response(key: Option<&str>, available: bool) -> Result<Vec<u8>> {
    let watch = enabled(key);
    let data = if available {
        json!(watch.is_some())
    } else if let Some(m) = watch {
        return latest(&m, key.is_some());
    } else {
        json!({"status":"disabled"})
    };
    Ok(serde_json::to_vec(&data)?)
}
