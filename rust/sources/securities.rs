//! Equity, futures, options, volatility, filings and short volume.
use super::core::{
    ActionDef, BROWSER_UA, CLIENT_UA, Http, RequestOpts, arg_bool, arg_i64, arg_list, arg_opt_str,
    arg_str, bound, business_days, card, get_csv_rows, get_json, is_http_status, number_str,
    number_val, opt, opt_list, series, stamp, today, token,
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Datelike, NaiveDate};
use regex::Regex;
use serde_json::{Map, Value as V, json};
use std::{collections::BTreeMap, sync::OnceLock};

const SEC_UA: &str = "EdgeForager/0.3 (support@tunedtensor.com)";

pub fn yahoo_history_raw(
    http: &dyn Http,
    symbol: &str,
    period: &str,
    interval: &str,
) -> Result<(String, String, BTreeMap<String, f64>)> {
    let history = yahoo_bars(http, symbol, period, interval, false)?;
    Ok((history.symbol, history.currency, history.prices))
}

struct YahooBars {
    symbol: String,
    currency: String,
    prices: BTreeMap<String, f64>,
    volumes: BTreeMap<String, u64>,
    market_time: Option<i64>,
}

// Yahoo labels a candle by its opening time and can append a live tick.
// Require the provider clock and the local clock to reach the close.
pub(crate) fn completed_5m(start: &V, market_time: i64, now: i64) -> Option<i64> {
    let start = start.as_i64()?;
    let close = start.checked_add(300)?;
    (start > 0 && start % 300 == 0 && close <= market_time.min(now)).then_some(close)
}

fn yahoo_bars(
    http: &dyn Http,
    symbol: &str,
    period: &str,
    interval: &str,
    include_volume: bool,
) -> Result<YahooBars> {
    let opts = RequestOpts {
        query: vec![
            ("range".into(), period.into()),
            ("interval".into(), interval.into()),
        ],
        headers: vec![("User-Agent", CLIENT_UA)],
        ..Default::default()
    };
    let data = get_json(
        http,
        &format!(
            "https://query1.finance.yahoo.com/v8/finance/chart/{}",
            token(symbol)?
        ),
        &opts,
    )?;
    let result = &data["chart"]["result"][0];
    let sym = result["meta"]["symbol"]
        .as_str()
        .context("Missing Yahoo symbol")?
        .to_owned();
    let currency = result["meta"]["currency"]
        .as_str()
        .context("Missing Yahoo currency")?
        .to_owned();
    let timestamps = result["timestamp"]
        .as_array()
        .context("Missing Yahoo timestamps")?;
    let closes = result["indicators"]["quote"][0]["close"]
        .as_array()
        .context("Missing Yahoo close prices")?;
    let mut prices = BTreeMap::new();
    let mut volumes = BTreeMap::new();
    let market_time = result["meta"]["regularMarketTime"].as_i64();
    let five_minute = include_volume && interval == "5m";
    if include_volume {
        ensure!(
            sym.eq_ignore_ascii_case(symbol),
            "Wrong Yahoo history symbol"
        );
    }
    if five_minute {
        ensure!(
            market_time.is_some_and(|t| t > 0),
            "Missing Yahoo market time"
        );
        ensure!(
            result["meta"]["dataGranularity"] == "5m",
            "Expected five-minute history"
        );
    }
    let now = crate::now();
    let volume = &result["indicators"]["quote"][0]["volume"];
    for (i, (t, v)) in timestamps.iter().zip(closes.iter()).enumerate() {
        if five_minute
            && (completed_5m(t, market_time.unwrap_or_default(), now).is_none()
                || !v.as_f64().is_some_and(|p| p > 0.))
        {
            continue;
        }
        if !v.is_null() {
            let time = stamp(number_val(t)?)?;
            if include_volume {
                if let Some(size) = volume[i].as_u64() {
                    volumes.insert(time.clone(), size);
                } else {
                    volumes.remove(&time);
                }
            }
            prices.insert(time, number_val(v)?);
        }
    }
    Ok(YahooBars {
        symbol: sym,
        currency,
        prices,
        volumes,
        market_time,
    })
}

fn yahoo_get_history(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "SPY")?;
    let interval = arg_str(p, "interval", "1d")?;
    let include_volume = arg_bool(p, "include_volume", false)?;
    let period = arg_str(
        p,
        "period",
        if include_volume && interval == "5m" {
            "5d"
        } else {
            "3mo"
        },
    )?;
    let history = yahoo_bars(http, symbol, period, interval, include_volume)?;
    let mut data = json!({
        "symbol": history.symbol,
        "currency": history.currency,
        "prices": history.prices,
    });
    if include_volume {
        data["volumes"] = json!(history.volumes);
        data["market_time"] = json!(history.market_time);
    }
    Ok(data)
}

pub fn yahoo_price_card(http: &dyn Http, symbol: &str) -> Result<V> {
    let (sym, currency, prices) = yahoo_history_raw(http, symbol, "3mo", "1d")?;
    series(
        &format!("yahoo_{symbol}"),
        &sym,
        "Yahoo Finance",
        &prices,
        &currency,
        5,
    )
}

fn yahoo_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "SPY")?;
    yahoo_price_card(http, symbol)
}

fn real_assets_get_series(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "TTF=F")?;
    let (sym, currency, prices) = yahoo_history_raw(http, symbol, "3mo", "1d")?;
    Ok(json!({"symbol": sym, "currency": currency, "prices": prices}))
}

fn real_assets_get_many(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbols = arg_list(p, "symbols", &["TTF=F", "BDRY", "SRUUF", "^SKEW"])?;
    let mut out = Vec::new();
    for s in symbols {
        let (sym, currency, prices) = yahoo_history_raw(http, &s, "3mo", "1d")?;
        out.push(json!({"symbol": sym, "currency": currency, "prices": prices}));
    }
    Ok(V::Array(out))
}

fn real_assets_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "TTF=F")?;
    let mut c = yahoo_price_card(http, symbol)?;
    if let Some(obj) = c.as_object_mut() {
        obj.insert("id".into(), json!(format!("asset_{symbol}")));
    }
    Ok(c)
}

fn fed_rate_path(http: &dyn Http, count: i64) -> Result<Vec<V>> {
    const MONTHS: &[u8] = b"FGHJKMNQUVXZ";
    let n = bound(count, 12)?;
    let t = today();
    let mut result = Vec::new();
    for offset in 0..n {
        let total_months = (t.month0() as usize) + offset;
        let year = t.year() + (total_months / 12) as i32;
        let month = total_months % 12;
        let code = MONTHS[month] as char;
        let y2 = format!("{year:04}");
        let contract = format!("ZQ{code}{}.CBT", &y2[y2.len() - 2..]);
        let q = yahoo_price_card(http, &contract)?;
        let latest = number_val(&q["latest"])?;
        result.push(json!({
            "delivery": format!("{year:04}-{:02}", month + 1),
            "contract": contract,
            "as_of": q["as_of"],
            "implied_monthly_average": 100.0 - latest,
        }));
    }
    Ok(result)
}

fn fed_funds_get_path(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let count = arg_i64(p, "count", 3)?;
    Ok(V::Array(fed_rate_path(http, count)?))
}

fn fed_funds_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let months_ahead = arg_i64(p, "months_ahead", 1)?;
    let rows = fed_rate_path(http, months_ahead + 1)?;
    let row = rows.last().context("No Fed funds futures row")?;
    let delivery = row["delivery"].as_str().context("Missing delivery")?;
    let contract = row["contract"].as_str().context("Missing contract")?;
    let as_of = row["as_of"].as_str().context("Missing as_of")?;
    card(
        &format!("fed_{delivery}"),
        &format!("{delivery} implied average Fed funds rate"),
        contract,
        number_val(&row["implied_monthly_average"])?,
        "%",
        Some(as_of),
        5,
        None,
    )
}

fn options_get_expirations(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "AAPL")?;
    get_json(
        http,
        &format!(
            "https://api.marketdata.app/v1/options/expirations/{}/",
            token(symbol)?
        ),
        &RequestOpts::default(),
    )?
    .get("expirations")
    .cloned()
    .context("Missing options expirations")
}

fn options_get_chain(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "AAPL")?;
    let mut query = Vec::new();
    if let Some(exp) = arg_opt_str(p, "expiration")? {
        query.push(("expiration".into(), exp.into()));
    }
    let opts = RequestOpts {
        query,
        ..Default::default()
    };
    let chain = get_json(
        http,
        &format!(
            "https://api.marketdata.app/v1/options/chain/{}/",
            token(symbol)?
        ),
        &opts,
    )?;
    let obj = chain.as_object().context("Invalid options chain")?;
    let count = obj
        .get("optionSymbol")
        .and_then(V::as_array)
        .context("Missing optionSymbol")?
        .len();
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let mut row = Map::new();
        for (k, v) in obj {
            if let Some(arr) = v.as_array()
                && let Some(item) = arr.get(i)
            {
                row.insert(k.clone(), item.clone());
            }
        }
        out.push(V::Object(row));
    }
    Ok(V::Array(out))
}

fn cftc_positions(http: &dyn Http, contract: &str, limit: i64, financial: bool) -> Result<V> {
    let source = if financial { "gpe5-46if" } else { "72hh-3qpy" };
    let opts = RequestOpts {
        query: vec![
            ("cftc_contract_market_code".into(), contract.into()),
            ("$limit".into(), bound(limit, 100)?.to_string()),
            ("$order".into(), "report_date_as_yyyy_mm_dd DESC".into()),
        ],
        ..Default::default()
    };
    get_json(
        http,
        &format!("https://publicreporting.cftc.gov/resource/{source}.json"),
        &opts,
    )
}

fn cftc_list_reports(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let contract = arg_str(p, "contract", "088691")?;
    let limit = arg_i64(p, "limit", 8)?;
    let financial = arg_bool(p, "financial", false)?;
    cftc_positions(http, contract, limit, financial)
}

fn cftc_get_financial(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let contract = arg_str(p, "contract", "13874A")?;
    cftc_positions(http, contract, 8, true)
}

fn cftc_net_positions(http: &dyn Http, contract: &str, financial: bool) -> Result<V> {
    let (long_k, short_k) = if financial {
        ("lev_money_positions_long", "lev_money_positions_short")
    } else {
        ("m_money_positions_long_all", "m_money_positions_short_all")
    };
    let data = cftc_positions(http, contract, 8, financial)?;
    let rows = data.as_array().context("Invalid CFTC response")?;
    let first = rows.first().context("Empty CFTC response")?;
    let name = first["contract_market_name"]
        .as_str()
        .context("Missing CFTC market name")?;
    let mut pts = BTreeMap::new();
    for r in rows {
        if let Some(d) = r["report_date_as_yyyy_mm_dd"].as_str()
            && d.len() >= 10
        {
            pts.insert(
                d[..10].to_owned(),
                number_val(&r[long_k])? - number_val(&r[short_k])?,
            );
        }
    }
    series(
        &format!("cftc_{contract}"),
        &format!(
            "{name}{}",
            if financial {
                " leveraged funds"
            } else {
                " managed money"
            }
        ),
        "CFTC",
        &pts,
        "net contracts",
        14,
    )
}

fn cftc_cot_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let contract = arg_str(p, "contract", "088691")?;
    cftc_net_positions(http, contract, false)
}

fn cftc_tff_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let contract = arg_str(p, "contract", "13874A")?;
    cftc_net_positions(http, contract, true)
}

fn edgar_search_filings(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let query = arg_str(p, "query", "semiconductor")?;
    let form = arg_str(p, "form", "10-K")?;
    let limit = bound(arg_i64(p, "limit", 10)?, 100)?;
    let opts = RequestOpts {
        query: vec![("q".into(), query.into()), ("forms".into(), form.into())],
        headers: vec![("User-Agent", SEC_UA)],
        ..Default::default()
    };
    let data = get_json(http, "https://efts.sec.gov/LATEST/search-index", &opts)?;
    let hits = data["hits"]["hits"]
        .as_array()
        .context("Missing EDGAR hits")?;
    Ok(V::Array(hits.iter().take(limit).cloned().collect()))
}

fn edgar_insider_list(http: &dyn Http, cik: &str, limit: i64) -> Result<Vec<V>> {
    let cik_num: u64 = cik.trim().parse().context("Invalid CIK")?;
    let limit = bound(limit, 100)?;
    let opts = RequestOpts {
        headers: vec![("User-Agent", SEC_UA)],
        ..Default::default()
    };
    let data = get_json(
        http,
        &format!("https://data.sec.gov/submissions/CIK{cik_num:010}.json"),
        &opts,
    )?;
    let table = &data["filings"]["recent"];
    let forms = table["form"].as_array().context("Missing EDGAR forms")?;
    let mut out = Vec::new();
    for (i, f) in forms.iter().enumerate() {
        if f.as_str() == Some("4") {
            let mut row = Map::new();
            for k in ["filingDate", "accessionNumber", "primaryDocument", "form"] {
                row.insert(k.into(), table[k][i].clone());
            }
            out.push(V::Object(row));
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

fn edgar_get_insider_transactions(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let cik = arg_str(p, "cik", "1045810")?;
    let limit = arg_i64(p, "limit", 10)?;
    Ok(V::Array(edgar_insider_list(http, cik, limit)?))
}

fn xml_find_text(node: roxmltree::Node<'_, '_>, path: &[&str]) -> Option<String> {
    let mut cur = node;
    for &tag in path {
        cur = cur
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == tag)?;
    }
    cur.text().map(str::to_owned)
}

fn edgar_trades_list(http: &dyn Http, cik: &str, limit: i64) -> Result<Vec<V>> {
    let cik_num: u64 = cik.trim().parse().context("Invalid CIK")?;
    let files = edgar_insider_list(http, cik, bound(limit, 5)? as i64)?;
    let mut result = Vec::new();
    for file in files {
        let acc = file["accessionNumber"]
            .as_str()
            .context("Missing accessionNumber")?
            .replace('-', "");
        let accession = token(&acc)?;
        let doc_raw = file["primaryDocument"]
            .as_str()
            .context("Missing primaryDocument")?
            .rsplit('/')
            .next()
            .unwrap_or("");
        let doc = token(doc_raw)?;
        let base = format!("https://www.sec.gov/Archives/edgar/data/{cik_num}/{accession}/{doc}");
        let opts = RequestOpts {
            headers: vec![("User-Agent", SEC_UA)],
            limit: Some(2_000_000),
            ..Default::default()
        };
        let xml_bytes = http.read(&base, &opts)?;
        let xml_str = String::from_utf8(xml_bytes).context("Invalid UTF-8 Form 4 XML")?;
        ensure!(
            !xml_str.to_ascii_uppercase().contains("<!DOCTYPE"),
            "Unsupported XML"
        );
        let parsed = roxmltree::Document::parse(&xml_str).context("Invalid Form 4 XML")?;
        for item in parsed
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "nonDerivativeTransaction")
        {
            result.push(json!({
                "filing": base,
                "date": xml_find_text(item, &["transactionDate", "value"]),
                "code": xml_find_text(item, &["transactionCoding", "transactionCode"]),
                "shares": xml_find_text(item, &["transactionAmounts", "transactionShares", "value"]),
                "price": xml_find_text(item, &["transactionAmounts", "transactionPricePerShare", "value"]),
            }));
        }
    }
    Ok(result)
}

fn edgar_get_form4_trades(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let cik = arg_str(p, "cik", "1045810")?;
    let limit = arg_i64(p, "limit", 1)?;
    Ok(V::Array(edgar_trades_list(http, cik, limit)?))
}

fn edgar_form4_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let cik = arg_str(p, "cik", "1045810")?;
    let data = edgar_trades_list(http, cik, 2)?;
    let mut net = 0.0;
    for x in &data {
        let code = x["code"].as_str().unwrap_or("");
        if matches!(code, "P" | "S") {
            let shares = number_val(&x["shares"])?;
            net += shares * if code == "P" { 1.0 } else { -1.0 };
        }
    }
    let latest_date = data
        .iter()
        .filter_map(|x| x["date"].as_str())
        .max()
        .context("No Form 4 transaction date")?;
    card(
        &format!("form4_{cik}"),
        &format!("CIK {cik} reported purchases minus sales in two latest forms"),
        "SEC",
        net,
        "shares",
        Some(latest_date),
        45,
        None,
    )
}

fn fear_greed_get_index(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let opts = RequestOpts {
        headers: vec![
            ("User-Agent", BROWSER_UA),
            ("Accept", "application/json"),
            ("Referer", "https://edition.cnn.com/"),
        ],
        ..Default::default()
    };
    get_json(
        http,
        "https://production.dataviz.cnn.io/index/fearandgreed/graphdata",
        &opts,
    )?
    .get("fear_and_greed")
    .cloned()
    .context("Missing Fear and Greed index")
}

fn fear_greed_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let r = fear_greed_get_index(http, p)?;
    let ts = r["timestamp"].as_str().context("Missing timestamp")?;
    card(
        "fear_greed",
        "Fear and Greed Index",
        "CNN",
        number_val(&r["score"])?,
        "/100",
        Some(ts),
        5,
        None,
    )
}

fn cboe_index_map(http: &dyn Http, symbol: &str) -> Result<BTreeMap<String, f64>> {
    let rows = get_csv_rows(
        http,
        &format!(
            "https://cdn-api.cboe.com/api/global/us_indices/daily_prices/{}_History.csv",
            token(symbol)?
        ),
        &RequestOpts::default(),
        b',',
    )?;
    let mut out = BTreeMap::new();
    for r in rows {
        let Some(date_raw) = r.get("DATE").filter(|s| !s.is_empty()) else {
            continue;
        };
        let key = NaiveDate::parse_from_str(date_raw, "%m/%d/%Y")
            .context("Invalid Cboe date")?
            .format("%Y-%m-%d")
            .to_string();
        let val_str = r
            .get("CLOSE")
            .filter(|s| !s.is_empty())
            .or_else(|| r.get(symbol))
            .context("Missing Cboe close")?;
        out.insert(key, number_str(val_str)?);
    }
    Ok(out)
}

fn cboe_get_index_history(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "VIX")?;
    Ok(json!(cboe_index_map(http, symbol)?))
}

pub fn recent<T, F>(mut fetch: F) -> Result<(String, T)>
where
    F: FnMut(NaiveDate) -> Result<Option<T>>,
{
    for d in business_days(6) {
        match fetch(d) {
            Ok(Some(res)) => return Ok((d.format("%Y-%m-%d").to_string(), res)),
            Ok(None) => continue,
            Err(err) if is_http_status(&err, &[403, 404]) => continue,
            Err(err) => return Err(err),
        }
    }
    bail!("No recent publication")
}

fn cboe_get_put_call_ratios(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let (d, data) = recent(|day| {
        let url = format!(
            "https://cdn.cboe.com/data/us/options/market_statistics/daily/{}_daily_options",
            day.format("%Y-%m-%d")
        );
        let resp = get_json(http, &url, &RequestOpts::default())?;
        let arr = resp["ratios"].as_array().cloned().unwrap_or_default();
        if arr.is_empty() {
            Ok(None)
        } else {
            Ok(Some(arr))
        }
    })?;
    let mut ratios = Map::new();
    for x in data {
        if let Some(name) = x["name"].as_str() {
            ratios.insert(name.to_owned(), x["value"].clone());
        }
    }
    Ok(json!({"date": d, "ratios": ratios}))
}

fn cboe_vol_card(http: &dyn Http, symbol: &str) -> Result<V> {
    let pts = cboe_index_map(http, symbol)?;
    series(&format!("cboe_{symbol}"), symbol, "Cboe", &pts, "points", 5)
}

fn cboe_get_vix_term_structure(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let mut out = Vec::new();
    for s in ["VIX9D", "VIX", "VIX3M"] {
        out.push(cboe_vol_card(http, s)?);
    }
    Ok(V::Array(out))
}

fn cboe_get_vx_futures(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    static VX_RE: OnceLock<Regex> = OnceLock::new();
    let re = VX_RE.get_or_init(|| Regex::new(r"^VX/[A-Z][0-9]+$").unwrap());
    let (d, mut data) = recent(|day| {
        let opts = RequestOpts {
            query: vec![("dt".into(), day.format("%Y-%m-%d").to_string())],
            ..Default::default()
        };
        let rows = get_csv_rows(
            http,
            "https://www.cboe.com/us/futures/market_statistics/settlement/csv",
            &opts,
            b',',
        )?;
        let filtered: Vec<BTreeMap<String, String>> = rows
            .into_iter()
            .filter(|x| {
                x.get("Product").map(String::as_str) == Some("VX")
                    && x.get("Symbol").is_some_and(|s| re.is_match(s))
            })
            .collect();
        if filtered.is_empty() {
            Ok(None)
        } else {
            Ok(Some(filtered))
        }
    })?;
    data.sort_by(|a, b| {
        a.get("Expiration Date")
            .unwrap_or(&String::new())
            .cmp(b.get("Expiration Date").unwrap_or(&String::new()))
    });
    Ok(json!({"date": d, "contracts": data}))
}

fn cboe_volatility_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "VIX")?;
    cboe_vol_card(http, symbol)
}

fn cboe_put_call_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let r = cboe_get_put_call_ratios(http, p)?;
    let val = number_val(&r["ratios"]["TOTAL PUT/CALL RATIO"])?;
    let date = r["date"].as_str().context("Missing date")?;
    card(
        "cboe_put_call",
        "Total put/call",
        "Cboe",
        val,
        "x",
        Some(date),
        5,
        None,
    )
}

fn cboe_vx_futures_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let r = cboe_get_vx_futures(http, p)?;
    let first = &r["contracts"][0];
    let price = number_val(&first["Price"])?;
    let date = r["date"].as_str().context("Missing date")?;
    card(
        "cboe_vx",
        "Front monthly VX settlement",
        "Cboe",
        price,
        "points",
        Some(date),
        5,
        None,
    )
}

fn finra_shortday(http: &dyn Http, day: NaiveDate) -> Result<Vec<BTreeMap<String, String>>> {
    get_csv_rows(
        http,
        &format!(
            "https://cdn.finra.org/equity/regsho/daily/CNMSshvol{}.txt",
            day.format("%Y%m%d")
        ),
        &RequestOpts::default(),
        b'|',
    )
}

fn finra_many_map(http: &dyn Http, symbols: &[String]) -> Result<Map<String, V>> {
    let (_d, data) = recent(|day| {
        let rows = finra_shortday(http, day)?;
        if rows.is_empty() {
            Ok(None)
        } else {
            Ok(Some(rows))
        }
    })?;
    let mut out = Map::new();
    for x in data {
        if let Some(sym) = x.get("Symbol")
            && symbols.iter().any(|s| s == sym)
        {
            out.insert(sym.clone(), json!(x));
        }
    }
    Ok(out)
}

fn finra_get_many(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbols = arg_list(p, "symbols", &["NVDA", "AAPL"])?;
    Ok(V::Object(finra_many_map(http, &symbols)?))
}

fn finra_get_short_volume(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "NVDA")?;
    finra_many_map(http, &[symbol.to_owned()])?
        .remove(symbol)
        .context("Symbol not found in FINRA short volume")
}

fn finra_get_short_volume_history(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "NVDA")?;
    let days = bound(arg_i64(p, "days", 3)?, 10)?;
    let mut data = Vec::new();
    for d in business_days(days) {
        match finra_shortday(http, d) {
            Ok(rows) => {
                for x in rows {
                    if x.get("Symbol").map(String::as_str) == Some(symbol) {
                        data.push(json!(x));
                    }
                }
            }
            Err(err) if is_http_status(&err, &[403, 404]) => continue,
            Err(err) => return Err(err),
        }
        if data.len() >= days {
            break;
        }
    }
    Ok(V::Array(data))
}

fn finra_short_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "NVDA")?;
    let v = finra_get_short_volume(http, p)?;
    let share = 100.0 * number_val(&v["ShortVolume"])? / number_val(&v["TotalVolume"])?;
    let raw_date = v["Date"].as_str().context("Missing FINRA date")?;
    let iso_date = NaiveDate::parse_from_str(raw_date, "%Y%m%d")
        .context("Invalid FINRA date")?
        .format("%Y-%m-%d")
        .to_string();
    card(
        &format!("finra_{symbol}"),
        &format!("{symbol} short share of reported volume"),
        "FINRA",
        share,
        "%",
        Some(&iso_date),
        5,
        None,
    )
}

pub const ACTIONS: &[ActionDef] = &[
    ActionDef {
        full_name: "yahoo.get_history",
        signature: "(symbol='SPY', period='3mo', interval='1d', include_volume=false)",
        params: &[
            opt("symbol"),
            opt("period"),
            opt("interval"),
            opt("include_volume"),
        ],
        handler: yahoo_get_history,
    },
    ActionDef {
        full_name: "yahoo.yahoo_signal",
        signature: "(symbol='SPY')",
        params: &[opt("symbol")],
        handler: yahoo_signal,
    },
    ActionDef {
        full_name: "real_assets.get_series",
        signature: "(symbol='TTF=F')",
        params: &[opt("symbol")],
        handler: real_assets_get_series,
    },
    ActionDef {
        full_name: "real_assets.get_many",
        signature: "(symbols=('TTF=F', 'BDRY', 'SRUUF', '^SKEW'))",
        params: &[opt_list("symbols")],
        handler: real_assets_get_many,
    },
    ActionDef {
        full_name: "real_assets.real_asset_signal",
        signature: "(symbol='TTF=F')",
        params: &[opt("symbol")],
        handler: real_assets_signal,
    },
    ActionDef {
        full_name: "fed_funds.get_fed_rate_path",
        signature: "(count=3)",
        params: &[opt("count")],
        handler: fed_funds_get_path,
    },
    ActionDef {
        full_name: "fed_funds.fed_path_signal",
        signature: "(months_ahead=1)",
        params: &[opt("months_ahead")],
        handler: fed_funds_signal,
    },
    ActionDef {
        full_name: "options.get_expirations",
        signature: "(symbol='AAPL')",
        params: &[opt("symbol")],
        handler: options_get_expirations,
    },
    ActionDef {
        full_name: "options.get_chain",
        signature: "(symbol='AAPL', expiration=None)",
        params: &[opt("symbol"), opt("expiration")],
        handler: options_get_chain,
    },
    ActionDef {
        full_name: "cftc.list_reports",
        signature: "(contract='088691', limit=8, financial=False)",
        params: &[opt("contract"), opt("limit"), opt("financial")],
        handler: cftc_list_reports,
    },
    ActionDef {
        full_name: "cftc.get_financial_positioning",
        signature: "(contract='13874A')",
        params: &[opt("contract")],
        handler: cftc_get_financial,
    },
    ActionDef {
        full_name: "cftc.cftc_cot_signal",
        signature: "(contract='088691')",
        params: &[opt("contract")],
        handler: cftc_cot_signal,
    },
    ActionDef {
        full_name: "cftc.cftc_tff_signal",
        signature: "(contract='13874A')",
        params: &[opt("contract")],
        handler: cftc_tff_signal,
    },
    ActionDef {
        full_name: "edgar.search_filings",
        signature: "(query='semiconductor', form='10-K', limit=10)",
        params: &[opt("query"), opt("form"), opt("limit")],
        handler: edgar_search_filings,
    },
    ActionDef {
        full_name: "edgar.get_insider_transactions",
        signature: "(cik='1045810', limit=10)",
        params: &[opt("cik"), opt("limit")],
        handler: edgar_get_insider_transactions,
    },
    ActionDef {
        full_name: "edgar.get_form4_trades",
        signature: "(cik='1045810', limit=1)",
        params: &[opt("cik"), opt("limit")],
        handler: edgar_get_form4_trades,
    },
    ActionDef {
        full_name: "edgar.form4_signal",
        signature: "(cik='1045810')",
        params: &[opt("cik")],
        handler: edgar_form4_signal,
    },
    ActionDef {
        full_name: "fear_greed.get_index",
        signature: "()",
        params: &[],
        handler: fear_greed_get_index,
    },
    ActionDef {
        full_name: "fear_greed.fear_greed_signal",
        signature: "()",
        params: &[],
        handler: fear_greed_signal,
    },
    ActionDef {
        full_name: "cboe.get_index_history",
        signature: "(symbol='VIX')",
        params: &[opt("symbol")],
        handler: cboe_get_index_history,
    },
    ActionDef {
        full_name: "cboe.get_put_call_ratios",
        signature: "()",
        params: &[],
        handler: cboe_get_put_call_ratios,
    },
    ActionDef {
        full_name: "cboe.get_vix_term_structure",
        signature: "()",
        params: &[],
        handler: cboe_get_vix_term_structure,
    },
    ActionDef {
        full_name: "cboe.get_vx_futures",
        signature: "()",
        params: &[],
        handler: cboe_get_vx_futures,
    },
    ActionDef {
        full_name: "cboe.cboe_volatility_signal",
        signature: "(symbol='VIX')",
        params: &[opt("symbol")],
        handler: cboe_volatility_signal,
    },
    ActionDef {
        full_name: "cboe.cboe_put_call_signal",
        signature: "()",
        params: &[],
        handler: cboe_put_call_signal,
    },
    ActionDef {
        full_name: "cboe.cboe_vx_futures_signal",
        signature: "()",
        params: &[],
        handler: cboe_vx_futures_signal,
    },
    ActionDef {
        full_name: "finra.get_many",
        signature: "(symbols=('NVDA', 'AAPL'))",
        params: &[opt_list("symbols")],
        handler: finra_get_many,
    },
    ActionDef {
        full_name: "finra.get_short_volume",
        signature: "(symbol='NVDA')",
        params: &[opt("symbol")],
        handler: finra_get_short_volume,
    },
    ActionDef {
        full_name: "finra.get_short_volume_history",
        signature: "(symbol='NVDA', days=3)",
        params: &[opt("symbol"), opt("days")],
        handler: finra_get_short_volume_history,
    },
    ActionDef {
        full_name: "finra.finra_short_signal",
        signature: "(symbol='NVDA')",
        params: &[opt("symbol")],
        handler: finra_short_signal,
    },
];
