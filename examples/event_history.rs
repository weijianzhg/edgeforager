//! Collect a public event series and target prices without reading private profiles.
#[path = "support/history.rs"]
mod history;
#[path = "support/panel.rs"]
mod panel;
#[path = "support/public.rs"]
mod public;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use public::{DAY, Series};
use serde_json::{Value, json};
use std::collections::HashSet;
const BUCKET: i64 = 43200;

#[derive(Parser)]
struct Args {
    #[command(flatten)]
    window: history::Window,
    /// Numeric Gamma market ID
    #[arg(long)]
    market: u64,
    /// Zero-based outcome
    #[arg(long)]
    index: usize,
    #[arg(long,num_args=1..=32,required=true)]
    symbols: Vec<String>,
    #[arg(long, default_value_t = 1, allow_negative_numbers = true)]
    direction: i64,
    #[arg(long, default_value_t = 0)]
    baseline: i64,
    #[arg(long, default_value_t = 0)]
    minute: i64,
}
fn prices(fetch: impl FnMut(Option<&str>) -> Result<Value>) -> Result<Series> {
    let mut data = Series::new();
    history::pages(100, fetch, |point| {
        let width = point["resolution_seconds"]
            .as_i64()
            .context("Missing resolution")?;
        if width == 0 {
            return Ok(());
        } // Settlement, never a scheduled observation.
        let t = point["timestamp"].as_i64().context("Invalid time")?;
        let p = public::number(&point["price"])?;
        ensure!(
            width == BUCKET && (0.0..=1.).contains(&p),
            "Unexpected resolution or price"
        );
        if t % BUCKET == 0 {
            ensure!(
                data.insert(t, p).is_none_or(|old| old == p),
                "Conflicting prices"
            );
        }
        Ok(())
    })?;
    Ok(data)
}
fn panel(symbol: &str, events: &Series, bars: &Series, args: &Args, expires: i64) -> Value {
    let w = &args.window;
    let offset = args.minute * 60 + args.baseline * 3600;
    let mut rows = vec![];
    for day in (w.start..w.end).step_by(DAY as usize) {
        let anchor = day + args.minute * 60;
        let entry = anchor + w.hour * 3600;
        let exit = anchor + w.until * 3600;
        // Require both completed buckets and an unexpired market.
        let signal = events
            .get(&(day - 2 * BUCKET))
            .zip(events.get(&(day - BUCKET)))
            .filter(|_| entry < expires)
            .map(|(a, b)| history::round((b - a) * args.direction as f64, 10));
        rows.push(panel::Row {
            day,
            entry,
            exit,
            seen: signal.map(|_| day),
            signal,
            previous: bars.get(&(day + offset)).copied(),
            price: bars.get(&entry).copied(),
            later: bars.get(&exit).copied(),
            source: format!("POLY-{}-{}/{symbol}", args.market, args.index),
        });
    }
    json!({"instrument":symbol,"signal_kind":"change","direction":args.direction,"baseline_offset":offset,"rows":rows})
}
fn create_output_dir(output: &std::path::Path) -> Result<()> {
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::create_dir(output)?;
    Ok(())
}
fn main() -> Result<()> {
    let args = Args::parse();
    let w = &args.window;
    w.validate()?;
    let mut seen = HashSet::new();
    ensure!(
        w.start > 0
            && (0..w.hour).contains(&args.baseline)
            && matches!(args.minute, 0 | 30)
            && matches!(args.direction, -1 | 1)
            && args.market > 0
            && args.symbols.iter().all(|s| {
                (1..=24).contains(&s.len())
                    && s.bytes().all(|b| {
                        b.is_ascii_uppercase() || b.is_ascii_digit() || b".^=-".contains(&b)
                    })
                    && seen.insert(s)
            }),
        "Use unique public symbols, valid IDs, direction and UTC hours"
    );
    let c = public::client()?;
    let market_id = args.market.to_string();
    let market = public::get(
        &c,
        &format!("https://gamma-api.polymarket.com/markets/{market_id}"),
        &[],
    )?;
    let strings = |key: &str| -> Result<Vec<String>> {
        Ok(serde_json::from_str(
            market[key].as_str().context("Missing outcomes or tokens")?,
        )?)
    };
    let labels = strings("outcomes")?;
    let tokens = strings("clobTokenIds")?;
    let token = tokens.get(args.index).context("Invalid outcome index")?;
    ensure!(
        market["id"] == market_id
            && labels.len() == tokens.len()
            && (1..=80).contains(&token.len())
            && token.bytes().all(|b| b.is_ascii_digit()),
        "Unexpected market or outcome"
    );
    let end = history::expiry(&market)?;
    let expires = end.timestamp() + i64::from(end.timestamp_subsec_nanos() > 0);
    let events = prices(|cursor| {
        history::fetch(
            &c,
            "https://data-api.polymarket.com/v2/prices-history",
            vec![
                ("token_id", token.clone()),
                ("interval", "max".into()),
                ("bucket_seconds", BUCKET.to_string()),
            ],
            cursor,
        )
    })?;
    ensure!(!events.is_empty(), "No event history");
    let mut results = vec![];
    for symbol in &args.symbols {
        results.push((
            symbol,
            panel(
                symbol,
                &events,
                &public::opens(&c, symbol, w.start, w.end)?,
                &args,
                expires,
            ),
        ));
    }
    create_output_dir(&w.output)?;
    let buckets: Series = events
        .into_iter()
        .filter(|(t, _)| (w.start - DAY..w.end).contains(t))
        .collect();
    history::write(
        &w.output.join("source.json"),
        &json!({"captured_utc":chrono::Utc::now().to_rfc3339(),"market_id":args.market,
        "question":market["question"].as_str().context("No question")?,"rules":market["description"].as_str().context("No rules")?,
        "end":market["endDate"],"outcome":labels[args.index],"index":args.index,"token":token,"width":BUCKET,"buckets":buckets}),
    )?;
    for (symbol, result) in results {
        history::write(&w.output.join(format!("{symbol}.json")), &result)?;
        let rows = result["rows"].as_array().unwrap();
        println!(
            "{symbol} {} calendar dates, {} with event changes",
            rows.len(),
            rows.iter().filter(|r| !r["signal"].is_null()).count()
        );
    }
    Ok(())
}
#[test]
fn pagination_and_settlement() -> Result<()> {
    let p = |ts, price, width| json!({"timestamp":ts,"price":price,"resolution_seconds":width});
    let first =
        json!({"data":[p(0,0.5,BUCKET)],"pagination":{"has_more":true,"next_cursor":"next"}});
    let last = json!({"data":[p(BUCKET,0.6,BUCKET),p(2*BUCKET,1.,0),p(3,0.9,BUCKET)],"pagination":{"has_more":false}});
    assert_eq!(
        prices(|cursor| match cursor {
            None => Ok(first.clone()),
            Some("next") => Ok(last.clone()),
            _ => unreachable!(),
        })?,
        Series::from([(0, 0.5), (BUCKET, 0.6)])
    );
    assert!(prices(|_| Ok(first.clone())).is_err());
    Ok(())
}
#[test]
fn exact_prior_buckets_and_expiry() {
    let args = Args {
        window: history::Window {
            start: DAY,
            end: 3 * DAY,
            hour: 15,
            until: 18,
            output: "test".into(),
        },
        baseline: 14,
        minute: 30,
        market: 123,
        index: 0,
        direction: -1,
        symbols: vec!["XYZ".into()],
    };
    let bars = Series::from([(DAY + 52200, 51.), (DAY + 55800, 52.)]);
    let mut events = Series::from([(0, 0.2), (BUCKET, 0.3), (DAY, 0.8), (DAY + BUCKET, 0.9)]);
    let result = panel("XYZ", &events, &bars, &args, 2 * DAY);
    assert_eq!(result["baseline_offset"], 52200);
    let first = &result["rows"][0];
    assert_eq!(first["signal"], -0.1);
    assert_eq!(first["price"], 52.);
    assert_eq!(first["previous"], 51.);
    assert!(first["later"].is_null() && result["rows"][1]["signal"].is_null());
    events.remove(&BUCKET);
    assert!(panel("XYZ", &events, &bars, &args, 2 * DAY)["rows"][0]["signal"].is_null());
}
#[test]
fn output_dir_accepts_relative_and_nested_new_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let prev = std::env::current_dir()?;
    std::env::set_current_dir(dir.path())?;
    let res = (|| -> Result<()> {
        create_output_dir(std::path::Path::new("bare-output"))?;
        assert!(dir.path().join("bare-output").is_dir());
        assert!(create_output_dir(std::path::Path::new("bare-output")).is_err());
        create_output_dir(std::path::Path::new("nested/output"))?;
        assert!(dir.path().join("nested/output").is_dir());
        Ok(())
    })();
    std::env::set_current_dir(prev)?;
    res
}
