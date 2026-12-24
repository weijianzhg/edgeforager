//! Public reports, action registry, topic snapshots, and smoke checks.
use super::{
    core::{ActionDef, Http, all_providers, bound, enabled, now_iso, validate_params},
    crypto, economy, global_data, predictions, securities,
};
use anyhow::{Result, bail, ensure};
use serde_json::{Map, Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

pub const TOPICS: &[(&str, &[&str])] = &[
    (
        "recession",
        &[
            "fred.fred_signal",
            "fred.fred_signal:BAMLH0A0HYM2",
            "fred.fred_signal:UNRATE",
            "cboe.cboe_volatility_signal",
            "nyfed.nyfed_liquidity_signal",
            "zillow.zillow_signal",
        ],
    ),
    (
        "fed_rates",
        &[
            "fed_funds.fed_path_signal",
            "fred.fred_signal:DFF",
            "fred.fred_signal:DGS2",
            "nyfed.nyfed_liquidity_signal:SOFR",
            "fiscal_data.tga_signal",
            "fiscal_data.auction_signal",
        ],
    ),
    (
        "gold",
        &[
            "yahoo.yahoo_signal:GC=F",
            "yahoo.yahoo_signal:SI=F",
            "sge_gold.shanghai_gold_signal",
            "cftc.cftc_cot_signal",
            "fred.fred_signal:DGS10",
        ],
    ),
    (
        "btc_crypto",
        &[
            "yahoo.yahoo_signal:BTC-USD",
            "crypto_oi.crypto_oi_signal",
            "hyperliquid.hyperliquid_funding_signal",
            "defillama.stablecoin_signal",
            "defi_yields.defi_yield_signal",
            "btc_mining.btc_mining_signal",
        ],
    ),
    (
        "ai_bubble",
        &[
            "gpu_cloud.gpu_cloud_signal",
            "gpu_spot.gpu_spot_signal",
            "openrouter.token_price_signal",
            "yahoo.yahoo_signal:NVDA",
            "finra.finra_short_signal",
            "yahoo.yahoo_signal:QQQ",
        ],
    ),
    (
        "china_macro",
        &[
            "china_macro.china_macro_signal",
            "china_futures.china_futures_signal:RB",
            "sge_gold.shanghai_gold_signal",
            "yahoo.yahoo_signal:FXI",
        ],
    ),
    (
        "us_equities",
        &[
            "yahoo.yahoo_signal",
            "yahoo.yahoo_signal:QQQ",
            "cboe.cboe_volatility_signal",
            "cboe.cboe_put_call_signal",
            "fear_greed.fear_greed_signal",
            "cftc.cftc_tff_signal",
        ],
    ),
    (
        "geopolitics",
        &[
            "yahoo.yahoo_signal:BZ=F",
            "yahoo.yahoo_signal:GC=F",
            "real_assets.real_asset_signal",
            "china_futures.china_futures_signal",
            "cboe.cboe_volatility_signal",
        ],
    ),
    (
        "energy_shipping",
        &[
            "real_assets.real_asset_signal",
            "real_assets.real_asset_signal:BDRY",
            "china_futures.china_futures_signal",
            "yahoo.yahoo_signal:CL=F",
            "yahoo.yahoo_signal:BZ=F",
        ],
    ),
];

pub const CHECKS: &[(&str, &str)] = &[
    ("polymarket", "list_events"),
    ("kalshi", "list_markets"),
    ("forecast_crowd", "search_manifold"),
    ("web", "fetch_page"),
    ("yahoo", "get_history"),
    ("options", "get_expirations"),
    ("cftc", "list_reports"),
    ("cboe", "cboe_volatility_signal"),
    ("edgar", "get_insider_transactions"),
    ("finra", "get_short_volume"),
    ("fear_greed", "get_index"),
    ("treasury", "latest_yield_curve"),
    ("fred", "fred_signal"),
    ("bis", "get_credit_to_gdp"),
    ("worldbank", "get_indicator"),
    ("fiscal_data", "tga_signal"),
    ("nyfed", "get_reference_rates"),
    ("fed_funds", "fed_path_signal"),
    ("zillow", "zillow_signal"),
    ("real_assets", "get_series"),
    ("eastmoney", "get_history"),
    ("china_macro", "get_cny_fixing"),
    ("china_futures", "get_quote"),
    ("sge_gold", "get_quote"),
    ("coingecko", "get_prices"),
    ("deribit", "get_order_book"),
    ("hyperliquid", "list_assets"),
    ("crypto_oi", "get_venue"),
    ("defillama", "list_chains"),
    ("defi_yields", "defi_yield_signal"),
    ("btc_mining", "get_fees"),
    ("gpu_spot", "get_akash_quote"),
    ("gpu_cloud", "get_quote"),
    ("openrouter", "token_price_signal"),
];

pub fn all_actions() -> Vec<&'static ActionDef> {
    let mut out = Vec::with_capacity(140);
    out.extend(crypto::ACTIONS.iter());
    out.extend(economy::ACTIONS.iter());
    out.extend(global_data::ACTIONS.iter());
    out.extend(predictions::ACTIONS.iter());
    out.extend(securities::ACTIONS.iter());
    out
}

pub fn find_action(provider: &str, action: &str) -> Option<&'static ActionDef> {
    let full = format!("{provider}.{action}");
    all_actions().into_iter().find(|a| a.full_name == full)
}

pub fn topics_json() -> V {
    let mut map = Map::new();
    for &(name, specs) in TOPICS {
        map.insert(name.to_owned(), json!(specs));
    }
    V::Object(map)
}

pub fn required_providers(provider: &str, action: &str) -> BTreeSet<String> {
    let mut req = BTreeSet::new();
    req.insert(provider.to_owned());
    if matches!(provider, "real_assets" | "fed_funds")
        || matches!(
            (provider, action),
            ("sge_gold", "get_premium") | ("china_macro", "get_cnh_spread")
        )
    {
        req.insert("yahoo".to_owned());
    }
    if (provider, action) == ("china_macro", "get_futures") {
        req.insert("china_futures".to_owned());
    }
    if provider == "china_macro" && matches!(action, "get_stock_connect" | "get_margin_balance") {
        req.insert("eastmoney".to_owned());
    }
    req
}

pub fn catalogue(folder: &Path, provider: &str) -> Result<V> {
    let allow = enabled(folder)?;
    let actions = all_actions();
    let mut out = Vec::new();
    for (key, label) in all_providers() {
        if !provider.is_empty() && key != provider {
            continue;
        }
        let prefix = format!("{key}.");
        let mut methods = Map::new();
        for a in &actions {
            if let Some(short) = a.full_name.strip_prefix(&prefix) {
                methods.insert(short.to_owned(), json!(a.signature));
            }
        }
        out.push(json!({
            "id": key,
            "label": label,
            "enabled": allow.contains(&key),
            "actions": methods,
        }));
    }
    ensure!(!out.is_empty(), "Unknown source");
    Ok(json!({"providers": out}))
}

pub fn call_action(
    http: &dyn Http,
    provider: &str,
    action: &str,
    params: &Map<String, V>,
) -> Result<V> {
    let Some(def) = find_action(provider, action) else {
        bail!("Unknown action or invalid parameters. See sources providers.");
    };
    validate_params(def, params)?;
    let result = (def.handler)(http, params)?;
    let empty = match &result {
        V::Null => true,
        V::Array(a) => a.is_empty(),
        V::Object(m) => m.is_empty(),
        _ => false,
    };
    ensure!(!empty, "No observations returned");
    Ok(result)
}

pub fn signal(
    http: &dyn Http,
    folder: &Path,
    provider: &str,
    action: &str,
    params: &Map<String, V>,
    max_items: i64,
) -> Result<V> {
    let allow = enabled(folder)?;
    let missing: Vec<String> = required_providers(provider, action)
        .difference(&allow)
        .cloned()
        .collect();
    if !missing.is_empty() {
        bail!(
            "{} disabled or unknown. Check Data providers.",
            missing.join(", ")
        );
    }
    let size = bound(max_items, 1000)?;
    let result = call_action(http, provider, action, params)?;
    if let V::Array(mut items) = result {
        items.truncate(size);
        return Ok(V::Array(items));
    }
    Ok(result)
}

pub fn batch(
    http: Arc<dyn Http>,
    folder: &Path,
    specs: &[String],
    jobs: usize,
    timeout_secs: f64,
) -> Result<(BTreeMap<String, V>, BTreeMap<String, String>)> {
    ensure!(
        (1..=8).contains(&jobs) && (1.0..=600.0).contains(&timeout_secs),
        "Invalid job count or timeout"
    );
    let mut values = BTreeMap::new();
    let mut errors = BTreeMap::new();
    if specs.is_empty() {
        return Ok((values, errors));
    }

    let queue = Arc::new(Mutex::new(specs.to_vec()));
    let (tx, rx) = mpsc::channel::<(String, Result<V>)>();
    let workers = jobs.min(specs.len());
    for _ in 0..workers {
        let q = queue.clone();
        let tx = tx.clone();
        let http = http.clone();
        let dir = folder.to_path_buf();
        std::thread::spawn(move || {
            loop {
                let spec = {
                    let mut guard = q.lock().unwrap();
                    if guard.is_empty() {
                        break;
                    }
                    guard.remove(0)
                };
                let res = (|| -> Result<V> {
                    let (key, arg) = match spec.split_once(':') {
                        Some((k, a)) => (k, Some(a)),
                        None => (spec.as_str(), None),
                    };
                    let (p, a) = key
                        .split_once('.')
                        .ok_or_else(|| anyhow::anyhow!("Invalid spec {spec}"))?;
                    let mut params = Map::new();
                    if let Some(arg) = arg
                        && let Some(def) = find_action(p, a)
                        && let Some(first) = def.params.first()
                    {
                        params.insert(first.name.to_owned(), json!(arg));
                    }
                    signal(http.as_ref(), &dir, p, a, &params, 30)
                })();
                let _ = tx.send((spec, res));
            }
        });
    }
    drop(tx);

    let deadline = Instant::now() + Duration::from_secs_f64(timeout_secs);
    let mut received = BTreeSet::new();
    while received.len() < specs.len() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining) {
            Ok((spec, Ok(v))) => {
                received.insert(spec.clone());
                values.insert(spec, v);
            }
            Ok((spec, Err(err))) => {
                received.insert(spec.clone());
                let msg = err.to_string();
                let short: String = msg.chars().take(180).collect();
                errors.insert(
                    spec,
                    if short.is_empty() {
                        "Error".into()
                    } else {
                        short
                    },
                );
            }
            Err(_) => break,
        }
    }
    for spec in specs {
        if !received.contains(spec) {
            errors.insert(spec.clone(), "Timeout".into());
        }
    }
    Ok((values, errors))
}

pub fn snapshot(http: Arc<dyn Http>, folder: &Path, topic: &str, timeout_secs: f64) -> Result<V> {
    let Some(&(_, specs)) = TOPICS.iter().find(|&&(t, _)| t == topic) else {
        bail!(
            "Unknown topic '{topic}'. Run 'edgeforager sources topics' to list available topics."
        );
    };
    let allow = enabled(folder)?;
    let mut runnable = Vec::new();
    let mut skipped_set = BTreeSet::new();
    for &spec in specs {
        let key = spec.split(':').next().unwrap_or(spec);
        let (p, a) = key.split_once('.').unwrap_or((key, ""));
        let missing: Vec<String> = required_providers(p, a)
            .difference(&allow)
            .cloned()
            .collect();
        if !missing.is_empty() {
            skipped_set.extend(missing);
        } else {
            runnable.push(spec.to_owned());
        }
    }
    let skipped: Vec<String> = skipped_set.into_iter().collect();
    let (values, missing) = batch(http, folder, &runnable, 4, timeout_secs)?;
    let mut cards = Vec::new();
    for spec in &runnable {
        if let Some(v) = values.get(spec) {
            cards.push(v.clone());
        }
    }
    let mut notes = Vec::new();
    if topic == "us_equities" {
        let d1 = values
            .get("yahoo.yahoo_signal")
            .and_then(|v| v.get("delta_7d"))
            .and_then(V::as_f64);
        let d2 = values
            .get("yahoo.yahoo_signal:QQQ")
            .and_then(|v| v.get("delta_7d"))
            .and_then(V::as_f64);
        if let (Some(a), Some(b)) = (d1, d2)
            && a * b < 0.0
        {
            notes.push("SPY and QQQ moved in opposite directions over the past week.");
        }
    }
    Ok(json!({
        "topic": topic,
        "generated_at": now_iso(),
        "cards": cards,
        "unavailable": missing,
        "skipped": skipped,
        "divergences": notes,
    }))
}

pub fn smoke(
    http: Arc<dyn Http>,
    folder: &Path,
    only: Option<&[String]>,
    jobs: usize,
    check_timeout_secs: f64,
) -> Result<V> {
    let check_map: BTreeMap<&str, &str> = CHECKS.iter().copied().collect();
    let providers: Vec<String> = match only {
        Some(list) => {
            for p in list {
                ensure!(check_map.contains_key(p.as_str()), "Unknown provider '{p}'");
            }
            list.to_vec()
        }
        None => CHECKS.iter().map(|(p, _)| (*p).to_owned()).collect(),
    };
    let allow = enabled(folder)?;
    let eligible: BTreeSet<String> = providers
        .iter()
        .filter(|p| {
            let act = check_map[p.as_str()];
            required_providers(p, act).is_subset(&allow)
        })
        .cloned()
        .collect();
    let specs: Vec<String> = providers
        .iter()
        .filter(|p| eligible.contains(p.as_str()))
        .map(|p| format!("{p}.{}", check_map[p.as_str()]))
        .collect();
    let (_, errors) = batch(http, folder, &specs, jobs, check_timeout_secs)?;
    let rows: Vec<V> = providers
        .iter()
        .map(|p| {
            let act = check_map[p.as_str()];
            let key = format!("{p}.{act}");
            let status = if !eligible.contains(p) {
                "SKIP"
            } else if errors.contains_key(&key) {
                "FAIL"
            } else {
                "PASS"
            };
            json!({
                "provider": p,
                "action": act,
                "status": status,
                "error": errors.get(&key),
            })
        })
        .collect();
    Ok(json!({"providers": rows}))
}

fn format_delta(v: f64) -> String {
    let sign = if v < 0.0 { "-" } else { "+" };
    let abs = v.abs();
    if abs == 0.0 {
        return "+0".to_owned();
    }
    let formatted = if !(1e-4..1e5).contains(&abs) {
        let s = format!("{abs:.4e}");
        let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let mant = mant.trim_end_matches('0').trim_end_matches('.');
        let exp_num: i32 = exp.parse().unwrap_or(0);
        format!("{mant}e{exp_num:+03}")
    } else {
        let digits = abs.log10().floor() as i32;
        let dec = (4 - digits).max(0) as usize;
        let s = format!("{abs:.dec$}");
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s
        }
    };
    format!("{sign}{formatted}")
}

pub fn render(payload: &V) -> String {
    let topic = payload["topic"].as_str().unwrap_or("");
    let title: String = topic
        .replace('_', " ")
        .split_whitespace()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut lines = vec![format!(
        "# {title} · {}",
        payload["generated_at"].as_str().unwrap_or("")
    )];
    if let Some(cards) = payload["cards"].as_array() {
        for c in cards {
            let prefix = if c["stale"].as_bool() == Some(true) {
                "- Older reading · "
            } else {
                "- "
            };
            let mut text = format!("{prefix}{}", c["summary_line"].as_str().unwrap_or(""));
            for days in [7, 30] {
                if let Some(delta) = c.get(format!("delta_{days}d")).and_then(V::as_f64) {
                    text.push_str(&format!(" · {days}d change {}", format_delta(delta)));
                }
            }
            lines.push(text);
        }
    }
    if let Some(skipped) = payload["skipped"].as_array() {
        let names: Vec<&str> = skipped.iter().filter_map(V::as_str).collect();
        if !names.is_empty() {
            lines.push(format!("Disabled: {}", names.join(", ")));
        }
    }
    if let Some(unavail) = payload["unavailable"].as_object()
        && !unavail.is_empty()
    {
        let names: Vec<&str> = unavail.keys().map(String::as_str).collect();
        lines.push(format!("Unavailable: {}", names.join(", ")));
    }
    if let Some(divs) = payload["divergences"].as_array() {
        for d in divs {
            if let Some(s) = d.as_str() {
                lines.push(s.to_owned());
            }
        }
    }
    lines.join("\n")
}
