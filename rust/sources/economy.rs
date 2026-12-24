//! Rates, macroeconomic data, bond auctions and housing.
use super::core::{
    ActionDef, Http, RequestOpts, arg_i64, arg_list, arg_str, bound, card, get_csv_rows, get_json,
    number_str, number_val, opt, opt_list, series, today, token,
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Datelike, Duration as ChronoDuration, NaiveDate};
use flate2::read::DeflateDecoder;
use serde_json::{Map, Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

const FISCAL: &str =
    "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v1/accounting/";
const NY: &str = "https://markets.newyorkfed.org/api/";

const FRED_SERIES: &[(&str, (&str, &str))] = &[
    ("T10Y2Y", ("10Y minus 2Y yield", "pp")),
    ("BAMLH0A0HYM2", ("High yield credit spread", "pp")),
    ("UNRATE", ("US unemployment", "%")),
    ("DFF", ("Effective federal funds rate", "%")),
    ("DGS10", ("US 10Y yield", "%")),
    ("CPIAUCSL", ("US CPI", "index")),
    ("DGS2", ("US 2Y yield", "%")),
    ("DGS3MO", ("US 3M yield", "%")),
    ("BAMLCC0A0CM", ("US corporate spread", "pp")),
    ("VIXCLS", ("VIX", "points")),
    ("DCOILWTICO", ("WTI", "USD/bbl")),
];

fn u16_le(buf: &[u8], off: usize) -> Result<u16> {
    let slice: [u8; 2] = buf.get(off..off + 2).context("Truncated ZIP")?.try_into()?;
    Ok(u16::from_le_bytes(slice))
}

fn u32_le(buf: &[u8], off: usize) -> Result<u32> {
    let slice: [u8; 4] = buf.get(off..off + 4).context("Truncated ZIP")?.try_into()?;
    Ok(u32::from_le_bytes(slice))
}

/// Extract a single named entry from a ZIP archive using its central directory.
fn zip_extract_entry(archive: &[u8], target_name: &str, max_uncompressed: u64) -> Result<Vec<u8>> {
    // Locate End of Central Directory (PK\x05\x06)
    let search_start = archive.len().saturating_sub(65557);
    let eocd_pos = (search_start..=archive.len().saturating_sub(22))
        .rev()
        .find(|&i| &archive[i..i + 4] == b"PK\x05\x06")
        .context("Invalid ZIP archive: missing EOCD")?;
    let cd_size = u32_le(archive, eocd_pos + 12)? as usize;
    let cd_offset = u32_le(archive, eocd_pos + 16)? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&e| e <= archive.len())
        .context("Invalid ZIP central directory")?;

    let mut pos = cd_offset;
    while pos + 46 <= cd_end {
        ensure!(
            &archive[pos..pos + 4] == b"PK\x01\x02",
            "Invalid ZIP central directory entry"
        );
        let method = u16_le(archive, pos + 10)?;
        let comp_size = u32_le(archive, pos + 20)? as usize;
        let uncomp_size = u32_le(archive, pos + 24)? as u64;
        let name_len = u16_le(archive, pos + 28)? as usize;
        let extra_len = u16_le(archive, pos + 30)? as usize;
        let comment_len = u16_le(archive, pos + 32)? as usize;
        let local_offset = u32_le(archive, pos + 42)? as usize;
        let name_end = pos + 46 + name_len;
        ensure!(name_end <= cd_end, "Truncated ZIP filename");
        let name = std::str::from_utf8(&archive[pos + 46..name_end]).unwrap_or("");
        if name == target_name {
            ensure!(
                uncomp_size <= max_uncompressed,
                "BIS archive exceeds size limit"
            );
            ensure!(
                local_offset + 30 <= archive.len()
                    && &archive[local_offset..local_offset + 4] == b"PK\x03\x04",
                "Invalid ZIP local header"
            );
            let l_name_len = u16_le(archive, local_offset + 26)? as usize;
            let l_extra_len = u16_le(archive, local_offset + 28)? as usize;
            let data_start = local_offset + 30 + l_name_len + l_extra_len;
            let data_end = data_start
                .checked_add(comp_size)
                .filter(|&e| e <= archive.len())
                .context("Truncated ZIP entry data")?;
            let compressed = &archive[data_start..data_end];
            let mut out = Vec::new();
            match method {
                0 => {
                    ensure!(
                        compressed.len() as u64 <= max_uncompressed,
                        "BIS archive exceeds size limit"
                    );
                    out.extend_from_slice(compressed);
                }
                8 => {
                    DeflateDecoder::new(compressed)
                        .take(max_uncompressed + 1)
                        .read_to_end(&mut out)?;
                    ensure!(
                        out.len() as u64 <= max_uncompressed,
                        "BIS archive exceeds size limit"
                    );
                }
                _ => bail!("Unsupported ZIP compression method {method}"),
            }
            return Ok(out);
        }
        pos = name_end + extra_len + comment_len;
    }
    bail!("Missing {target_name} in BIS archive")
}

/// Filter a BIS bulk CSV ZIP archive while keeping series dimensions intact.
pub fn bis_bulk(
    archive: &[u8],
    dataset: &str,
    dimensions: &BTreeMap<&str, BTreeSet<String>>,
    year: i32,
) -> Result<String> {
    let raw = zip_extract_entry(archive, &format!("{dataset}_csv_flat.csv"), 600_000_000)?;
    let text = String::from_utf8(raw).context("Invalid UTF-8 in BIS CSV")?;
    let clean = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(clean.as_bytes());
    let headers: Vec<&str> = rdr
        .headers()?
        .iter()
        .map(|h| h.split(':').next().unwrap_or(h))
        .collect();
    let idx = |name: &str| {
        headers
            .iter()
            .position(|&h| h == name)
            .with_context(|| format!("Missing column {name}"))
    };
    let mut filters = Vec::new();
    for (&k, allowed) in dimensions {
        filters.push((idx(k)?, allowed));
    }
    let area = idx(if dataset == "WS_CBPOL" {
        "REF_AREA"
    } else {
        "BORROWERS_CTY"
    })?;
    let period = idx("TIME_PERIOD")?;
    let value = idx("OBS_VALUE")?;
    let year_str = year.to_string();

    let mut wtr = csv::Writer::from_writer(Vec::new());
    wtr.write_record(["REF_AREA", "TIME_PERIOD", "OBS_VALUE"])?;
    for rec in rdr.records() {
        let rec = rec?;
        let p = rec.get(period).unwrap_or("");
        if p.len() < 4 || &p[..4] < year_str.as_str() {
            continue;
        }
        if filters.iter().all(|(col, allowed)| {
            let cell = rec.get(*col).unwrap_or("");
            let code = cell.split(':').next().unwrap_or(cell);
            allowed.contains(code)
        }) {
            let a = rec.get(area).unwrap_or("");
            let a_code = a.split(':').next().unwrap_or(a);
            wtr.write_record([a_code, p, rec.get(value).unwrap_or("")])?;
        }
    }
    let bytes = wtr.into_inner()?;
    Ok(String::from_utf8(bytes)?)
}

fn bis_fetch(
    http: &dyn Http,
    dataset: &str,
    country: &str,
    years: i64,
    measure: Option<&str>,
) -> Result<V> {
    let c = country.to_ascii_uppercase();
    let mut dims: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    if let Some(m) = measure {
        dims.insert("FREQ", BTreeSet::from(["Q".into()]));
        dims.insert("TC_BORROWERS", BTreeSet::from(["P".into()]));
        dims.insert("TC_LENDERS", BTreeSet::from(["A".into()]));
        dims.insert("BORROWERS_CTY", BTreeSet::from([c]));
        dims.insert("CG_DTYPE", BTreeSet::from([m.into()]));
    } else {
        dims.insert("REF_AREA", BTreeSet::from([c]));
        dims.insert("FREQ", BTreeSet::from(["M".into()]));
    }
    let opts = RequestOpts {
        limit: Some(12_000_000),
        ..Default::default()
    };
    let archive = http.read(
        &format!("https://data.bis.org/static/bulk/{dataset}_csv_flat.zip"),
        &opts,
    )?;
    let start_year = today().year() - bound(years, 50)? as i32;
    let filtered = bis_bulk(&archive, dataset, &dims, start_year)?;
    let mut rdr = csv::Reader::from_reader(filtered.as_bytes());
    let mut rows = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        rows.push(json!({
            "REF_AREA": rec.get(0).unwrap_or(""),
            "TIME_PERIOD": rec.get(1).unwrap_or(""),
            "OBS_VALUE": rec.get(2).unwrap_or(""),
        }));
    }
    rows.sort_by(|a, b| {
        a["TIME_PERIOD"]
            .as_str()
            .unwrap_or("")
            .cmp(b["TIME_PERIOD"].as_str().unwrap_or(""))
    });
    Ok(V::Array(rows))
}

fn bis_get_policy_rates(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let country = arg_str(p, "country", "US")?;
    let years = arg_i64(p, "years", 3)?;
    bis_fetch(http, "WS_CBPOL", country, years, None)
}

fn bis_get_credit_to_gdp(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let country = arg_str(p, "country", "US")?;
    let years = arg_i64(p, "years", 5)?;
    let measure = arg_str(p, "measure", "C")?;
    bis_fetch(http, "WS_CREDIT_GAP", country, years, Some(measure))
}

fn fred_list_series(_http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let mut out = Map::new();
    for &(id, (title, unit)) in FRED_SERIES {
        out.insert(id.into(), json!([title, unit]));
    }
    Ok(V::Object(out))
}

fn fred_series_map(http: &dyn Http, series_id: &str, days: i64) -> Result<BTreeMap<String, f64>> {
    let key = token(&series_id.to_ascii_uppercase())?;
    let start = (today() - ChronoDuration::days(bound(days, 36500)? as i64))
        .format("%Y-%m-%d")
        .to_string();
    let opts = RequestOpts {
        query: vec![("id".into(), key.clone()), ("cosd".into(), start)],
        ..Default::default()
    };
    let rows = get_csv_rows(
        http,
        "https://fred.stlouisfed.org/graph/fredgraph.csv",
        &opts,
        b',',
    )?;
    let mut out = BTreeMap::new();
    for r in rows {
        if let (Some(date), Some(val)) = (r.get("observation_date"), r.get(&key))
            && !val.is_empty()
            && val != "."
        {
            out.insert(date.clone(), number_str(val)?);
        }
    }
    Ok(out)
}

fn fred_get_series(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let series_id = arg_str(p, "series_id", "T10Y2Y")?;
    let days = arg_i64(p, "days", 365)?;
    Ok(json!(fred_series_map(http, series_id, days)?))
}

fn fred_get_many(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let ids = arg_list(p, "series_ids", &["UNRATE", "DGS10"])?;
    let mut out = Map::new();
    for id in ids {
        out.insert(id.clone(), json!(fred_series_map(http, &id, 365)?));
    }
    Ok(V::Object(out))
}

fn fred_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let series_id = arg_str(p, "series_id", "T10Y2Y")?;
    let key = series_id.to_ascii_uppercase();
    let (title, unit) = FRED_SERIES
        .iter()
        .find(|&&(k, _)| k == key)
        .map(|&(_, v)| v)
        .unwrap_or((key.as_str(), "series units"));
    let pts = fred_series_map(http, &key, 365)?;
    let ttl = if matches!(key.as_str(), "UNRATE" | "CPIAUCSL") {
        45
    } else {
        7
    };
    series(
        &format!("fred_{}", key.to_ascii_lowercase()),
        title,
        "FRED",
        &pts,
        unit,
        ttl,
    )
}

fn worldbank_get_indicator(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let country = arg_str(p, "country", "US")?;
    let indicator = arg_str(p, "indicator", "NY.GDP.MKTP.KD.ZG")?;
    let years = bound(arg_i64(p, "years", 8)?, 100)?;
    let url = format!(
        "https://api.worldbank.org/v2/country/{}/indicator/{}",
        token(country)?,
        token(indicator)?
    );
    let opts = RequestOpts {
        query: vec![
            ("format".into(), "json".into()),
            ("per_page".into(), years.to_string()),
        ],
        ..Default::default()
    };
    let resp = get_json(http, &url, &opts)?;
    let arr = resp
        .as_array()
        .filter(|a| a.len() >= 2)
        .and_then(|a| a[1].as_array())
        .context("No World Bank observations returned")?;
    let out: Vec<V> = arr
        .iter()
        .filter(|x| !x["value"].is_null())
        .cloned()
        .collect();
    Ok(V::Array(out))
}

fn treasury_yield_rows(http: &dyn Http, year: i32) -> Result<Vec<BTreeMap<String, String>>> {
    let opts = RequestOpts {
        query: vec![
            ("type".into(), "daily_treasury_yield_curve".into()),
            ("field_tdr_date_value".into(), year.to_string()),
            ("page".into(), String::new()),
            ("_format".into(), "csv".into()),
        ],
        ..Default::default()
    };
    get_csv_rows(
        http,
        &format!(
            "https://home.treasury.gov/resource-center/data-chart-center/interest-rates/daily-treasury-rates.csv/{year}/all"
        ),
        &opts,
        b',',
    )
}

fn treasury_list_yield_curve(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let year = match p.get("year") {
        None | Some(V::Null) => today().year(),
        _ => arg_i64(p, "year", today().year() as i64)? as i32,
    };
    Ok(json!(treasury_yield_rows(http, year)?))
}

fn treasury_latest_yield_curve(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let mut values = treasury_yield_rows(http, today().year())?;
    if values.is_empty() {
        values = treasury_yield_rows(http, today().year() - 1)?;
    }
    let latest = values
        .into_iter()
        .filter_map(|r| {
            let d = NaiveDate::parse_from_str(r.get("Date")?, "%m/%d/%Y").ok()?;
            Some((d, r))
        })
        .max_by_key(|(d, _)| *d)
        .map(|(_, r)| r)
        .context("No Treasury yield curve rows")?;
    Ok(json!(latest))
}

fn treasury_list_exchange_rates(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let limit = bound(arg_i64(p, "limit", 50)?, 500)?;
    let opts = RequestOpts {
        query: vec![
            ("sort".into(), "-record_date".into()),
            ("page[size]".into(), limit.to_string()),
        ],
        ..Default::default()
    };
    get_json(http, &format!("{FISCAL}od/rates_of_exchange"), &opts)?
        .get("data")
        .cloned()
        .context("Missing exchange rates data")
}

fn fiscal_tga_map(http: &dyn Http) -> Result<BTreeMap<String, f64>> {
    let opts = RequestOpts {
        query: vec![
            ("sort".into(), "-record_date".into()),
            ("page[size]".into(), "120".into()),
        ],
        ..Default::default()
    };
    let data = get_json(http, &format!("{FISCAL}dts/operating_cash_balance"), &opts)?;
    let mut out = BTreeMap::new();
    for r in data["data"].as_array().context("Missing TGA data")? {
        if r["account_type"]
            .as_str()
            .is_some_and(|s| s.contains("Closing Balance"))
            && let Some(date) = r["record_date"].as_str()
        {
            out.insert(date.to_owned(), number_val(&r["open_today_bal"])?);
        }
    }
    Ok(out)
}

fn fiscal_get_tga_balance(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(json!(fiscal_tga_map(http)?))
}

fn fiscal_tga_signal(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let pts = fiscal_tga_map(http)?;
    series(
        "fiscal_tga",
        "Treasury closing balance",
        "US Treasury",
        &pts,
        "USD million",
        5,
    )
}

fn fiscal_auctions(http: &dyn Http, security: &str, days: i64) -> Result<V> {
    let opts = RequestOpts {
        query: vec![
            ("format".into(), "json".into()),
            ("type".into(), security.into()),
            ("days".into(), bound(days, 365)?.to_string()),
        ],
        ..Default::default()
    };
    get_json(
        http,
        "https://www.treasurydirect.gov/TA_WS/securities/auctioned",
        &opts,
    )
}

fn fiscal_list_auctions(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let security = arg_str(p, "security", "Note")?;
    let days = arg_i64(p, "days", 90)?;
    fiscal_auctions(http, security, days)
}

fn fiscal_demand_map(http: &dyn Http, security: &str) -> Result<BTreeMap<String, f64>> {
    let rows = fiscal_auctions(http, security, 90)?;
    let mut out = BTreeMap::new();
    for r in rows.as_array().context("Invalid auctions response")? {
        if let Some(ratio) = r
            .get("bidToCoverRatio")
            .filter(|v| !v.is_null() && v.as_str() != Some(""))
            && let (Some(date), Some(cusip)) = (
                r["competitiveAuctionCloseDate"].as_str(),
                r["cusip"].as_str(),
            )
            && date.len() >= 10
        {
            out.insert(format!("{} {cusip}", &date[..10]), number_val(ratio)?);
        }
    }
    Ok(out)
}

fn fiscal_get_auction_demand(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let security = arg_str(p, "security", "Note")?;
    Ok(json!(fiscal_demand_map(http, security)?))
}

fn fiscal_auction_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let security = arg_str(p, "security", "Note")?;
    let data = fiscal_demand_map(http, security)?;
    let (key, &val) = data
        .iter()
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .context("No auction demand")?;
    card(
        &format!("auction_{security}"),
        &format!("Bid to cover {}", &key[11..]),
        "TreasuryDirect",
        val,
        "x",
        Some(&key[..10]),
        40,
        None,
    )
}

fn nyfed_get_reference_rates(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    get_json(
        http,
        &format!("{NY}rates/all/latest.json"),
        &RequestOpts::default(),
    )?
    .get("refRates")
    .cloned()
    .context("Missing NY Fed refRates")
}

fn nyfed_rates(http: &dyn Http, rate: &str, days: i64) -> Result<V> {
    let path = match rate.to_ascii_uppercase().as_str() {
        "SOFR" => "secured/sofr",
        "EFFR" => "unsecured/effr",
        "OBFR" => "unsecured/obfr",
        "TGCR" => "secured/tgcr",
        "BGCR" => "secured/bgcr",
        _ => bail!("Unknown NY Fed rate"),
    };
    let start = (today() - ChronoDuration::days(bound(days, 1000)? as i64))
        .format("%Y-%m-%d")
        .to_string();
    let end = today().format("%Y-%m-%d").to_string();
    let opts = RequestOpts {
        query: vec![("startDate".into(), start), ("endDate".into(), end)],
        ..Default::default()
    };
    get_json(http, &format!("{NY}rates/{path}/search.json"), &opts)?
        .get("refRates")
        .cloned()
        .context("Missing NY Fed refRates")
}

fn nyfed_get_rate_history(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let rate = arg_str(p, "rate", "SOFR")?;
    let days = arg_i64(p, "days", 60)?;
    nyfed_rates(http, rate, days)
}

fn nyfed_operations(http: &dyn Http, kind: &str, days: i64) -> Result<BTreeMap<String, f64>> {
    let start = (today() - ChronoDuration::days(bound(days, 200)? as i64))
        .format("%Y-%m-%d")
        .to_string();
    let end = today().format("%Y-%m-%d").to_string();
    let opts = RequestOpts {
        query: vec![("startDate".into(), start), ("endDate".into(), end)],
        ..Default::default()
    };
    let data = get_json(http, &format!("{NY}rp/results/search.json"), &opts)?;
    let mut totals = BTreeMap::new();
    for r in data["repo"]["operations"]
        .as_array()
        .context("Missing NY Fed operations")?
    {
        if r["term"].as_str() == Some("Overnight")
            && r["operationType"].as_str() == Some(kind)
            && let Some(d) = r["operationDate"].as_str()
        {
            let amt = number_val(&r["totalAmtAccepted"])? / 1e9;
            *totals.entry(d.to_owned()).or_insert(0.0) += amt;
        }
    }
    Ok(totals)
}

fn nyfed_get_standing_repo(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let days = arg_i64(p, "days", 45)?;
    Ok(json!(nyfed_operations(http, "Repo", days)?))
}

fn nyfed_get_reverse_repo(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let days = arg_i64(p, "days", 45)?;
    Ok(json!(nyfed_operations(http, "Reverse Repo", days)?))
}

fn nyfed_liquidity_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let metric = arg_str(p, "metric", "reverse_repo")?;
    if matches!(metric, "reverse_repo" | "standing_repo") {
        let vals = if metric == "reverse_repo" {
            nyfed_operations(http, "Reverse Repo", 45)?
        } else {
            nyfed_operations(http, "Repo", 45)?
        };
        return series(
            &format!("nyfed_{metric}"),
            &metric.replace('_', " "),
            "NY Fed",
            &vals,
            "USD bn",
            5,
        );
    }
    let rows = nyfed_rates(http, metric, 60)?;
    let mut pts = BTreeMap::new();
    for x in rows.as_array().context("Missing NY Fed rate rows")? {
        if let Some(d) = x["effectiveDate"].as_str() {
            pts.insert(d.to_owned(), number_val(&x["percentRate"])?);
        }
    }
    series(&format!("nyfed_{metric}"), metric, "NY Fed", &pts, "%", 5)
}

fn zillow_series_map(http: &dyn Http, metric: &str) -> Result<BTreeMap<String, f64>> {
    let file = match metric {
        "rent" => "zori/Metro_zori_uc_sfrcondomfr_sm_month",
        "home" => "zhvi/Metro_zhvi_uc_sfrcondo_tier_0.33_0.67_sm_sa_month",
        _ => bail!("Unknown Zillow metric"),
    };
    let opts = RequestOpts {
        limit: Some(96000),
        prefix: true,
        ..Default::default()
    };
    let rows = get_csv_rows(
        http,
        &format!("https://files.zillowstatic.com/research/public_csvs/{file}.csv"),
        &opts,
        b',',
    )?;
    let line = rows.first().context("Empty Zillow CSV")?;
    ensure!(
        line.get("RegionName").map(String::as_str) == Some("United States"),
        "Missing nationwide row"
    );
    let mut out = BTreeMap::new();
    for (k, v) in line {
        if (k.starts_with("19") || k.starts_with("20")) && !v.is_empty() {
            out.insert(k.clone(), number_str(v)?);
        }
    }
    Ok(out)
}

fn zillow_get_series(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let metric = arg_str(p, "metric", "rent")?;
    Ok(json!(zillow_series_map(http, metric)?))
}

fn zillow_get_rent_index(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(json!(zillow_series_map(http, "rent")?))
}

fn zillow_get_home_value_index(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(json!(zillow_series_map(http, "home")?))
}

fn zillow_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let metric = arg_str(p, "metric", "rent")?;
    let pts = zillow_series_map(http, metric)?;
    series(
        &format!("zillow_{metric}"),
        &format!("US {metric} index"),
        "Zillow",
        &pts,
        "USD",
        70,
    )
}

pub const ACTIONS: &[ActionDef] = &[
    ActionDef {
        full_name: "bis.get_policy_rates",
        signature: "(country='US', years=3)",
        params: &[opt("country"), opt("years")],
        handler: bis_get_policy_rates,
    },
    ActionDef {
        full_name: "bis.get_credit_to_gdp",
        signature: "(country='US', years=5, measure='C')",
        params: &[opt("country"), opt("years"), opt("measure")],
        handler: bis_get_credit_to_gdp,
    },
    ActionDef {
        full_name: "fred.list_series",
        signature: "()",
        params: &[],
        handler: fred_list_series,
    },
    ActionDef {
        full_name: "fred.get_series",
        signature: "(series_id='T10Y2Y', days=365)",
        params: &[opt("series_id"), opt("days")],
        handler: fred_get_series,
    },
    ActionDef {
        full_name: "fred.get_many",
        signature: "(series_ids=('UNRATE', 'DGS10'))",
        params: &[opt_list("series_ids")],
        handler: fred_get_many,
    },
    ActionDef {
        full_name: "fred.fred_signal",
        signature: "(series_id='T10Y2Y')",
        params: &[opt("series_id")],
        handler: fred_signal,
    },
    ActionDef {
        full_name: "worldbank.get_indicator",
        signature: "(country='US', indicator='NY.GDP.MKTP.KD.ZG', years=8)",
        params: &[opt("country"), opt("indicator"), opt("years")],
        handler: worldbank_get_indicator,
    },
    ActionDef {
        full_name: "treasury.list_yield_curve",
        signature: "(year=None)",
        params: &[opt("year")],
        handler: treasury_list_yield_curve,
    },
    ActionDef {
        full_name: "treasury.latest_yield_curve",
        signature: "()",
        params: &[],
        handler: treasury_latest_yield_curve,
    },
    ActionDef {
        full_name: "treasury.list_exchange_rates",
        signature: "(limit=50)",
        params: &[opt("limit")],
        handler: treasury_list_exchange_rates,
    },
    ActionDef {
        full_name: "fiscal_data.get_tga_balance",
        signature: "()",
        params: &[],
        handler: fiscal_get_tga_balance,
    },
    ActionDef {
        full_name: "fiscal_data.tga_signal",
        signature: "()",
        params: &[],
        handler: fiscal_tga_signal,
    },
    ActionDef {
        full_name: "fiscal_data.list_auctions",
        signature: "(security='Note', days=90)",
        params: &[opt("security"), opt("days")],
        handler: fiscal_list_auctions,
    },
    ActionDef {
        full_name: "fiscal_data.get_auction_demand",
        signature: "(security='Note')",
        params: &[opt("security")],
        handler: fiscal_get_auction_demand,
    },
    ActionDef {
        full_name: "fiscal_data.auction_signal",
        signature: "(security='Note')",
        params: &[opt("security")],
        handler: fiscal_auction_signal,
    },
    ActionDef {
        full_name: "nyfed.get_reference_rates",
        signature: "()",
        params: &[],
        handler: nyfed_get_reference_rates,
    },
    ActionDef {
        full_name: "nyfed.get_rate_history",
        signature: "(rate='SOFR', days=60)",
        params: &[opt("rate"), opt("days")],
        handler: nyfed_get_rate_history,
    },
    ActionDef {
        full_name: "nyfed.get_standing_repo",
        signature: "(days=45)",
        params: &[opt("days")],
        handler: nyfed_get_standing_repo,
    },
    ActionDef {
        full_name: "nyfed.get_reverse_repo",
        signature: "(days=45)",
        params: &[opt("days")],
        handler: nyfed_get_reverse_repo,
    },
    ActionDef {
        full_name: "nyfed.nyfed_liquidity_signal",
        signature: "(metric='reverse_repo')",
        params: &[opt("metric")],
        handler: nyfed_liquidity_signal,
    },
    ActionDef {
        full_name: "zillow.get_series",
        signature: "(metric='rent')",
        params: &[opt("metric")],
        handler: zillow_get_series,
    },
    ActionDef {
        full_name: "zillow.get_rent_index",
        signature: "()",
        params: &[],
        handler: zillow_get_rent_index,
    },
    ActionDef {
        full_name: "zillow.get_home_value_index",
        signature: "()",
        params: &[],
        handler: zillow_get_home_value_index,
    },
    ActionDef {
        full_name: "zillow.zillow_signal",
        signature: "(metric='rent')",
        params: &[opt("metric")],
        handler: zillow_signal,
    },
];
