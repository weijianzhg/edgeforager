//! Evaluate historical panels using lagged Treasury and intraday dollar controls.
#[path = "support/panel.rs"]
mod panel;
#[path = "support/public.rs"]
mod public;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike};
use clap::Parser;
use public::{DAY, Series};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::PathBuf,
};

#[derive(Parser)]
struct Args {
    #[arg(required = true)]
    panels: Vec<PathBuf>,
}
#[derive(Deserialize)]
struct Panel {
    instrument: String,
    signal_kind: Option<String>,
    rows: Vec<panel::Row>,
}
fn year(t: i64) -> Result<i32> {
    Ok(DateTime::from_timestamp(t, 0)
        .context("Invalid date")?
        .year())
}
fn treasury(xml: &str, y: i32, real: bool) -> Result<Series> {
    let doc = roxmltree::Document::parse(xml)?;
    let mut result = Series::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("properties")) {
        let field = |name: &str| {
            node.children()
                .find(|n| n.tag_name().name() == name)
                .and_then(|n| n.text())
        };
        let day = public::midnight(
            field("NEW_DATE")
                .and_then(|v| v.get(..10))
                .context("Missing Treasury date")?,
        )?;
        if let Some(rate) = field(if real { "TC_10YEAR" } else { "BC_10YEAR" }) {
            let v: f64 = rate.parse()?;
            ensure!(
                year(day)? == y && v.is_finite() && result.insert(day, v).is_none(),
                "Invalid Treasury series"
            );
        }
    }
    ensure!(!result.is_empty(), "No Treasury observations");
    Ok(result)
}
fn rates(client: &reqwest::blocking::Client, years: &BTreeSet<i32>, real: bool) -> Result<Series> {
    let mut out = Series::new();
    let kind = if real {
        "daily_treasury_real_yield_curve"
    } else {
        "daily_treasury_yield_curve"
    };
    for y in years {
        let mut xml = String::new();
        client.get(format!("https://home.treasury.gov/resource-center/data-chart-center/interest-rates/pages/xml?data={kind}&field_tdr_date_value={y}"))
            .timeout(std::time::Duration::from_secs(30)).send()?.error_for_status()?.take(4_000_000).read_to_string(&mut xml)?;
        out.extend(treasury(&xml, *y, real)?);
    }
    Ok(out)
}
fn sign(v: f64) -> i32 {
    i32::from(v > 0.) - i32::from(v < 0.)
}
fn yield_change(series: &Series, day: i64) -> Option<i32> {
    let mut older = (2..=10).filter_map(|i| series.get(&(day - DAY * i)));
    Some(sign(older.next()? - older.next()?))
}

// Ridge regression with a fixed penalty of five and an unpenalized intercept.
// Keep the column order stable for the three ablations.
type Sample = ([i32; 6], i32);
fn predict(train: &[Sample], x: &[i32; 6], cols: &[usize]) -> i32 {
    let n = cols.len();
    let mut a = [[0.; 7]; 6];
    for (i, &ci) in cols.iter().enumerate() {
        if i != 0 {
            a[i][i] = 5.;
        }
        for (row, y) in train {
            for (j, &cj) in cols.iter().enumerate() {
                a[i][j] += f64::from(row[ci] * row[cj]);
            }
            a[i][n] += f64::from(row[ci] * y);
        }
    }
    for i in 0..n {
        let mut pivot = i;
        for j in i + 1..n {
            if a[j][i].abs() > a[pivot][i].abs() {
                pivot = j;
            }
        }
        a.swap(i, pivot);
        let divisor = a[i][i];
        for v in &mut a[i][..=n] {
            *v /= divisor;
        }
        let normalized = a[i];
        for (j, row) in a[..n].iter_mut().enumerate() {
            if j == i {
                continue;
            }
            let coeff = row[i];
            for (v, p) in row.iter_mut().zip(normalized) {
                *v -= coeff * p;
            }
        }
    }
    if cols
        .iter()
        .enumerate()
        .map(|(i, &col)| f64::from(x[col]) * a[i][n])
        .sum::<f64>()
        >= 0.
    {
        1
    } else {
        -1
    }
}
#[derive(Default)]
struct Counts {
    n: usize,
    wins: usize,
    losses: usize,
    gains: usize,
    drops: usize,
    hits: [usize; 6],
}
impl Counts {
    fn add(&mut self, results: [bool; 6]) {
        self.n += 1;
        let [_, _, _, base, enhanced, without] = results;
        self.wins += usize::from(enhanced && !base);
        self.losses += usize::from(base && !enhanced);
        self.gains += usize::from(enhanced && !without);
        self.drops += usize::from(without && !enhanced);
        for (count, hit) in self.hits.iter_mut().zip(results) {
            *count += usize::from(hit);
        }
    }
    fn summary(&self) -> Value {
        let n = self.wins + self.losses;
        let paired = (n > 0).then(|| {
            // Two-sided paired sign test. Sum integer binomial coefficients
            // before converting the probability, including for long panels.
            let mut term = num_bigint::BigUint::from(1u8);
            let mut sum = term.clone();
            for i in 1..=self.wins.min(self.losses) {
                term = term * (n - i + 1) / i;
                sum += &term;
            }
            let shift = (sum.bits() as usize).saturating_sub(53);
            let top = u64::try_from(sum >> shift).unwrap();
            ((top as f64) * 2f64.powi(1 + shift as i32 - n as i32)).min(1.)
        });
        let [event, momentum, up, base, enhanced, without] = self.hits;
        json!({"n":self.n,"wins":self.wins,"losses":self.losses,"paired_p":paired,"event_gains":self.gains,"event_losses":self.drops,"event":event,"momentum":momentum,"up":up,"base":base,"macro":enhanced,"without_event":without})
    }
}
fn score(panel: &Panel, dollar: &Series, nominal: &Series, real: &Series) -> Result<Value> {
    let change = panel.signal_kind.as_deref() == Some("change");
    let neutral = if change || panel.instrument == "relative" {
        0.
    } else {
        0.5
    };
    let mut last = 0;
    let mut eligible = 0;
    let mut train = vec![];
    let mut total = Counts::default();
    let mut rounds = BTreeMap::<&str, Counts>::new();
    for r in &panel.rows {
        let day = r.day;
        ensure!(
            last < day && day < r.entry && r.entry < r.exit && r.exit < day.saturating_add(DAY),
            "Panel must contain non-overlapping daily forecasts"
        );
        last = r.exit;
        let (Some(price), Some(prev), Some(later), Some(signal), Some(seen)) =
            (r.price, r.previous, r.later, r.signal, r.seen)
        else {
            continue;
        };
        ensure!(seen <= r.entry, "Future signal");
        let (event, morning, target) = (
            sign(signal - neutral),
            sign(price - prev),
            sign(later - price),
        );
        if [event, morning, target].contains(&0) {
            continue;
        }
        eligible += 1;
        let (Some(a), Some(b), Some(open), Some(entry)) = (
            yield_change(nominal, day),
            yield_change(real, day),
            dollar.get(&day),
            dollar.get(&r.entry),
        ) else {
            continue;
        };
        let x = [1, morning, event, sign(entry - open), a, b];
        if train.len() >= 20 {
            let hits = [
                event == target,
                morning == target,
                target > 0,
                predict(&train, &x, &[0, 1, 2]) == target,
                predict(&train, &x, &[0, 1, 2, 3, 4, 5]) == target,
                predict(&train, &x, &[0, 1, 3, 4, 5]) == target,
            ];
            total.add(hits);
            if change {
                rounds.entry(&r.source).or_default().add(hits);
            }
        }
        train.push((x, target));
    }
    let rounds: BTreeMap<_, _> = rounds.into_iter().map(|(k, v)| (k, v.summary())).collect();
    Ok(json!({"eligible":eligible,"matched":train.len(),"total":total.summary(),"rounds":rounds}))
}
fn main() -> Result<()> {
    let mut panels = BTreeMap::new();
    let mut days = BTreeSet::new();
    for path in Args::parse().panels {
        let p: Panel = serde_json::from_reader(std::fs::File::open(&path)?)?;
        days.extend(p.rows.iter().map(|r| r.day));
        ensure!(
            panels
                .insert(
                    path.file_name()
                        .context("Missing filename")?
                        .to_string_lossy()
                        .into_owned(),
                    p
                )
                .is_none(),
            "Duplicate panel filename"
        );
    }
    let start = *days.first().context("Empty panels")?;
    let end = days
        .last()
        .unwrap()
        .checked_add(DAY)
        .context("Invalid end")?;
    days.insert(start.checked_sub(10 * DAY).context("Invalid start")?);
    let years = days
        .into_iter()
        .map(year)
        .collect::<Result<BTreeSet<_>>>()?;
    let client = public::client()?;
    let dollar = public::opens(&client, "DX-Y.NYB", start, end)?;
    let nominal = rates(&client, &years, false)?;
    let real = rates(&client, &years, true)?;
    let mut result = json!({});
    for (name, p) in panels {
        result[name] = score(&p, &dollar, &nominal, &real)?;
    }
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
#[test]
fn excludes_same_and_previous_date_rates() {
    let rates = Series::from([(DAY, 3.), (2 * DAY, 4.), (3 * DAY, 0.), (4 * DAY, -1.)]);
    assert_eq!(yield_change(&rates, 4 * DAY), Some(1));
    assert_eq!(yield_change(&rates, 3 * DAY), None);
}
#[test]
fn future_target_never_trains_its_own_forecast() -> Result<()> {
    let mut rates = Series::new();
    let mut dollar = Series::new();
    let mut p = Panel {
        instrument: "test".into(),
        signal_kind: None,
        rows: vec![],
    };
    for i in 1..=25 {
        let day = i * DAY;
        rates.insert(day, i as f64);
        dollar.insert(day, 100.);
        dollar.insert(day + 3600, 102.);
        p.rows.push(panel::Row {
            day,
            entry: day + 3600,
            exit: day + 7200,
            previous: Some(8.),
            price: Some(10.),
            later: Some(11.),
            seen: Some(day),
            source: "event".into(),
            signal: Some(0.6),
        });
    }
    p.rows[24].later = Some(9.);
    let s = score(&p, &dollar, &rates, &rates)?;
    assert_eq!(s["matched"], 22);
    assert_eq!(s["total"]["n"], 2);
    assert_eq!(s["total"]["macro"], 1);
    p.rows[24].seen = Some(p.rows[24].entry + 1);
    assert!(score(&p, &dollar, &rates, &rates).is_err());
    Ok(())
}
