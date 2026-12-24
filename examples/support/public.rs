//! Public data only. These standalone tools never open the application profile.
use anyhow::{Context, Result, ensure};
use reqwest::blocking::Client;
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};

pub const DAY: i64 = 86400;
pub type Series = BTreeMap<i64, f64>;

pub fn midnight(date: &str) -> Result<i64> {
    Ok(chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")?
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp())
}

pub fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|p| p.is_finite())
        .context("Expected a finite number")
}

pub fn client() -> Result<Client> {
    #[cfg(target_os = "linux")]
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    #[cfg(not(target_os = "linux"))]
    let _ = rustls::crypto::ring::default_provider().install_default();
    Ok(Client::builder()
        .user_agent("EdgeForager/0.2 (research)")
        .https_only(true)
        .timeout(Duration::from_secs(20))
        .build()?)
}

pub fn get(c: &Client, url: &str, params: &[(&str, String)]) -> Result<Value> {
    for attempt in 0..3 {
        let response = c
            .get(url)
            .query(params)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes());
        match response {
            Ok(data) => return Ok(serde_json::from_slice(&data)?),
            Err(e) if attempt == 2 => return Err(e.into()),
            Err(_) => std::thread::sleep(Duration::from_secs(1 << attempt)),
        }
    }
    unreachable!()
}

pub fn opens(c: &Client, symbol: &str, start: i64, end: i64) -> Result<Series> {
    let encoded: String = url::form_urlencoded::byte_serialize(symbol.as_bytes()).collect();
    let data = get(
        c,
        &format!("https://query1.finance.yahoo.com/v8/finance/chart/{encoded}"),
        &[
            ("period1", start.to_string()),
            ("period2", end.to_string()),
            ("interval", "60m".into()),
        ],
    )?;
    let [row] = data["chart"]["result"]
        .as_array()
        .context("No price result")?
        .as_slice()
    else {
        anyhow::bail!("Expected one price series")
    };
    ensure!(
        row["meta"]["symbol"] == symbol
            && matches!(row["meta"]["dataGranularity"].as_str(), Some("60m" | "1h")),
        "Wrong instrument or frequency"
    );
    let times = row["timestamp"].as_array().context("No timestamps")?;
    let prices = row["indicators"]["quote"][0]["open"]
        .as_array()
        .context("No opening prices")?;
    ensure!(times.len() == prices.len(), "Misaligned prices");
    let mut seen = std::collections::HashSet::new();
    let mut result = Series::new();
    for (ts, p) in times.iter().zip(prices) {
        let ts = ts.as_i64().context("Invalid timestamp")?;
        ensure!(seen.insert(ts), "Duplicate timestamp");
        if !p.is_null() {
            let p = number(p)?;
            ensure!(p > 0.0, "Invalid target price");
            result.insert(ts, p);
        }
    }
    Ok(result)
}
