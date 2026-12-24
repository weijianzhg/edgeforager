//! Import daily Polymarket gold and silver contracts and hourly futures proxies.
#[path = "support/history.rs"]
mod history;
#[path = "support/panel.rs"]
mod panel;
#[path = "support/public.rs"]
mod public;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use panel::Row;
use public::{DAY, number};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
type Rows = BTreeMap<i64, Row>;

#[derive(Parser)]
struct Args {
    #[command(flatten)]
    window: history::Window,
    /// Exclude trades older than this many seconds per leg
    #[arg(long,value_parser=clap::value_parser!(i64).range(1..))]
    max_age: Option<i64>,
}

// Keep the last second strictly before entry, including ties across pages.
fn last_up(
    condition: &str,
    start: i64,
    cutoff: i64,
    fetch: impl FnMut(Option<&str>) -> Result<Value>,
) -> Result<Option<(i64, f64)>> {
    let (mut latest, mut sum, mut count) = (i64::MIN, 0.0, 0u64);
    history::pages(usize::MAX, fetch, |trade| {
        ensure!(
            trade["condition_id"] == condition,
            "Trade for a different condition"
        );
        let ts = trade["timestamp"]
            .as_i64()
            .or_else(|| trade["timestamp"].as_str()?.parse().ok())
            .context("Invalid trade timestamp")?;
        if !(start..cutoff).contains(&ts) || ts < latest {
            return Ok(());
        }
        let price = number(&trade["price"])?;
        ensure!((0.0..=1.0).contains(&price), "Invalid price");
        if ts > latest {
            latest = ts;
            sum = 0.;
            count = 0;
        }
        sum += match trade["outcome"].as_str() {
            Some("Up") => price,
            Some("Down") => 1. - price,
            _ => anyhow::bail!("Unexpected outcome"),
        };
        count += 1;
        Ok(())
    })?;
    Ok((count > 0).then(|| (latest, round(sum / count as f64))))
}
fn round(x: f64) -> f64 {
    history::round(x, 8)
}
fn collect(c: &reqwest::blocking::Client, args: &Args, series: &str, symbol: &str) -> Result<Rows> {
    let w = &args.window;
    let bars = public::opens(c, &format!("{symbol}=F"), w.start, w.end)?;
    let prefix = format!("{}-up-or-down-on-", symbol.to_lowercase());
    let mut rows = Rows::new();
    let mut offset = 0;
    loop {
        let data = public::get(
            c,
            "https://gamma-api.polymarket.com/events",
            &[
                ("series_id", series.into()),
                ("closed", "true".into()),
                ("limit", "50".into()),
                ("offset", offset.to_string()),
                ("order", "endDate".into()),
                ("ascending", "false".into()),
            ],
        )?;
        let events = data.as_array().context("Missing events")?;
        for event in events {
            let day = history::expiry(event)?.timestamp().div_euclid(DAY) * DAY;
            if !(w.start..w.end).contains(&day) {
                continue;
            }
            let slug = event["slug"].as_str().context("Missing slug")?;
            if !slug.starts_with(&prefix) {
                continue;
            }
            let [market] = event["markets"]
                .as_array()
                .context("Missing markets")?
                .as_slice()
            else {
                anyhow::bail!("Ambiguous market")
            };
            let outcomes: Vec<String> =
                serde_json::from_str(market["outcomes"].as_str().context("Missing outcomes")?)?;
            ensure!(
                (outcomes == ["Down", "Up"] || outcomes == ["Up", "Down"])
                    && !rows.contains_key(&day),
                "Ambiguous contract or date"
            );
            let condition = market["conditionId"].as_str().context("No condition")?;
            let entry = day + w.hour * 3600;
            let exit = day + w.until * 3600;
            let signal = last_up(condition, day, entry, |cursor| {
                history::fetch(
                    c,
                    "https://data-api.polymarket.com/v2/trades",
                    vec![("conditionId", condition.into()), ("limit", "1000".into())],
                    cursor,
                )
            })?
            .filter(|(ts, _)| args.max_age.is_none_or(|age| entry - ts <= age));
            let (seen, signal) = signal.unzip();
            rows.insert(
                day,
                Row {
                    day,
                    entry,
                    exit,
                    seen,
                    signal,
                    previous: bars.get(&day).copied(),
                    price: bars.get(&entry).copied(),
                    later: bars.get(&exit).copied(),
                    source: slug.into(),
                },
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        offset += events.len();
        if events.len() < 50 || history::expiry(events.last().unwrap())?.timestamp() < w.start {
            break;
        }
    }
    ensure!(!rows.is_empty(), "No matching {symbol} contracts");
    Ok(rows)
}
fn relative(gold: &Rows, silver: &Rows) -> Rows {
    let ratio = |a: Option<f64>, b: Option<f64>| {
        a.zip(b)
            .filter(|(a, b)| *a != 0. && *b != 0.)
            .map(|(a, b)| a / b)
    };
    gold.iter()
        .filter_map(|(&day, a)| {
            let b = silver.get(&day)?;
            let seen = a.seen.zip(b.seen).map(|(x, y)| x.max(y));
            Some((
                day,
                Row {
                    day,
                    entry: a.entry,
                    exit: a.exit,
                    seen,
                    signal: seen.and(a.signal.zip(b.signal)).map(|(x, y)| round(x - y)),
                    previous: ratio(a.previous, b.previous),
                    price: ratio(a.price, b.price),
                    later: ratio(a.later, b.later),
                    source: format!("{} / {}", a.source, b.source),
                },
            ))
        })
        .collect()
}
fn main() -> Result<()> {
    let args = Args::parse();
    args.window.validate()?;
    let out = &args.window.output;
    std::fs::create_dir_all(out)?;
    let c = public::client()?;
    let gold = collect(&c, &args, "10457", "GC")?;
    let silver = collect(&c, &args, "10458", "SI")?;
    for (name, rows) in [
        ("gold", &gold),
        ("silver", &silver),
        ("relative", &relative(&gold, &silver)),
    ] {
        history::write(
            &out.join(format!("{name}.json")),
            &json!({"instrument":name,"rows":rows.values().collect::<Vec<_>>()}),
        )?;
        println!(
            "{name} {} contract dates, {} with signals",
            rows.len(),
            rows.values().filter(|r| r.seen.is_some()).count()
        );
    }
    Ok(())
}

#[test]
fn last_pre_entry_second_across_pages() -> Result<()> {
    let trade = |ts, outcome, price| json!({"timestamp":ts,"outcome":outcome,"price":price,"condition_id":"id"});
    let first = json!({"data":[trade(20,"Up",1.),trade(19,"Up",0.6)],"pagination":{"has_more":true,"next_cursor":"next"}});
    let last =
        json!({"data":[trade(19,"Down",0.2),trade(18,"Up",0.1)],"pagination":{"has_more":false}});
    let actual = last_up("id", 10, 20, |cursor| match cursor {
        None => Ok(first.clone()),
        Some("next") => Ok(last.clone()),
        _ => unreachable!(),
    })?;
    assert_eq!(actual, Some((19, 0.7)));
    assert_eq!(last_up("id", 10, 18, |_| Ok(last.clone()))?, None);
    assert!(last_up("other", 10, 20, |_| Ok(last.clone())).is_err());
    Ok(())
}
#[test]
fn relative_prices_and_missing_signals() {
    let a = Row {
        day: 1,
        seen: Some(11),
        signal: Some(0.7),
        entry: 15,
        exit: 20,
        source: "a".into(),
        previous: Some(200.),
        price: Some(220.),
        later: Some(225.),
    };
    let b = Row {
        day: 2,
        seen: Some(12),
        signal: Some(0.4),
        source: "b".into(),
        previous: Some(10.),
        price: Some(10.),
        later: Some(12.),
        ..a.clone()
    };
    let out = relative(
        &Rows::from([(1, a.clone()), (2, a.clone()), (3, a)]),
        &Rows::from([
            (2, b.clone()),
            (
                3,
                Row {
                    seen: None,
                    signal: None,
                    ..b
                },
            ),
        ]),
    );
    assert_eq!(out.len(), 2);
    assert_eq!(
        (out[&2].signal, out[&2].seen, out[&2].price, out[&2].later),
        (Some(0.3), Some(12), Some(22.), Some(18.75))
    );
    assert_eq!(out[&3].signal, None);
}
