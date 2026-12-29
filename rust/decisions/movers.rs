// Price notifications are observations, never scoring inputs or trading cards.
use super::*;
#[cfg(test)]
use crate::movements::label;
use crate::movements::{BOOK_MAX_AGE, Baseline, compare, context, screen_depth};
use crate::{
    control,
    mandates::{self, Mandate},
    now, read_json, save_json, state,
};

fn batches(moves: &[Value], title: &str) -> Vec<String> {
    let mut out = vec![];
    for item in moves {
        let line = strval(&item["line"]);
        if out
            .last()
            .is_none_or(|s: &String| s.len() + line.len() + 2 > 3600)
        {
            out.push(format!("{title}\nPrice moves over 15% · Both YES prices from 10¢ to under 90¢ · Cause unverified"));
        }
        let message = out.last_mut().unwrap();
        message.push_str("\n\n");
        message.push_str(line);
    }
    out
}
fn current(m: &Mandate) -> Result<bool> {
    Ok(!crate::stopping()
        && control::enabled()?
        && mandates::current(&m.id, &m.revision())?.is_some())
}
pub(crate) fn check(
    m: &Mandate,
    b: &Value,
    cache: &mut crate::snapshots::Batch<Baseline>,
) -> Result<Value> {
    ensure!(
        b["source_mode"] == LIVE && b["asset_class"] == "prediction-markets",
        "Expected live event prices"
    );
    let clock = now();
    let root = state().join("event-moves").join(crate::digest(&m.id));
    let path = root.join("baseline.json");
    let mut base: Baseline = if let Some(saved) = cache.load(m)? {
        let mut base = (*saved).clone();
        base.revision = m.revision();
        base
    } else if path.try_exists()? {
        serde_json::from_value(read_json(&path)?)?
    } else {
        Baseline::default()
    };
    let epoch = control::epoch();
    if base.revision != m.revision() || base.epoch != epoch {
        base = Baseline {
            revision: m.revision(),
            epoch,
            ..Default::default()
        }
    }
    let mut stats = compare(&mut base, &b["prices"], clock, m.settings.interval as i64)?;
    if !current(m)? || epoch != control::epoch() {
        return Ok(json!({"paused":true}));
    }
    let mut moves = screen_depth(
        &mut stats,
        &b["prices"],
        m.settings.interval as i64,
        crate::collection::event_depth,
    );
    let clock = now();
    if b["news_coverage"].is_object() {
        stats["news_coverage"] = b["news_coverage"].clone();
    }
    let partial = !rows(&b["feed_errors"]).is_empty()
        || stats["kalshi"] == 0
        || stats["polymarket"] == 0
        || (stats["price_moves"] != 0 && stats["depth_unavailable"] == stats["price_moves"]);
    if !current(m)? || epoch != control::epoch() {
        return Ok(json!({"paused":true}));
    }
    let mut review = Value::Null;
    if crate::attention::configured() && !rows(&moves).is_empty() {
        let mut evidence = json!({});
        for (i, item) in rows(&moves).iter().enumerate() {
            let mut event = item.clone();
            // Provider quotes and sizes use millionths. Expose their units
            // without changing any of the original price or depth checks.
            event["units"] = json!(
                "before, after and depth ask [price, shares] in millionths. pct is relative percent change. Times are Unix seconds."
            );
            evidence[format!("event{i}")] = event;
        }
        let result = crate::attention::review_rows(&m.question, evidence);
        review = crate::attention::summary(&result);
        moves = json!(
            rows(&moves)
                .iter()
                .enumerate()
                .filter(|(i, _)| crate::attention::selected(&result, &format!("event{i}")))
                .map(|(_, v)| v)
                .collect::<Vec<_>>()
        );
        stats["selected"] = json!(rows(&moves).len());
    }
    if !current(m)? || epoch != control::epoch() {
        return Ok(json!({"paused":true}));
    }
    let mut receipts = vec![];
    let mut failed = review["unavailable"] == true;
    let mut sent = 0;
    if !rows(&moves).is_empty() {
        let transition = crate::digest(moves.to_string());
        context::append(&mut moves, b);
        let file = root.join(format!("{}.json", strval(&b["snapshot_id"])));
        let mut record =
            json!({"snapshot_id":b["snapshot_id"],"moves":moves,"revision":base.revision});
        save_json(&file, &record)?;
        let n = notifications(&crate::profile()?["notifications"])?;
        let title = telegram::title(m, &n);
        let messages = batches(rows(&moves), &title);
        let db = state().join("alerts.sqlite3");
        for (i, message) in messages.iter().enumerate() {
            if !current(m)?
                || epoch != control::epoch()
                || notifications(&crate::profile()?["notifications"])? != n
            {
                failed = true;
                break;
            }
            let private = n["scheduled_only"] == true;
            let quote_end = rows(&moves)
                .iter()
                .filter_map(|v| v["observed_ts"].as_i64())
                .min()
                .unwrap()
                + n["max_age_seconds"].as_i64().unwrap_or(0);
            let end = rows(&moves)
                .iter()
                .flat_map(|v| ["yes", "no"].map(|side| v["depth"][side]["ts"].as_i64().unwrap()))
                .min()
                .unwrap()
                .saturating_add(BOOK_MAX_AGE)
                .min(quote_end);
            let status = if n["mode"] == "local" || n["delivery"] == "muted" {
                "local"
            } else if !telegram::authorized(&n) {
                "unauthorized"
            } else if n["delivery"] == "daily" {
                // A digest counts distinct venue contracts across all batches and scans.
                let contracts = rows(&moves).iter().map(|item| strval(&item["contract"]));
                alerts::enqueue(&db, &n, contracts, clock)?
            } else {
                let text = if private {
                    &telegram::reminder(&title)
                } else {
                    message.as_str()
                };
                // Individual scan transitions are distinct, including immediate reversals.
                let topic = format!("event-moves/{transition}/{i}");
                alerts::dispatch(&db, &n, &topic, clock, false, Some(end), || {
                    alerts::send_before(&n, text, Some(end))
                })?
            };
            if status == "sent" {
                sent += 1
            }
            if !matches!(status, "sent" | "local" | "digest-queued" | "duplicate") {
                failed = true
            }
            receipts.push(status);
            record["receipts"] = json!(receipts);
            save_json(&file, &record)?;
            if private || n["delivery"] == "daily" {
                break;
            }
        }
    }
    // Stored separately in the watch pointer so identical baselines share one payload.
    base.revision.clear();
    crate::snapshots::publish(&[m], &base)?;
    let _ = std::fs::remove_file(path);
    stats.as_object_mut().unwrap().remove("moves");
    stats["partial_prices"] = json!(partial);
    stats["sent"] = json!(sent);
    stats["delivery"] = json!(receipts);
    let mut row = json!({"event_moves":stats,"verdict":"PRICE_CHECK"});
    if !review.is_null() {
        row["attention"] = review;
    }
    if partial {
        row["status"] = json!("Missing prices");
    }
    if failed {
        row["status"] = json!("Alert delivery incomplete");
    }
    Ok(row)
}
#[test]
fn independent_venues_and_safe_links() -> Result<()> {
    assert_eq!(
        label("Below $3.30? example.org"),
        "Below $3.30? example org"
    );
    let mut b = Baseline::default();
    compare(
        &mut b,
        &json!({"K:1":[400000,100,"",""],"P:1":[800000,100,"",""]}),
        100,
        1200,
    )?;
    let r = compare(
        &mut b,
        &json!({"K:1":[470000,1300,"Test\n@user","bad/url"],"P:1":[600000,1300,"Test","test"]}),
        1300,
        1200,
    )?;
    assert_eq!(r["triggered"], 2);
    assert_eq!(r["moves"][0]["pct"], -25.0);
    assert_eq!(r["moves"][1]["pct"], 17.5);
    let text = batches(rows(&r["moves"]), "Test · EdgeForager").join("");
    assert!(text.contains("40¢ → 47¢") && !text.contains("bad/url") && !text.contains('@'));
    Ok(())
}
