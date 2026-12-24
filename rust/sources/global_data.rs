//! China prices, GPU rental quotes and language model list prices.
use super::{
    core::{
        ActionDef, Http, RequestOpts, arg_list, arg_str, business_days, card, get_json, median,
        number_str, number_val, opt, opt_list, series, stamp,
    },
    securities::yahoo_history_raw,
};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde_json::{Map, Value as V, json};
use std::{collections::BTreeMap, sync::OnceLock};

const CONTRACTS: &[(&str, (u32, &str))] = &[
    ("EC", (142, "points")),
    ("LC", (225, "CNY/t")),
    ("LH", (114, "CNY/t")),
    ("RB", (113, "CNY/t")),
    ("HC", (113, "CNY/t")),
    ("I", (114, "CNY/t")),
    ("JM", (114, "CNY/t")),
    ("CU", (113, "CNY/t")),
    ("SC", (142, "CNY/bbl")),
];

fn eastmoney_bars_map(http: &dyn Http, secid: &str) -> Result<BTreeMap<String, f64>> {
    static SECID_RE: OnceLock<Regex> = OnceLock::new();
    let re = SECID_RE.get_or_init(|| Regex::new(r"^[01]\.[0-9]{6}$").unwrap());
    ensure!(re.is_match(secid), "Expected market.code");
    let opts = RequestOpts {
        query: vec![
            ("reportName".into(), "RPTA_WEB_RZRQ_GGMX".into()),
            ("columns".into(), "SCODE,SPJ,DATE".into()),
            ("pageSize".into(), "90".into()),
            ("sortColumns".into(), "DATE".into()),
            ("sortTypes".into(), "-1".into()),
            ("filter".into(), format!(r#"(SCODE="{}")"#, &secid[2..])),
        ],
        ..Default::default()
    };
    let data = get_json(
        http,
        "https://datacenter-web.eastmoney.com/api/data/v1/get",
        &opts,
    )?;
    let rows = data["result"]["data"]
        .as_array()
        .context("Missing Eastmoney data")?;
    let mut out = BTreeMap::new();
    for r in rows {
        if !r["SPJ"].is_null()
            && let Some(date) = r["DATE"].as_str()
            && date.len() >= 10
        {
            out.insert(date[..10].to_owned(), number_val(&r["SPJ"])?);
        }
    }
    Ok(out)
}

fn eastmoney_get_history(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let secid = arg_str(p, "secid", "1.600519")?;
    Ok(json!(eastmoney_bars_map(http, secid)?))
}

fn eastmoney_get_quote(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let secid = arg_str(p, "secid", "1.600519")?;
    let pts = eastmoney_bars_map(http, secid)?;
    let (day, &last) = pts
        .iter()
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .context("No Eastmoney quotes")?;
    Ok(json!({
        "symbol": secid,
        "last": last,
        "date": day,
        "kind": "daily close",
    }))
}

fn eastmoney_flow(
    http: &dyn Http,
    host: &str,
    path: &str,
    query: Vec<(String, String)>,
    field: &str,
) -> Result<V> {
    for source in [host, "push2delay"] {
        let opts = RequestOpts {
            query: query.clone(),
            ..Default::default()
        };
        match get_json(
            http,
            &format!("https://{source}.eastmoney.com/api/qt/{path}"),
            &opts,
        ) {
            Ok(data) => {
                let result = data.get("data").and_then(|d| d.get(field));
                let non_empty = match result {
                    Some(V::Array(a)) => !a.is_empty(),
                    Some(V::Object(m)) => !m.is_empty(),
                    Some(V::String(s)) => !s.is_empty(),
                    Some(V::Null) | None => false,
                    Some(_) => true,
                };
                if non_empty {
                    let mut obj = Map::new();
                    obj.insert("feed".into(), json!(source));
                    obj.insert(field.into(), result.unwrap().clone());
                    return Ok(V::Object(obj));
                }
            }
            Err(err) => {
                if source == "push2delay" {
                    return Err(err);
                }
            }
        }
    }
    bail!("Eastmoney has no flow data for this selection")
}

fn eastmoney_get_fund_flow(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let secid = arg_str(p, "secid", "1.600519")?;
    eastmoney_flow(
        http,
        "push2his",
        "stock/fflow/daykline/get",
        vec![
            ("secid".into(), secid.into()),
            ("klt".into(), "101".into()),
            ("lmt".into(), "10".into()),
            ("fields1".into(), "f1,f2,f3,f7".into()),
            (
                "fields2".into(),
                "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61".into(),
            ),
        ],
        "klines",
    )
}

fn eastmoney_list_sector_fund_flow(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    eastmoney_flow(
        http,
        "push2",
        "clist/get",
        vec![
            ("pn".into(), "1".into()),
            ("pz".into(), "10".into()),
            ("np".into(), "1".into()),
            ("invt".into(), "2".into()),
            ("fid".into(), "f62".into()),
            ("po".into(), "1".into()),
            ("fltt".into(), "2".into()),
            ("fs".into(), "m:90+t:2".into()),
            ("fields".into(), "f3,f12,f14,f62,f184".into()),
        ],
        "diff",
    )
}

fn china_macro_get_bond_yields(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let opts = RequestOpts {
        query: vec![("pageSize".into(), "30".into())],
        ..Default::default()
    };
    get_json(
        http,
        "https://www.chinamoney.com.cn/ags/ms/cm-u-bk-currency/SddsIntrRateGovYldHis",
        &opts,
    )?
    .get("records")
    .cloned()
    .context("Missing China bond yields")
}

fn china_cny_fix_map(http: &dyn Http) -> Result<BTreeMap<String, f64>> {
    let opts = RequestOpts {
        query: vec![("pageSize".into(), "30".into())],
        ..Default::default()
    };
    let r = get_json(
        http,
        "https://www.chinamoney.com.cn/ags/ms/cm-u-bk-ccpr/CcprHisNew",
        &opts,
    )?;
    let idx = r["data"]["head"]
        .as_array()
        .context("Missing ChinaMoney head")?
        .iter()
        .position(|v| v.as_str() == Some("USD/CNY"))
        .context("Missing USD/CNY column")?;
    let mut out = BTreeMap::new();
    for x in r["records"]
        .as_array()
        .context("Missing ChinaMoney records")?
    {
        if let Some(d) = x["date"].as_str() {
            out.insert(d.to_owned(), number_val(&x["values"][idx])?);
        }
    }
    Ok(out)
}

fn china_macro_get_cny_fixing(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(json!(china_cny_fix_map(http)?))
}

fn china_macro_get_cnh_spread(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let (_, _, a) = yahoo_history_raw(http, "CNH=X", "3mo", "1d")?;
    let (_, _, b) = yahoo_history_raw(http, "CNY=X", "3mo", "1d")?;
    let offshore: BTreeMap<String, f64> = a
        .into_iter()
        .map(|(k, v)| (k[..10.min(k.len())].to_owned(), v))
        .collect();
    let onshore: BTreeMap<String, f64> = b
        .into_iter()
        .map(|(k, v)| (k[..10.min(k.len())].to_owned(), v))
        .collect();
    let mut out = BTreeMap::new();
    for (d, off) in &offshore {
        if let Some(on) = onshore.get(d) {
            out.insert(d.clone(), off - on);
        }
    }
    Ok(json!(out))
}

fn china_macro_get_margin_balance(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let opts = RequestOpts {
        query: vec![
            ("reportName".into(), "RPTA_RZRQ_LSHJ".into()),
            ("columns".into(), "ALL".into()),
            ("sortColumns".into(), "DIM_DATE".into()),
            ("sortTypes".into(), "-1".into()),
            ("pageSize".into(), "20".into()),
        ],
        ..Default::default()
    };
    get_json(
        http,
        "https://datacenter-web.eastmoney.com/api/data/v1/get",
        &opts,
    )?["result"]["data"]
        .clone()
        .as_array()
        .cloned()
        .map(V::Array)
        .context("Missing margin balance data")
}

fn china_macro_get_stock_connect(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let opts = RequestOpts {
        query: vec![
            ("fields1".into(), "f1,f2,f3,f4".into()),
            ("fields2".into(), "f51,f52,f53,f54,f63".into()),
        ],
        ..Default::default()
    };
    get_json(
        http,
        "https://push2delay.eastmoney.com/api/qt/kamt/get",
        &opts,
    )?
    .get("data")
    .cloned()
    .context("Missing Stock Connect data")
}

fn china_macro_get_snapshot(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    Ok(json!({
        "bond_yields": china_macro_get_bond_yields(http, p)?,
        "fixing": china_cny_fix_map(http)?,
    }))
}

fn china_macro_signal(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let pts = china_cny_fix_map(http)?;
    series(
        "cny_fix",
        "USD/CNY fixing",
        "ChinaMoney",
        &pts,
        "CNY/USD",
        10,
    )
}

fn china_futures_contract(http: &dyn Http, symbol: &str) -> Result<V> {
    let &(exchange, unit) = CONTRACTS
        .iter()
        .find(|&&(s, _)| s == symbol)
        .map(|(_, v)| v)
        .context("Unknown China futures symbol")?;
    let key = format!("{exchange}_{}m", symbol.to_ascii_lowercase());
    let q = get_json(
        http,
        &format!("https://futsseapi.eastmoney.com/static/{key}_qt"),
        &RequestOpts::default(),
    )?["qt"]
        .clone();
    Ok(json!({
        "symbol": symbol,
        "unit": unit,
        "price": number_val(&q["p"])?,
        "volume": q["vol"],
        "as_of": stamp(number_val(&q["utime"])?)?,
    }))
}

fn china_futures_get_quote(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "EC")?;
    china_futures_contract(http, symbol)
}

fn china_futures_get_quotes(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbols = arg_list(p, "symbols", &["EC", "LC", "LH", "RB"])?;
    let mut out = Vec::new();
    for s in symbols {
        out.push(china_futures_contract(http, &s)?);
    }
    Ok(V::Array(out))
}

fn china_futures_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "EC")?;
    let r = china_futures_contract(http, symbol)?;
    let unit = r["unit"].as_str().context("Missing unit")?;
    let as_of = r["as_of"].as_str().context("Missing as_of")?;
    card(
        &format!("futures_{symbol}"),
        &format!("{symbol} active futures"),
        "Eastmoney",
        number_val(&r["price"])?,
        unit,
        Some(as_of),
        5,
        None,
    )
}

fn sge_gold_quote(http: &dyn Http) -> Result<(String, f64)> {
    static TR_RE: OnceLock<Regex> = OnceLock::new();
    static TD_RE: OnceLock<Regex> = OnceLock::new();
    static COMMENT_RE: OnceLock<Regex> = OnceLock::new();
    let tr_re = TR_RE.get_or_init(|| Regex::new(r"(?s)<tr[^>]*>(.*?)</tr>").unwrap());
    let td_re = TD_RE.get_or_init(|| Regex::new(r"(?s)<td[^>]*>(.*?)</td>").unwrap());
    let comment_re = COMMENT_RE.get_or_init(|| Regex::new(r"(?s)<!--.*?-->").unwrap());

    for day in business_days(6) {
        let day_s = day.format("%Y-%m-%d").to_string();
        let opts = RequestOpts {
            query: vec![
                ("start_date".into(), day_s.clone()),
                ("end_date".into(), day_s.clone()),
            ],
            ..Default::default()
        };
        let bytes = http.read("https://www.sge.com.cn/sjzx/quotation_daily_new", &opts)?;
        let text = String::from_utf8(bytes).context("Invalid UTF-8 from SGE")?;
        for cap in tr_re.captures_iter(&text) {
            let clean_tr = comment_re.replace_all(&cap[1], "");
            let cells: Vec<&str> = td_re
                .captures_iter(&clean_tr)
                .map(|c| c.get(1).map_or("", |m| m.as_str().trim()))
                .collect();
            if cells.len() >= 6 && cells[0] == day_s && cells[1] == "Au99.99" {
                return Ok((day_s, number_str(cells[5])?));
            }
        }
    }
    bail!("No recent Shanghai gold close")
}

fn sge_gold_get_quote(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let (date, close) = sge_gold_quote(http)?;
    Ok(json!({"date": date, "close": close, "unit": "CNY/g"}))
}

fn sge_gold_get_premium(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let (date, close_cny) = sge_gold_quote(http)?;
    let close_for = |sym: &str| -> Result<f64> {
        let (_, _, prices) = yahoo_history_raw(http, sym, "3mo", "1d")?;
        prices
            .iter()
            .find(|(d, _)| d.starts_with(&date))
            .map(|(_, &v)| v)
            .with_context(|| format!("Missing {sym} close for {date}"))
    };
    let usd = close_cny * 31.1034768 / close_for("CNY=X")?;
    let future = close_for("GC=F")?;
    Ok(json!({
        "sge_usd": usd,
        "futures_usd": future,
        "spread": usd - future,
        "date": date,
        "basis": "Same calendar date, different market closes",
    }))
}

fn sge_gold_signal(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let (date, close) = sge_gold_quote(http)?;
    card(
        "au9999",
        "Au99.99 close",
        "Shanghai Gold Exchange",
        close,
        "CNY/g",
        Some(&date),
        5,
        None,
    )
}

fn gpu_cloud_list_gpus(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    get_json(
        http,
        "https://unitedcompute.ai/api/v1/gpus",
        &RequestOpts::default(),
    )?
    .get("gpus")
    .cloned()
    .context("Missing United Compute gpus")
}

fn gpu_cloud_offers(http: &dyn Http, gpu: &str) -> Result<Vec<V>> {
    let opts = RequestOpts {
        query: vec![("gpu".into(), gpu.into())],
        ..Default::default()
    };
    let r = get_json(http, "https://unitedcompute.ai/api/v1/offers", &opts)?;
    let gpu_lc = gpu.to_ascii_lowercase();
    let out: Vec<V> = r["offers"]
        .as_array()
        .context("Missing United Compute offers")?
        .iter()
        .filter(|x| {
            x["gpu_name"]
                .as_str()
                .is_some_and(|n| n.to_ascii_lowercase().contains(&gpu_lc))
                && x["currency"].as_str() == Some("USD")
                && x["pricing"].as_str() == Some("on_demand")
                && x["in_stock"].as_bool() == Some(true)
                && x["gpu_count"].as_i64() == Some(1)
        })
        .cloned()
        .collect();
    Ok(out)
}

fn gpu_cloud_get_quotes(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let gpu = arg_str(p, "gpu", "H100")?;
    Ok(V::Array(gpu_cloud_offers(http, gpu)?))
}

fn gpu_cloud_get_quote(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let gpu = arg_str(p, "gpu", "H100")?;
    gpu_cloud_offers(http, gpu)?
        .into_iter()
        .min_by(|a, b| {
            let pa = a["price_per_hour"].as_f64().unwrap_or(f64::INFINITY);
            let pb = b["price_per_hour"].as_f64().unwrap_or(f64::INFINITY);
            pa.total_cmp(&pb)
        })
        .context("No GPU cloud offers")
}

fn gpu_cloud_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let gpu = arg_str(p, "gpu", "H100")?;
    let prices: Vec<f64> = gpu_cloud_offers(http, gpu)?
        .iter()
        .filter_map(|x| number_val(&x["price_per_hour"]).ok())
        .collect();
    card(
        &format!("gpu_cloud_{gpu}"),
        &format!("{gpu} median on demand"),
        "United Compute",
        median(prices)?,
        "USD/hour",
        None,
        5,
        None,
    )
}

fn gpu_spot_akash_list(http: &dyn Http, gpu: &str) -> Result<Vec<V>> {
    let data = get_json(
        http,
        "https://console-api.akash.network/v1/gpu-prices",
        &RequestOpts::default(),
    )?;
    let gpu_uc = gpu.to_ascii_uppercase();
    let out: Vec<V> = data["models"]
        .as_array()
        .context("Missing Akash models")?
        .iter()
        .filter(|x| {
            x["model"]
                .as_str()
                .is_some_and(|m| m.eq_ignore_ascii_case(&gpu_uc))
                && x["price"]["currency"].as_str() == Some("USD")
        })
        .cloned()
        .collect();
    Ok(out)
}

fn gpu_spot_get_akash(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let gpu = arg_str(p, "gpu", "H100")?;
    Ok(V::Array(gpu_spot_akash_list(http, gpu)?))
}

fn gpu_spot_vast_list(http: &dyn Http, gpu: &str) -> Result<Vec<V>> {
    let q = json!({
        "limit": 100,
        "rentable": {"eq": true},
        "rented": {"eq": false},
        "gpu_name": {"in": [gpu, format!("{gpu} SXM"), format!("{gpu} PCIE"), format!("{gpu} NVL")]},
    });
    let opts = RequestOpts {
        query: vec![("q".into(), q.to_string())],
        ..Default::default()
    };
    let items = get_json(http, "https://console.vast.ai/api/v0/bundles/", &opts)?;
    let gpu_uc = gpu.to_ascii_uppercase();
    let mut out = Vec::new();
    for x in items["offers"].as_array().context("Missing Vast offers")? {
        if let Some(name) = x["gpu_name"].as_str()
            && name.to_ascii_uppercase().contains(&gpu_uc)
        {
            let dph = number_val(&x["dph_total"])?;
            let n = number_val(&x["num_gpus"])?;
            out.push(json!({"gpu": name, "usd_per_gpu_hour": dph / n}));
        }
    }
    Ok(out)
}

fn gpu_spot_get_vast(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let gpu = arg_str(p, "gpu", "H100")?;
    Ok(V::Array(gpu_spot_vast_list(http, gpu)?))
}

fn gpu_spot_get_prices(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let gpu = arg_str(p, "gpu", "H100")?;
    Ok(json!({
        "akash": gpu_spot_akash_list(http, gpu)?,
        "vast": gpu_spot_vast_list(http, gpu)?,
    }))
}

fn gpu_spot_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let gpu = arg_str(p, "gpu", "H100")?;
    let lowest = gpu_spot_akash_list(http, gpu)?
        .iter()
        .filter(|x| x["availability"]["available"].as_f64().unwrap_or(0.0) > 0.0)
        .filter_map(|x| number_val(&x["price"]["min"]).ok())
        .min_by(|a, b| a.total_cmp(b))
        .context("No available Akash offers")?;
    card(
        &format!("akash_{gpu}"),
        &format!("{gpu} lowest available offer"),
        "Akash",
        lowest,
        "USD/hour",
        None,
        5,
        None,
    )
}

fn openrouter_list_models(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    get_json(
        http,
        "https://openrouter.ai/api/v1/models",
        &RequestOpts::default(),
    )?
    .get("data")
    .cloned()
    .context("Missing OpenRouter models")
}

fn openrouter_prices_map(http: &dyn Http) -> Result<Map<String, V>> {
    let models = openrouter_list_models(http, &Map::new())?;
    let mut out = Map::new();
    for x in models.as_array().context("Invalid OpenRouter models")? {
        let prompt = x.get("pricing").and_then(|p| p.get("prompt"));
        let completion = x.get("pricing").and_then(|p| p.get("completion"));
        let has_text = x["architecture"]["output_modalities"]
            .as_array()
            .is_some_and(|a| a.iter().any(|m| m.as_str() == Some("text")));
        if let (Some(id), Some(pr), Some(co)) = (x["id"].as_str(), prompt, completion)
            && has_text
            && let (Ok(p_val), Ok(c_val)) = (number_val(pr), number_val(co))
            && p_val > 0.0
            && c_val >= 0.0
        {
            out.insert(
                id.to_owned(),
                json!({"input": p_val * 1e6, "output": c_val * 1e6}),
            );
        }
    }
    Ok(out)
}

fn openrouter_get_token_prices(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(V::Object(openrouter_prices_map(http)?))
}

fn openrouter_token_price_signal(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let prices: Vec<f64> = openrouter_prices_map(http)?
        .values()
        .filter_map(|v| v["input"].as_f64())
        .collect();
    card(
        "model_input",
        "Median paid text model input price",
        "OpenRouter",
        median(prices)?,
        "USD/million tokens",
        None,
        5,
        None,
    )
}

pub const ACTIONS: &[ActionDef] = &[
    ActionDef {
        full_name: "eastmoney.get_quote",
        signature: "(secid='1.600519')",
        params: &[opt("secid")],
        handler: eastmoney_get_quote,
    },
    ActionDef {
        full_name: "eastmoney.get_history",
        signature: "(secid='1.600519')",
        params: &[opt("secid")],
        handler: eastmoney_get_history,
    },
    ActionDef {
        full_name: "eastmoney.get_fund_flow",
        signature: "(secid='1.600519')",
        params: &[opt("secid")],
        handler: eastmoney_get_fund_flow,
    },
    ActionDef {
        full_name: "eastmoney.list_sector_fund_flow",
        signature: "()",
        params: &[],
        handler: eastmoney_list_sector_fund_flow,
    },
    ActionDef {
        full_name: "china_macro.get_bond_yields",
        signature: "()",
        params: &[],
        handler: china_macro_get_bond_yields,
    },
    ActionDef {
        full_name: "china_macro.get_cny_fixing",
        signature: "()",
        params: &[],
        handler: china_macro_get_cny_fixing,
    },
    ActionDef {
        full_name: "china_macro.get_cnh_spread",
        signature: "()",
        params: &[],
        handler: china_macro_get_cnh_spread,
    },
    ActionDef {
        full_name: "china_macro.get_margin_balance",
        signature: "()",
        params: &[],
        handler: china_macro_get_margin_balance,
    },
    ActionDef {
        full_name: "china_macro.get_stock_connect",
        signature: "()",
        params: &[],
        handler: china_macro_get_stock_connect,
    },
    ActionDef {
        full_name: "china_macro.get_snapshot",
        signature: "()",
        params: &[],
        handler: china_macro_get_snapshot,
    },
    ActionDef {
        full_name: "china_macro.china_macro_signal",
        signature: "()",
        params: &[],
        handler: china_macro_signal,
    },
    ActionDef {
        full_name: "china_futures.get_quote",
        signature: "(symbol='EC')",
        params: &[opt("symbol")],
        handler: china_futures_get_quote,
    },
    ActionDef {
        full_name: "china_macro.get_futures",
        signature: "(symbols=('EC', 'LC', 'LH', 'RB'))",
        params: &[opt_list("symbols")],
        handler: china_futures_get_quotes,
    },
    ActionDef {
        full_name: "china_futures.get_quotes",
        signature: "(symbols=('EC', 'LC', 'LH', 'RB'))",
        params: &[opt_list("symbols")],
        handler: china_futures_get_quotes,
    },
    ActionDef {
        full_name: "china_futures.china_futures_signal",
        signature: "(symbol='EC')",
        params: &[opt("symbol")],
        handler: china_futures_signal,
    },
    ActionDef {
        full_name: "sge_gold.get_quote",
        signature: "()",
        params: &[],
        handler: sge_gold_get_quote,
    },
    ActionDef {
        full_name: "sge_gold.get_premium",
        signature: "()",
        params: &[],
        handler: sge_gold_get_premium,
    },
    ActionDef {
        full_name: "sge_gold.shanghai_gold_signal",
        signature: "()",
        params: &[],
        handler: sge_gold_signal,
    },
    ActionDef {
        full_name: "gpu_cloud.list_gpus",
        signature: "()",
        params: &[],
        handler: gpu_cloud_list_gpus,
    },
    ActionDef {
        full_name: "gpu_cloud.get_quotes",
        signature: "(gpu='H100')",
        params: &[opt("gpu")],
        handler: gpu_cloud_get_quotes,
    },
    ActionDef {
        full_name: "gpu_cloud.get_quote",
        signature: "(gpu='H100')",
        params: &[opt("gpu")],
        handler: gpu_cloud_get_quote,
    },
    ActionDef {
        full_name: "gpu_cloud.gpu_cloud_signal",
        signature: "(gpu='H100')",
        params: &[opt("gpu")],
        handler: gpu_cloud_signal,
    },
    ActionDef {
        full_name: "gpu_spot.get_akash_quote",
        signature: "(gpu='H100')",
        params: &[opt("gpu")],
        handler: gpu_spot_get_akash,
    },
    ActionDef {
        full_name: "gpu_spot.get_vast_quote",
        signature: "(gpu='H100')",
        params: &[opt("gpu")],
        handler: gpu_spot_get_vast,
    },
    ActionDef {
        full_name: "gpu_spot.get_spot_prices",
        signature: "(gpu='H100')",
        params: &[opt("gpu")],
        handler: gpu_spot_get_prices,
    },
    ActionDef {
        full_name: "gpu_spot.gpu_spot_signal",
        signature: "(gpu='H100')",
        params: &[opt("gpu")],
        handler: gpu_spot_signal,
    },
    ActionDef {
        full_name: "openrouter.list_models",
        signature: "()",
        params: &[],
        handler: openrouter_list_models,
    },
    ActionDef {
        full_name: "openrouter.get_token_prices",
        signature: "()",
        params: &[],
        handler: openrouter_get_token_prices,
    },
    ActionDef {
        full_name: "openrouter.token_price_signal",
        signature: "()",
        params: &[],
        handler: openrouter_token_price_signal,
    },
];
