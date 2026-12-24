//! Prediction venues, resolution details and public search.
use super::core::{
    ActionDef, CLIENT_UA, Http, RequestOpts, arg_i64, arg_opt_str, arg_req_str, arg_str, bound,
    card, enabled, get_json, number_val, opt, req, series, stamp, token,
};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::{Map, Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::OnceLock,
};
use url::Url;

const GAMMA: &str = "https://gamma-api.polymarket.com/";
const CLOB: &str = "https://clob.polymarket.com/";
const K: &str = "https://api.elections.kalshi.com/trade-api/v2/";

fn pm_list_events(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let limit = bound(arg_i64(p, "limit", 5)?, 100)?;
    let opts = RequestOpts {
        query: vec![
            ("closed".into(), "false".into()),
            ("active".into(), "true".into()),
            ("limit".into(), limit.to_string()),
        ],
        ..Default::default()
    };
    get_json(http, &format!("{GAMMA}events"), &opts)
}

fn pm_get_event(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let id = arg_req_str(p, "event_id")?;
    get_json(
        http,
        &format!("{GAMMA}events/{}", token(id)?),
        &RequestOpts::default(),
    )
}

fn pm_find(http: &dyn Http, query: &str, limit: i64) -> Result<Vec<V>> {
    let opts = RequestOpts {
        query: vec![
            ("q".into(), query.into()),
            ("limit_per_type".into(), bound(limit, 100)?.to_string()),
            ("events_status".into(), "active".into()),
        ],
        ..Default::default()
    };
    Ok(get_json(http, &format!("{GAMMA}public-search"), &opts)?
        .get("events")
        .and_then(V::as_array)
        .cloned()
        .unwrap_or_default())
}

fn pm_search_events(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let query = arg_str(p, "query", "recession")?;
    let limit = arg_i64(p, "limit", 5)?;
    Ok(V::Array(pm_find(http, query, limit)?))
}

fn pm_get_order_book(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let token_id = arg_req_str(p, "token_id")?;
    let opts = RequestOpts {
        query: vec![("token_id".into(), token_id.into())],
        ..Default::default()
    };
    get_json(http, &format!("{CLOB}book"), &opts)
}

fn pm_trail(http: &dyn Http, token_id: &str, interval: &str) -> Result<Vec<V>> {
    let opts = RequestOpts {
        query: vec![
            ("token_id".into(), token_id.into()),
            ("interval".into(), interval.into()),
            ("bucket_seconds".into(), "3600".into()),
        ],
        ..Default::default()
    };
    get_json(
        http,
        "https://data-api.polymarket.com/v2/prices-history",
        &opts,
    )?["data"]
        .as_array()
        .cloned()
        .context("Missing Polymarket prices-history data")
}

fn pm_get_price_history(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let token_id = arg_req_str(p, "token_id")?;
    let interval = arg_str(p, "interval", "1w")?;
    Ok(V::Array(pm_trail(http, token_id, interval)?))
}

fn pm_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let token_id = arg_req_str(p, "token_id")?;
    let pts_raw = pm_trail(http, token_id, "1w")?;
    let mut pts = BTreeMap::new();
    for i in pts_raw {
        pts.insert(
            stamp(number_val(&i["timestamp"])?)?,
            number_val(&i["price"])? * 100.0,
        );
    }
    series(
        &format!("pm_{token_id}"),
        &format!("Outcome token {token_id}"),
        "Polymarket",
        &pts,
        "%",
        1,
    )
}

fn kal_list_series(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let category = arg_str(p, "category", "Economics")?;
    let opts = RequestOpts {
        query: vec![("category".into(), category.into())],
        ..Default::default()
    };
    get_json(http, &format!("{K}series"), &opts)?
        .get("series")
        .cloned()
        .context("Missing Kalshi series")
}

fn kal_markets(
    http: &dyn Http,
    series_ticker: Option<&str>,
    limit: i64,
    cursor: Option<&str>,
) -> Result<V> {
    let mut query = vec![
        ("status".into(), "open".into()),
        ("mve_filter".into(), "exclude".into()),
        ("limit".into(), bound(limit, 1000)?.to_string()),
    ];
    if let Some(st) = series_ticker {
        query.push(("series_ticker".into(), st.into()));
    }
    if let Some(c) = cursor {
        query.push(("cursor".into(), c.into()));
    }
    get_json(
        http,
        &format!("{K}markets"),
        &RequestOpts {
            query,
            ..Default::default()
        },
    )
}

fn kal_list_markets(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let st = arg_opt_str(p, "series_ticker")?;
    let limit = arg_i64(p, "limit", 20)?;
    let cursor = arg_opt_str(p, "cursor")?;
    kal_markets(http, st, limit, cursor)
}

fn kal_list_all_markets(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let st = arg_opt_str(p, "series_ticker")?;
    let max_pages = bound(arg_i64(p, "max_pages", 2)?, 8)?;
    let mut data = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..max_pages {
        let page = kal_markets(http, st, 250, cursor.as_deref())?;
        if let Some(arr) = page["markets"].as_array() {
            data.extend(arr.iter().cloned());
        }
        cursor = page
            .get("cursor")
            .and_then(V::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(json!({"markets": data, "cursor": cursor}))
}

fn kal_get_event(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let ticker = arg_req_str(p, "event_ticker")?;
    let opts = RequestOpts {
        query: vec![("with_nested_markets".into(), "true".into())],
        ..Default::default()
    };
    get_json(http, &format!("{K}events/{}", token(ticker)?), &opts)
}

fn kal_get_market(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let ticker = arg_req_str(p, "ticker")?;
    get_json(
        http,
        &format!("{K}markets/{}", token(ticker)?),
        &RequestOpts::default(),
    )?
    .get("market")
    .cloned()
    .context("Missing Kalshi market")
}

fn kal_get_order_book(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let ticker = arg_req_str(p, "ticker")?;
    get_json(
        http,
        &format!("{K}markets/{}/orderbook", token(ticker)?),
        &RequestOpts::default(),
    )?
    .get("orderbook_fp")
    .cloned()
    .context("Missing Kalshi orderbook_fp")
}

fn kal_get_candlesticks(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let ticker = arg_req_str(p, "ticker")?;
    let series_ticker = arg_req_str(p, "series_ticker")?;
    let start_ts = arg_i64(p, "start_ts", 0)?;
    let end_ts = arg_i64(p, "end_ts", 0)?;
    let period_interval = arg_i64(p, "period_interval", 60)?;
    let opts = RequestOpts {
        query: vec![
            ("start_ts".into(), start_ts.to_string()),
            ("end_ts".into(), end_ts.to_string()),
            ("period_interval".into(), period_interval.to_string()),
        ],
        ..Default::default()
    };
    get_json(
        http,
        &format!(
            "{K}series/{}/markets/{}/candlesticks",
            token(series_ticker)?,
            token(ticker)?
        ),
        &opts,
    )?
    .get("candlesticks")
    .cloned()
    .context("Missing Kalshi candlesticks")
}

fn kal_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let ticker = arg_req_str(p, "ticker")?;
    let m = kal_get_market(http, p)?;
    let title = m["title"].as_str().context("Missing Kalshi title")?;
    card(
        &format!("kalshi_{ticker}"),
        &format!("{title} YES ask"),
        "Kalshi",
        number_val(&m["yes_ask_dollars"])? * 100.0,
        "¢",
        None,
        5,
        None,
    )
}

fn manifold_search(http: &dyn Http, query: &str, limit: i64) -> Result<Vec<V>> {
    let opts = RequestOpts {
        query: vec![
            ("term".into(), query.into()),
            ("limit".into(), bound(limit, 100)?.to_string()),
            ("filter".into(), "open".into()),
        ],
        ..Default::default()
    };
    get_json(
        http,
        "https://api.manifold.markets/v0/search-markets",
        &opts,
    )?
    .as_array()
    .cloned()
    .context("Invalid Manifold response")
}

fn fc_search_manifold(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let query = arg_str(p, "query", "recession")?;
    let limit = arg_i64(p, "limit", 10)?;
    Ok(V::Array(manifold_search(http, query, limit)?))
}

fn metaculus_search(http: &dyn Http, query: &str, limit: i64) -> Result<Vec<V>> {
    let opts = RequestOpts {
        query: vec![
            ("search".into(), query.into()),
            ("limit".into(), bound(limit, 100)?.to_string()),
        ],
        ..Default::default()
    };
    get_json(http, "https://www.metaculus.com/api/posts/", &opts)?["results"]
        .as_array()
        .cloned()
        .context("Missing Metaculus results")
}

fn fc_search_metaculus(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let query = arg_str(p, "query", "recession")?;
    let limit = arg_i64(p, "limit", 5)?;
    Ok(V::Array(metaculus_search(http, query, limit)?))
}

fn fc_search(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let query = arg_str(p, "query", "recession")?;
    let limit = arg_i64(p, "limit", 5)?;
    Ok(json!({
        "manifold": manifold_search(http, query, limit)?,
        "metaculus": metaculus_search(http, query, limit)?,
    }))
}

fn fc_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let query = arg_str(p, "query", "recession")?;
    let items = manifold_search(http, query, 10)?;
    let item = items
        .into_iter()
        .find(|x| x["outcomeType"].as_str() == Some("BINARY") && !x["probability"].is_null())
        .context("No binary Manifold market found")?;
    let id = item["id"].as_str().context("Missing Manifold ID")?;
    let question = item["question"].as_str().context("Missing question")?;
    card(
        &format!("manifold_{id}"),
        question,
        "Manifold (play money)",
        number_val(&item["probability"])? * 100.0,
        "%",
        None,
        5,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn compact(
    ident: &str,
    title: &str,
    p: Option<f64>,
    volume: Option<f64>,
    unit: &str,
    closes: Option<String>,
    rules: Option<String>,
    price_type: &str,
) -> V {
    let prob_pct = p.map(|v| (v * 100.0 * 100000.0).round() / 100000.0);
    json!({
        "id": ident,
        "title": title,
        "probability_pct": prob_pct,
        "volume": volume,
        "volume_unit": unit,
        "closes": closes,
        "rules": rules,
        "price_type": price_type,
    })
}

fn poly_results(http: &dyn Http, query: &str, limit: usize) -> Result<Vec<V>> {
    let mut out = Vec::new();
    for e in pm_find(http, query, limit as i64)? {
        for m in e["markets"].as_array().cloned().unwrap_or_default() {
            if m["closed"].as_bool() == Some(true) || m["outcomePrices"].is_null() {
                continue;
            }
            let outcomes_str = m["outcomes"].as_str().unwrap_or("[]");
            let prices_str = m["outcomePrices"].as_str().unwrap_or("[]");
            let outcomes: Vec<String> = serde_json::from_str(outcomes_str).unwrap_or_default();
            let prices: Vec<V> = serde_json::from_str(prices_str).unwrap_or_default();
            if let Some(idx) = outcomes.iter().position(|o| o == "Yes") {
                let p = prices.get(idx).and_then(|v| number_val(v).ok());
                let vol = m.get("volume").and_then(|v| number_val(v).ok());
                out.push(compact(
                    m["id"].as_str().unwrap_or(""),
                    m["question"].as_str().unwrap_or(""),
                    p,
                    vol,
                    "USD",
                    m.get("endDate").and_then(V::as_str).map(str::to_owned),
                    m.get("description").and_then(V::as_str).map(str::to_owned),
                    "YES outcome",
                ));
                if out.len() >= limit {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

fn kal_results(http: &dyn Http, query: &str, limit: usize) -> Result<Vec<V>> {
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    let word_re = WORD_RE.get_or_init(|| Regex::new("[a-z0-9]+").unwrap());
    let stop: BTreeSet<&str> = ["us", "the", "a", "in", "will", "be"].into_iter().collect();
    let lower_q = query.to_ascii_lowercase();
    let terms: BTreeSet<&str> = word_re
        .find_iter(&lower_q)
        .map(|m| m.as_str())
        .filter(|w| !stop.contains(w))
        .collect();
    let opts = RequestOpts {
        limit: Some(50_000_000),
        ..Default::default()
    };
    let series_list = get_json(http, &format!("{K}series"), &opts)?["series"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut matches: Vec<V> = series_list
        .into_iter()
        .filter(|x| {
            if terms.is_empty() {
                return false;
            }
            let title_lc = x["title"].as_str().unwrap_or("").to_ascii_lowercase();
            let title_words: BTreeSet<&str> =
                word_re.find_iter(&title_lc).map(|m| m.as_str()).collect();
            terms.is_subset(&title_words)
        })
        .collect();
    matches.sort_by_key(|x| x["title"].as_str().map_or(0, str::len));
    let mut out = Vec::new();
    for s in matches.into_iter().take(6) {
        let Some(ticker) = s["ticker"].as_str() else {
            continue;
        };
        let page = kal_markets(http, Some(ticker), limit as i64, None)?;
        for m in page["markets"].as_array().cloned().unwrap_or_default() {
            let bid = m.get("yes_bid_dollars").and_then(|v| number_val(v).ok());
            let ask = m.get("yes_ask_dollars").and_then(|v| number_val(v).ok());
            let mid = match (bid, ask) {
                (Some(b), Some(a)) if b > 0.0 && a < 1.0 => Some((b + a) / 2.0),
                _ => None,
            };
            let vol = m.get("volume_fp").and_then(|v| number_val(v).ok());
            out.push(compact(
                m["ticker"].as_str().unwrap_or(""),
                m["title"].as_str().unwrap_or(""),
                mid,
                vol,
                "contracts",
                m.get("close_time").and_then(V::as_str).map(str::to_owned),
                m.get("rules_primary")
                    .and_then(V::as_str)
                    .map(str::to_owned),
                "YES midpoint",
            ));
            if out.len() >= limit {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

fn manifold_results(http: &dyn Http, query: &str, limit: usize) -> Result<Vec<V>> {
    let mut out = Vec::new();
    for m in manifold_search(http, query, limit as i64)? {
        if m["outcomeType"].as_str() == Some("BINARY") {
            let closes = m
                .get("closeTime")
                .and_then(|v| number_val(v).ok())
                .and_then(|ms| stamp(ms / 1000.0).ok());
            out.push(compact(
                m["id"].as_str().unwrap_or(""),
                m["question"].as_str().unwrap_or(""),
                m.get("probability").and_then(|v| number_val(v).ok()),
                m.get("volume").and_then(|v| number_val(v).ok()),
                "play money",
                closes,
                m.get("url").and_then(V::as_str).map(str::to_owned),
                "play money",
            ));
            if out.len() >= limit {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn search(http: &dyn Http, folder: &Path, query: &str, limit: i64) -> Result<V> {
    let allow = enabled(folder)?;
    let limit = bound(limit, 20)?;
    let mut markets = Map::new();
    let mut unavailable = Map::new();
    let mut skipped = Vec::new();
    for (name, key) in [
        ("polymarket", "polymarket"),
        ("kalshi", "kalshi"),
        ("manifold", "forecast_crowd"),
    ] {
        if !allow.contains(key) {
            skipped.push(json!(key));
            continue;
        }
        let res = match name {
            "polymarket" => poly_results(http, query, limit),
            "kalshi" => kal_results(http, query, limit),
            _ => manifold_results(http, query, limit),
        };
        match res {
            Ok(rows) => {
                markets.insert(name.into(), V::Array(rows));
            }
            Err(err) => {
                unavailable.insert(name.into(), json!(err.to_string()));
            }
        }
    }
    Ok(json!({
        "markets": markets,
        "unavailable": unavailable,
        "skipped": skipped,
        "summary_line": "Compare deadlines and resolution rules. These questions can differ. Manifold uses play money.",
    }))
}

fn web_search(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    static RES_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let res_re = RES_RE.get_or_init(|| {
        Regex::new(r#"(?s)class="result__a"[^>]+href="([^"]+)"[^>]*>(.*?)</a>"#).unwrap()
    });
    let tag_re = TAG_RE.get_or_init(|| Regex::new("<[^>]+>").unwrap());
    let query = arg_str(p, "query", "Federal Reserve")?;
    let limit = bound(arg_i64(p, "limit", 5)?, 100)?;
    let opts = RequestOpts {
        query: vec![("q".into(), query.into())],
        headers: vec![("User-Agent", CLIENT_UA)],
        ..Default::default()
    };
    let bytes = http.read("https://html.duckduckgo.com/html/", &opts)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut hits = Vec::new();
    for cap in res_re.captures_iter(&text) {
        let raw_href = html_escape::decode_html_entities(&cap[1]);
        let target = Url::parse(&format!("https://html.duckduckgo.com{raw_href}"))
            .or_else(|_| Url::parse(&raw_href))
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "uddg")
                    .map(|(_, v)| v.into_owned())
            })
            .unwrap_or_else(|| raw_href.into_owned());
        if target.starts_with("https://") {
            let stripped = tag_re.replace_all(&cap[2], "");
            let title = html_escape::decode_html_entities(&stripped).into_owned();
            hits.push(json!({"url": target, "title": title}));
            if hits.len() >= limit {
                break;
            }
        }
    }
    Ok(V::Array(hits))
}

pub fn web_fetch_page_url(http: &dyn Http, url: &str) -> Result<String> {
    static SCRIPT_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let script_re = SCRIPT_RE
        .get_or_init(|| Regex::new(r"(?is)<(script|style)\b.*?</(?:script|style)>").unwrap());
    let tag_re = TAG_RE.get_or_init(|| Regex::new("<[^>]+>").unwrap());
    let parsed = Url::parse(url).context("Use an approved public research site")?;
    let host = parsed.host_str().unwrap_or("");
    let approved = matches!(
        host,
        "www.federalreserve.gov"
            | "www.sec.gov"
            | "home.treasury.gov"
            | "www.bls.gov"
            | "www.bis.org"
    );
    ensure!(
        approved && parsed.scheme() == "https" && parsed.port().is_none(),
        "Use an approved public research site"
    );
    let opts = RequestOpts {
        limit: Some(2_000_000),
        ..Default::default()
    };
    let body = String::from_utf8_lossy(&http.read(url, &opts)?).into_owned();
    let no_script = script_re.replace_all(&body, "");
    let stripped = tag_re.replace_all(&no_script, " ");
    let decoded = html_escape::decode_html_entities(&stripped);
    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(collapsed.chars().take(20000).collect())
}

fn web_fetch_page(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let url = arg_str(p, "url", "https://www.federalreserve.gov/")?;
    Ok(json!(web_fetch_page_url(http, url)?))
}

pub const ACTIONS: &[ActionDef] = &[
    ActionDef {
        full_name: "polymarket.list_events",
        signature: "(limit=5)",
        params: &[opt("limit")],
        handler: pm_list_events,
    },
    ActionDef {
        full_name: "polymarket.get_event",
        signature: "(event_id)",
        params: &[req("event_id")],
        handler: pm_get_event,
    },
    ActionDef {
        full_name: "polymarket.search_events",
        signature: "(query='recession', limit=5)",
        params: &[opt("query"), opt("limit")],
        handler: pm_search_events,
    },
    ActionDef {
        full_name: "polymarket.get_order_book",
        signature: "(token_id)",
        params: &[req("token_id")],
        handler: pm_get_order_book,
    },
    ActionDef {
        full_name: "polymarket.get_price_history",
        signature: "(token_id, interval='1w')",
        params: &[req("token_id"), opt("interval")],
        handler: pm_get_price_history,
    },
    ActionDef {
        full_name: "polymarket.polymarket_signal",
        signature: "(token_id)",
        params: &[req("token_id")],
        handler: pm_signal,
    },
    ActionDef {
        full_name: "kalshi.list_series",
        signature: "(category='Economics')",
        params: &[opt("category")],
        handler: kal_list_series,
    },
    ActionDef {
        full_name: "kalshi.list_markets",
        signature: "(series_ticker=None, limit=20, cursor=None)",
        params: &[opt("series_ticker"), opt("limit"), opt("cursor")],
        handler: kal_list_markets,
    },
    ActionDef {
        full_name: "kalshi.list_all_markets",
        signature: "(series_ticker=None, max_pages=2)",
        params: &[opt("series_ticker"), opt("max_pages")],
        handler: kal_list_all_markets,
    },
    ActionDef {
        full_name: "kalshi.get_event",
        signature: "(event_ticker)",
        params: &[req("event_ticker")],
        handler: kal_get_event,
    },
    ActionDef {
        full_name: "kalshi.get_market",
        signature: "(ticker)",
        params: &[req("ticker")],
        handler: kal_get_market,
    },
    ActionDef {
        full_name: "kalshi.get_order_book",
        signature: "(ticker)",
        params: &[req("ticker")],
        handler: kal_get_order_book,
    },
    ActionDef {
        full_name: "kalshi.get_candlesticks",
        signature: "(ticker, series_ticker, start_ts, end_ts, period_interval=60)",
        params: &[
            req("ticker"),
            req("series_ticker"),
            req("start_ts"),
            req("end_ts"),
            opt("period_interval"),
        ],
        handler: kal_get_candlesticks,
    },
    ActionDef {
        full_name: "kalshi.kalshi_signal",
        signature: "(ticker)",
        params: &[req("ticker")],
        handler: kal_signal,
    },
    ActionDef {
        full_name: "forecast_crowd.search_manifold",
        signature: "(query='recession', limit=10)",
        params: &[opt("query"), opt("limit")],
        handler: fc_search_manifold,
    },
    ActionDef {
        full_name: "forecast_crowd.search_metaculus",
        signature: "(query='recession', limit=5)",
        params: &[opt("query"), opt("limit")],
        handler: fc_search_metaculus,
    },
    ActionDef {
        full_name: "forecast_crowd.search",
        signature: "(query='recession', limit=5)",
        params: &[opt("query"), opt("limit")],
        handler: fc_search,
    },
    ActionDef {
        full_name: "forecast_crowd.crowd_forecast_signal",
        signature: "(query='recession')",
        params: &[opt("query")],
        handler: fc_signal,
    },
    ActionDef {
        full_name: "web.search",
        signature: "(query='Federal Reserve', limit=5)",
        params: &[opt("query"), opt("limit")],
        handler: web_search,
    },
    ActionDef {
        full_name: "web.fetch_page",
        signature: "(url='https://www.federalreserve.gov/')",
        params: &[opt("url")],
        handler: web_fetch_page,
    },
];
