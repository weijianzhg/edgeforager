//! Check the configured targets before a live analyst turn. A new fetch
//! timestamp cannot refresh a previous close. No synthetic decision or score.
use super::*;
use chrono::{Datelike, Timelike, Utc};

// First and last weekday of close (YYYYMMDD), then alternating open/close
// offsets. An overnight futures session can open on the previous UTC date.
type Run = (i32, i32, &'static [i32]);
include!("calendar.rs");

pub(crate) fn us_session(clock: i64) -> Option<i64> {
    match session("", true, clock) {
        Session::Open(t) => Some(t),
        _ => None,
    }
}

enum Session {
    Unknown,
    Closed,
    Open(i64),
}

fn session(symbol: &str, us_equity: bool, clock: i64) -> Session {
    let calendar = match symbol {
        "ZW=F" | "ZC=F" | "ZS=F" => GRAINS,
        "GC=F" | "SI=F" | "CL=F" | "NG=F" => ENERGY_METALS,
        _ if us_equity => EQUITIES,
        _ => return Session::Unknown,
    };
    let Some(t) =
        chrono::DateTime::<Utc>::from_timestamp(clock, 0).filter(|t| YEARS.contains(&t.year()))
    else {
        return Session::Unknown;
    };
    let today = t.date_naive();
    for (day, offset) in [(today, 0), (today.succ_opt().unwrap(), 1440)] {
        if day.weekday().number_from_monday() > 5 {
            continue;
        }
        let date = day.year() * 10000 + day.month() as i32 * 100 + day.day() as i32;
        let i = calendar.partition_point(|(_, last, _)| *last < date);
        if let Some(&(first, _, times)) = calendar.get(i)
            && first <= date
        {
            let minute = t.num_seconds_from_midnight() as i32 / 60 - offset;
            for window in times.as_chunks::<2>().0 {
                if (window[0]..window[1]).contains(&minute) {
                    return Session::Open(
                        clock - (clock % 60) - i64::from(minute - window[0]) * 60,
                    );
                }
            }
        }
    }
    Session::Closed
}

pub(crate) fn scheduled_session(symbol: &str, us_equity: bool, clock: i64) -> &'static str {
    match session(symbol, us_equity, clock) {
        Session::Closed => "Closed",
        Session::Open(_) => "Open",
        Session::Unknown => "Unknown",
    }
}

pub(crate) fn gap(p: &Plan, b: &V, clock: i64) -> Option<V> {
    check(p, b, clock).err()
}

// Exclude a quote only on a known scheduled closure. A missing response,
// bad price or stale open-market quote still blocks the entire check.
pub(crate) fn check(p: &Plan, b: &V, clock: i64) -> Result<Vec<String>, V> {
    let rows = b["instruments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut missing = vec![];
    let mut stale = vec![];
    let mut closed = vec![];
    let mut oldest = clock;
    let mut known_open = false;
    let mut inspect = |sym: &str, row: &V, equity: bool| {
        let ts = row["observed_ts"].as_i64().unwrap_or(0);
        if row["symbol"] != sym
            || !row["price"].as_f64().is_some_and(|x| x > 0.)
            || ts <= 0
            || ts > clock
        {
            missing.push(sym.to_owned());
            return false;
        }
        let before_open = match session(sym, equity, clock) {
            Session::Closed => {
                closed.push(sym.to_owned());
                return true;
            }
            Session::Open(start) => {
                known_open = true;
                ts < start
            }
            Session::Unknown => false,
        };
        if before_open || !crate::evidence::fresh_at(&row["observed_ts"], 3600, clock) {
            stale.push(sym.to_owned());
            oldest = oldest.min(ts);
        }
        false
    };
    let mut all_stocks_closed = !p.stocks.is_empty();
    for sym in p.stocks.iter().chain(&p.commodities) {
        let row = rows
            .iter()
            .find(|r| r["symbol"] == *sym)
            .unwrap_or(&V::Null);
        let is_closed = inspect(sym, row, row["us_equity_session"] == true);
        if p.stocks.contains(sym) && !is_closed {
            all_stocks_closed = false;
        }
    }
    if !p.stocks.is_empty() && p.extras.iter().any(|s| s == "tech-index") && !all_stocks_closed {
        inspect(
            p.benchmark.symbol(),
            &b["supplement"]["tech-index"]["data"],
            false,
        );
    }
    let waiting = !closed.is_empty()
        && rows
            .iter()
            .all(|r| closed.iter().any(|s| r["symbol"] == *s))
        && !b["raw_quotes"].is_object();
    if missing.is_empty() && stale.is_empty() && !waiting {
        return Ok(closed);
    }
    let status = if !missing.is_empty() {
        "Missing prices"
    } else if waiting || (!known_open && decisions::expected_close(p.asset() == "stocks", clock)) {
        "Waiting for market"
    } else {
        "Stale prices"
    };
    Err(
        json!({"status":status,"verdict":"INSUFFICIENT_EVIDENCE","missing":missing,"stale":stale,
        "closed":closed,"oldest_quote":(!stale.is_empty()).then_some(oldest)}),
    )
}

// The receipt and warehouse retain the full public capture. Only this
// mandate's private copy goes to ranking, the analyst and verification.
pub(super) fn restrict(b: &mut V, closed: &[String]) {
    if closed.is_empty() {
        return;
    }
    let Some(rows) = b["instruments"].as_array_mut() else {
        return;
    };
    rows.retain(|r| !closed.iter().any(|s| r["symbol"] == *s));
    if !rows.iter().any(|r| r["asset_class"] == "stocks")
        && let Some(s) = b["supplement"].as_object_mut()
    {
        s.remove("tech-index");
    }
    if let Some(comparisons) = b["reference_comparisons"].as_object_mut() {
        for (sym, key) in [("GC=F", "XAU"), ("SI=F", "XAG")] {
            if closed.iter().any(|s| s == sym) {
                comparisons.remove(key);
            }
        }
    }
    b["closed_markets"] = json!(closed);
    b["public_content_sha256"] = b
        .as_object_mut()
        .unwrap()
        .remove("content_sha256")
        .unwrap_or_default();
}

#[test]
fn old_close_missing_targets_and_benchmark_are_not_new_rejections() {
    let mut p = Plan::base_only(None);
    p.base = false;
    p.stocks = vec!["CRWV".into()];
    p.extras = vec!["tech-index".into()];
    let mut b = json!({"instruments":[{"symbol":"CRWV","price":50,"observed_ts":400}],
        "supplement":{"tech-index":{"data":{"symbol":"QQQ","observed_ts":4000,"price":600}}}});
    assert!(gap(&p, &b, 4000).is_none());
    assert_eq!(gap(&p, &b, 4001).unwrap()["stale"], json!(["CRWV"]));
    b["supplement"]["tech-index"]["data"]["observed_ts"] = json!(5000);
    assert_eq!(gap(&p, &b, 4001).unwrap()["missing"], json!(["QQQ"]));
    p.benchmark = crate::plan::Benchmark::Spy;
    assert_eq!(gap(&p, &b, 4000).unwrap()["missing"], json!(["SPY"]));
    b["supplement"]["tech-index"]["data"]["symbol"] = json!("SPY");
    b["supplement"]["tech-index"]["data"]["observed_ts"] = json!(4000);
    assert!(gap(&p, &b, 4000).is_none());
    p.stocks.clear();
    p.commodities = vec!["SI=F".into()];
    assert_eq!(gap(&p, &b, 4001).unwrap()["missing"], json!(["SI=F"]));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(utc: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(utc)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn overnight_stocks_cannot_veto_or_win_a_mixed_scan() {
        let now = at("2026-12-29T11:50:00Z");
        let plan = Plan {
            stocks: vec!["NVDA".into()],
            commodities: vec!["BTC-USD".into(), "GC=F".into()],
            extras: vec!["tech-index".into()],
            ..Default::default()
        };
        let capture = json!({"asset_class":"all","instruments":[
            {"symbol":"NVDA","asset_class":"stocks","us_equity_session":true,"observed_ts":now-53000,"price":100,"change_pct":50},
            {"symbol":"BTC-USD","asset_class":"commodities","observed_ts":now,"price":50000,"change_pct":2},
            {"symbol":"GC=F","asset_class":"commodities","observed_ts":now-600,"price":2000,"change_pct":1}
        ],"supplement":{"tech-index":{"data":{"symbol":"QQQ","observed_ts":now-53000,"price":500}}},"content_sha256":"original"});
        let mut view = capture.clone();
        let closed = check(&plan, &view, now).unwrap();
        assert_eq!(closed, ["NVDA"]);
        restrict(&mut view, &closed);
        assert_eq!(capture["instruments"].as_array().unwrap().len(), 3);
        assert_eq!(view["public_content_sha256"], "original");
        assert_eq!(
            crate::evidence::summary(&view)["closed_markets"],
            json!(["NVDA"])
        );
        assert!(view["supplement"].get("tech-index").is_none());
        let fit = research::fit(&view, &json!({})).unwrap();
        assert_eq!(fit["instrument_count"], 2);
        assert_eq!(fit["top_mover"]["symbol"], "BTC-USD");
        let mut bad = capture.clone();
        bad["instruments"][2]["observed_ts"] = json!(now - 3601);
        assert_eq!(gap(&plan, &bad, now).unwrap()["stale"], json!(["GC=F"]));
        bad["instruments"][2]["observed_ts"] = json!(now + 1);
        assert_eq!(gap(&plan, &bad, now).unwrap()["missing"], json!(["GC=F"]));
        bad["instruments"].as_array_mut().unwrap().pop();
        assert_eq!(gap(&plan, &bad, now).unwrap()["status"], "Missing prices");
        let open = at("2026-12-29T14:30:00Z");
        assert_eq!(
            gap(&plan, &capture, open).unwrap()["stale"],
            json!(["NVDA", "BTC-USD", "GC=F", "QQQ"])
        );
    }

    #[test]
    fn calendars_cover_dst_breaks_and_early_closes_without_guessing() {
        for (symbol, time, open) in [
            ("NVDA", "2026-07-07T13:30:00Z", true),
            ("NVDA", "2026-12-29T13:30:00Z", false),
            ("NVDA", "2026-12-24T17:59:59Z", true),
            ("NVDA", "2026-12-24T18:00:00Z", false),
            ("NVDA", "2026-12-25T16:00:00Z", false),
            ("GC=F", "2026-12-27T22:59:59Z", false),
            ("GC=F", "2026-12-27T23:00:00Z", true),
            ("CL=F", "2026-12-28T22:00:00Z", false),
            ("ZW=F", "2026-12-29T13:45:00Z", false),
            ("ZW=F", "2026-12-29T14:30:00Z", true),
        ] {
            assert_eq!(
                matches!(
                    session(symbol, symbol == "NVDA", at(time)),
                    Session::Open(_)
                ),
                open,
                "{symbol} at {time}"
            );
        }
        assert!(matches!(
            session("BTC-USD", false, at("2026-12-26T05:00:00Z")),
            Session::Unknown
        ));
        assert!(matches!(
            session("NVDA", true, at("2031-01-04T05:00:00Z")),
            Session::Unknown
        ));
    }
    #[test]
    fn all_closed_waits_and_the_previous_session_cannot_cross_a_short_break() {
        let plan = Plan {
            commodities: vec!["ZS=F".into()],
            ..Default::default()
        };
        let prior = at("2026-12-29T13:44:59Z");
        let b = json!({"instruments":[{"symbol":"ZS=F","observed_ts":prior,"price":999}]});
        assert_eq!(
            gap(&plan, &b, prior + 1).unwrap()["status"],
            "Waiting for market"
        );
        assert_eq!(
            gap(&plan, &b, at("2026-12-29T14:30:00Z")).unwrap()["status"],
            "Stale prices"
        );
    }
}
