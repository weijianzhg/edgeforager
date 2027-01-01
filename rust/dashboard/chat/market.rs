//! Every question uses the full public plan. Question text and conversation
//! history never participate in selecting feeds or reusing a snapshot.
use super::{Result, V, json, now};
use crate::{analyst, mandates::Mandate, plan::Plan, rows, scan::prices};
use anyhow::ensure;

pub(super) fn load(project: &Mandate, events: &super::Events) -> Result<Reading> {
    let plan = project.settings.plan("", true)?;
    crate::sources::scheduled::check_access(&plan.plugins)?;
    let bundle = match crate::snapshots::recent(&plan) {
        Some(snapshot) => snapshot,
        None => {
            events("refreshing", &[], "");
            crate::collection::live(&plan, false)
            .map_err(|_| anyhow::anyhow!("Couldn’t refresh the project snapshot. Check OpenShell and the project feeds, then retry. No saved prices were substituted."))?
        }
    };
    reading(&plan, project, &bundle, now())
}

fn utc(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_default()
}

pub(super) struct Reading {
    pub evidence: V,
    pub sources: Vec<String>,
}

// Run the scheduler's session and freshness checks on the provider time.
// Keep a previous close visible as dated history, never as a current quote.
fn quotes(plan: &Plan, bundle: &V, overview: &mut V, clock: i64) -> Vec<String> {
    let (closed, gap) = match prices::check(plan, bundle, clock) {
        Ok(closed) => (json!(closed), V::Null),
        Err(gap) => (gap["closed"].clone(), gap),
    };
    let mut sources = vec![];
    for sym in plan.stocks.iter().chain(&plan.commodities) {
        let item = overview["instruments"]
            .as_array_mut()
            .and_then(|items| items.iter_mut().find(|r| r["symbol"] == *sym));
        let Some(item) = item.filter(|_| !rows(&gap["missing"]).iter().any(|s| s == sym)) else {
            sources.push(format!("Yahoo Finance · {sym} · Quote unavailable"));
            continue;
        };
        let ts = item["observed_ts"].as_i64().unwrap_or_default();
        let status = if rows(&closed).iter().any(|s| s == sym) {
            "Market closed"
        } else if rows(&gap["stale"]).iter().any(|s| s == sym) {
            "Stale"
        } else if clock - ts > 300 {
            "Delayed"
        } else {
            "Latest observation"
        };
        // The calendar flag identifies the applicable venue, not whether
        // that venue is currently open.
        item["scheduled_session"] = json!(prices::scheduled_session(
            sym,
            item["us_equity_session"] == true,
            clock
        ));
        item.as_object_mut().unwrap().remove("us_equity_session");
        item["source"] = json!("Yahoo Finance");
        item["status"] = json!(status);
        item["observed_utc"] = json!(utc(ts));
        let change = item["change_pct"]
            .as_f64()
            .map(|pct| format!(" ({pct:+.2}%)"))
            .unwrap_or_default();
        sources.push(format!(
            "Yahoo Finance · {sym} {} {}{change} · {status} · {}",
            item["price"],
            item["currency"].as_str().unwrap_or(""),
            utc(ts)
        ));
    }
    if let Some(items) = overview["instruments"].as_array_mut() {
        items.retain(|r| r["status"].is_string() || r["venue"] == "polymarket");
    }
    if !gap.is_null() {
        overview["price_check"] = gap;
    }
    sources
}

pub(super) fn reading(plan: &Plan, project: &Mandate, bundle: &V, clock: i64) -> Result<Reading> {
    let mut sources = vec![];
    let mut data = if plan.market_insights() {
        let mut bars = vec![];
        for row in rows(&bundle["snapshot"]["rows"]) {
            if let Some(last) = rows(&row["bars"]).last() {
                let ts = last["t"].as_i64().unwrap_or(0) * 300;
                if ts > 0 && ts <= clock {
                    bars.push(
                        json!({"ticker":row["id"],"close":last["p"],"volume":last["volume"],
                        "observed_utc":utc(ts),"age_seconds":clock-ts}),
                    );
                }
            }
        }
        sources.push(format!(
            "Yahoo Finance · {} latest completed 5-minute bars",
            bars.len()
        ));
        json!({"completed_bars":bars})
    } else if plan.event_moves() {
        // Compare against a copy. Chat must never advance the watch's baseline.
        let mut baseline = crate::snapshots::Batch::<crate::movements::Baseline>::default()
            .load(project)?
            .filter(|b| b.epoch == crate::control::epoch())
            .map(|b| (*b).clone())
            .unwrap_or_default();
        let mut changes = crate::movements::compare(
            &mut baseline,
            &bundle["prices"],
            clock,
            project.settings.interval as i64,
        )?;
        if let Some(moves) = changes["moves"].as_array_mut() {
            moves.truncate(8);
        }
        sources.push(format!(
            "Polymarket & Kalshi · {} contracts compared · {}",
            changes["compared"],
            bundle["observed_utc"].as_str().unwrap_or("")
        ));
        json!({"price_moves_before_depth_checks":changes,"observed_utc":bundle["observed_utc"]})
    } else {
        ensure!(
            bundle["source_mode"] == "live-openshell-a",
            "Expected a live capture"
        );
        let mut overview = analyst::market_overview(bundle);
        sources = quotes(plan, bundle, &mut overview, clock);
        // Feed errors can include provider text. Report gaps without echoing it.
        overview.as_object_mut().unwrap().remove("feed_errors");
        if plan.base || plan.event_limit > 0 || !plan.plugins.is_empty() || !plan.extras.is_empty()
        {
            sources.push(format!(
                "Project feeds · {}",
                bundle["observed_utc"].as_str().unwrap_or("")
            ));
        }
        if !plan.rss.is_empty() {
            let count: usize = overview["untrusted_headlines"]
                .as_object()
                .into_iter()
                .flat_map(|o| o.values())
                .map(|v| rows(v).len())
                .sum();
            sources.push(format!("Screened headlines · {count}"));
        }
        overview
    };
    let errors = rows(&bundle["feed_errors"]).len();
    if errors > 0 {
        sources.push(format!("Feed errors · {errors}"));
    }
    data["feed_error_count"] = json!(errors);
    data["checked_utc"] = json!(utc(clock));
    ensure!(
        serde_json::to_vec(&data)?.len() <= 32_768,
        "Too much data for one answer. Choose fewer feeds."
    );
    Ok(Reading {
        evidence: data,
        sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Settings;

    fn project() -> Result<Mandate> {
        let mut settings = Settings::defaults()?;
        settings.markets = vec!["stocks".into()];
        settings.stocks = vec!["NVDA".into()];
        Ok(Mandate {
            id: "example".into(),
            name: "Research".into(),
            enabled: false,
            built_in: false,
            starter: None,
            agent: None,
            settings,
            question: "PRIVATE: compare AMD to QQQ".into(),
        })
    }

    #[test]
    fn live_evidence_preserves_provider_time_and_rejects_bad_prices() -> Result<()> {
        let project = project()?;
        let p = project.settings.plan("", true)?;
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-29T17:00:00Z")?.timestamp();
        let mut b = json!({"source_mode":"live-openshell-a","feed_errors":["untrusted error"],
            "instruments":[{"symbol":"NVDA","currency":"USD","price":100,"observed_ts":now,
            "us_equity_session":true,"asset_class":"stocks"}]});
        for (age, status) in [(0, "Latest observation"), (350, "Delayed"), (3601, "Stale")] {
            b["instruments"][0]["observed_ts"] = json!(now - age);
            let r = reading(&p, &project, &b, now)?;
            assert_eq!(r.evidence["instruments"][0]["status"], status);
            assert_eq!(r.evidence["instruments"][0]["scheduled_session"], "Open");
            assert!(r.sources[0].contains(&utc(now - age)));
            assert!(!r.evidence.to_string().contains("untrusted error"));
        }
        let weekend = chrono::DateTime::parse_from_rfc3339("2027-01-02T17:00:00Z")?.timestamp();
        assert!(reading(&p, &project, &b, weekend)?.sources[0].contains("Market closed"));
        for (price, ts) in [(0, now), (100, now + 1), (100, 0)] {
            b["instruments"][0]["price"] = json!(price);
            b["instruments"][0]["observed_ts"] = json!(ts);
            let r = reading(&p, &project, &b, now)?;
            assert_eq!(r.evidence["instruments"], json!([]));
            assert!(r.sources[0].contains("unavailable"));
        }
        b["source_mode"] = json!("fixture");
        assert!(reading(&p, &project, &b, now).is_err());
        Ok(())
    }
}
