//! Digital assets, derivatives, mining, lending rates and on-chain balances.
use super::core::{
    ActionDef, Http, RequestOpts, arg_i64, arg_list, arg_str, bound, card, get_json, number_val,
    opt, opt_list, series, stamp, token,
};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value as V, json};
use std::collections::BTreeMap;

const CG: &str = "https://api.coingecko.com/api/v3/";
const MEM: &str = "https://mempool.space/api/v1/";

fn coingecko_get_prices(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let ids = arg_list(p, "ids", &["bitcoin", "ethereum"])?;
    let currency = arg_str(p, "currency", "usd")?;
    let opts = RequestOpts {
        query: vec![
            ("ids".into(), ids.join(",")),
            ("vs_currencies".into(), currency.into()),
            ("include_last_updated_at".into(), "true".into()),
            ("include_24hr_change".into(), "true".into()),
        ],
        ..Default::default()
    };
    get_json(http, &format!("{CG}simple/price"), &opts)
}

fn coingecko_get_global(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    get_json(http, &format!("{CG}global"), &RequestOpts::default())?
        .get("data")
        .cloned()
        .context("Missing CoinGecko global data")
}

fn coingecko_list_markets(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let limit = bound(arg_i64(p, "limit", 10)?, 100)?;
    let currency = arg_str(p, "currency", "usd")?;
    let opts = RequestOpts {
        query: vec![
            ("vs_currency".into(), currency.into()),
            ("per_page".into(), limit.to_string()),
        ],
        ..Default::default()
    };
    get_json(http, &format!("{CG}coins/markets"), &opts)
}

fn deribit_call(http: &dyn Http, method: &str, query: Vec<(String, String)>) -> Result<V> {
    let opts = RequestOpts {
        query,
        ..Default::default()
    };
    get_json(
        http,
        &format!("https://www.deribit.com/api/v2/public/{method}"),
        &opts,
    )?
    .get("result")
    .cloned()
    .context("Missing Deribit result")
}

fn deribit_list_instruments(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let currency = arg_str(p, "currency", "BTC")?;
    let kind = arg_str(p, "kind", "future")?;
    deribit_call(
        http,
        "get_instruments",
        vec![
            ("currency".into(), currency.into()),
            ("kind".into(), kind.into()),
        ],
    )
}

fn deribit_get_order_book(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let instrument = arg_str(p, "instrument", "BTC-PERPETUAL")?;
    let depth = bound(arg_i64(p, "depth", 10)?, 100)?;
    deribit_call(
        http,
        "get_order_book",
        vec![
            ("instrument_name".into(), instrument.into()),
            ("depth".into(), depth.to_string()),
        ],
    )
}

fn deribit_get_option_chain(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let currency = arg_str(p, "currency", "BTC")?;
    deribit_call(
        http,
        "get_book_summary_by_currency",
        vec![
            ("currency".into(), currency.into()),
            ("kind".into(), "option".into()),
        ],
    )
}

fn deribit_get_futures_term_structure(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let currency = arg_str(p, "currency", "BTC")?;
    let insts = deribit_call(
        http,
        "get_instruments",
        vec![
            ("currency".into(), currency.into()),
            ("kind".into(), "future".into()),
        ],
    )?;
    let mut by_name = BTreeMap::new();
    for x in insts.as_array().context("Invalid Deribit instruments")? {
        if x["settlement_period"].as_str() != Some("perpetual")
            && let (Some(name), Some(exp)) = (
                x["instrument_name"].as_str(),
                x["expiration_timestamp"].as_i64(),
            )
        {
            by_name.insert(name.to_owned(), exp);
        }
    }
    let summaries = deribit_call(
        http,
        "get_book_summary_by_currency",
        vec![
            ("currency".into(), currency.into()),
            ("kind".into(), "future".into()),
        ],
    )?;
    let mut rows: Vec<(i64, V)> = Vec::new();
    for x in summaries.as_array().context("Invalid Deribit summaries")? {
        if let Some(name) = x["instrument_name"].as_str()
            && let Some(&exp) = by_name.get(name)
            && let Some(mut obj) = x.as_object().cloned()
        {
            obj.insert("expiry".into(), json!(exp));
            rows.push((exp, V::Object(obj)));
        }
    }
    rows.sort_by_key(|(exp, _)| *exp);
    Ok(V::Array(rows.into_iter().map(|(_, v)| v).collect()))
}

fn hyper_call(http: &dyn Http, kind: &str) -> Result<V> {
    let opts = RequestOpts {
        body: Some(json!({"type": kind})),
        ..Default::default()
    };
    get_json(http, "https://api.hyperliquid.xyz/info", &opts)
}

fn hyperliquid_list_assets(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let data = hyper_call(http, "meta")?;
    let names: Vec<V> = data["universe"]
        .as_array()
        .context("Missing Hyperliquid universe")?
        .iter()
        .filter(|x| !x["isDelisted"].as_bool().unwrap_or(false))
        .filter_map(|x| x["name"].as_str().map(|s| json!(s)))
        .collect();
    Ok(V::Array(names))
}

fn hyperliquid_contexts(http: &dyn Http) -> Result<Map<String, V>> {
    let arr = hyper_call(http, "metaAndAssetCtxs")?;
    let pair = arr.as_array().context("Invalid Hyperliquid response")?;
    if pair.len() != 2 {
        bail!("Invalid Hyperliquid response");
    }
    let universe = pair[0]["universe"]
        .as_array()
        .context("Missing Hyperliquid universe")?;
    let ctxs = pair[1].as_array().context("Missing Hyperliquid contexts")?;
    if universe.len() != ctxs.len() {
        bail!("Hyperliquid universe/context length mismatch");
    }
    let mut out = Map::new();
    for (u, row) in universe.iter().zip(ctxs.iter()) {
        if !u["isDelisted"].as_bool().unwrap_or(false)
            && let Some(name) = u["name"].as_str()
        {
            out.insert(name.to_owned(), row.clone());
        }
    }
    Ok(out)
}

fn hyperliquid_get_assets(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(V::Object(hyperliquid_contexts(http)?))
}

fn hyperliquid_get_asset(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "BTC")?;
    hyperliquid_contexts(http)?
        .remove(symbol)
        .context("Unknown Hyperliquid symbol")
}

fn hyperliquid_get_predicted_fundings(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let rows = hyper_call(http, "predictedFundings")?;
    let mut out = Map::new();
    for pair in rows.as_array().context("Invalid predictedFundings")? {
        if let Some(arr) = pair.as_array()
            && arr.len() == 2
            && let Some(k) = arr[0].as_str()
        {
            out.insert(k.to_owned(), arr[1].clone());
        }
    }
    Ok(V::Object(out))
}

fn hyperliquid_funding_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "BTC")?;
    let row = hyperliquid_get_asset(http, p)?;
    let funding = number_val(&row["funding"])? * 100.0;
    card(
        &format!("funding_{symbol}"),
        &format!("{symbol} hourly funding"),
        "Hyperliquid",
        funding,
        "%",
        None,
        5,
        None,
    )
}

fn hyperliquid_perp_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "BTC")?;
    let row = hyperliquid_get_asset(http, p)?;
    let mark = number_val(&row["markPx"])?;
    card(
        &format!("perp_{symbol}"),
        &format!("{symbol} perpetual mark"),
        "Hyperliquid",
        mark,
        "USD",
        None,
        5,
        None,
    )
}

pub fn crypto_oi_venue(http: &dyn Http, symbol: &str, exchange: &str) -> Result<V> {
    let sym = symbol.to_ascii_uppercase();
    let pair = format!("{sym}USDT");
    let (usd, rate, ts) = match exchange {
        "okx" => {
            let url = "https://www.okx.com/api/v5/public/";
            let inst = format!("{sym}-USDT-SWAP");
            let oi = get_json(
                http,
                &format!("{url}open-interest"),
                &RequestOpts {
                    query: vec![
                        ("instId".into(), inst.clone()),
                        ("instType".into(), "SWAP".into()),
                    ],
                    ..Default::default()
                },
            )?["data"][0]
                .clone();
            let funding = get_json(
                http,
                &format!("{url}funding-rate"),
                &RequestOpts {
                    query: vec![("instId".into(), inst)],
                    ..Default::default()
                },
            )?["data"][0]
                .clone();
            (
                number_val(&oi["oiUsd"])?,
                number_val(&funding["fundingRate"])?,
                number_val(&oi["ts"])?,
            )
        }
        "bybit" => {
            let payload = get_json(
                http,
                "https://api.bybit.com/v5/market/tickers",
                &RequestOpts {
                    query: vec![
                        ("category".into(), "linear".into()),
                        ("symbol".into(), pair),
                    ],
                    ..Default::default()
                },
            )?;
            let row = &payload["result"]["list"][0];
            (
                number_val(&row["openInterestValue"])?,
                number_val(&row["fundingRate"])?,
                number_val(&payload["time"])?,
            )
        }
        "binance" => {
            let url = "https://fapi.binance.com/fapi/v1/";
            let q = vec![("symbol".into(), pair)];
            let oi = get_json(
                http,
                &format!("{url}openInterest"),
                &RequestOpts {
                    query: q.clone(),
                    ..Default::default()
                },
            )?;
            let mark = get_json(
                http,
                &format!("{url}premiumIndex"),
                &RequestOpts {
                    query: q,
                    ..Default::default()
                },
            )?;
            (
                number_val(&oi["openInterest"])? * number_val(&mark["markPrice"])?,
                number_val(&mark["lastFundingRate"])?,
                number_val(&oi["time"])?,
            )
        }
        _ => bail!("Unknown exchange"),
    };
    Ok(json!({
        "exchange": exchange,
        "usd": usd,
        "funding_rate": rate,
        "as_of": stamp(ts / 1000.0)?,
    }))
}

fn crypto_oi_get_venue(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "BTC")?;
    let exchange = arg_str(p, "exchange", "okx")?;
    crypto_oi_venue(http, symbol, exchange)
}

fn crypto_oi_for_symbol(http: &dyn Http, symbol: &str) -> Result<V> {
    let mut parts = Vec::new();
    let mut missing = Map::new();
    for name in ["okx", "bybit", "binance"] {
        match crypto_oi_venue(http, symbol, name) {
            Ok(v) => parts.push(v),
            Err(e) => {
                missing.insert(name.into(), json!(e.to_string()));
            }
        }
    }
    if parts.is_empty() {
        bail!("No exchange returned open interest");
    }
    let total_usd: f64 = parts.iter().filter_map(|x| x["usd"].as_f64()).sum();
    Ok(json!({
        "total_usd": total_usd,
        "exchanges": parts,
        "missing": missing,
    }))
}

fn crypto_oi_get_open_interest(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "BTC")?;
    crypto_oi_for_symbol(http, symbol)
}

fn crypto_oi_get_many(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbols = arg_list(p, "symbols", &["BTC", "ETH"])?;
    let mut out = Map::new();
    for s in symbols {
        out.insert(s.clone(), crypto_oi_for_symbol(http, &s)?);
    }
    Ok(V::Object(out))
}

fn crypto_oi_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "BTC")?;
    let data = crypto_oi_for_symbol(http, symbol)?;
    let exs = data["exchanges"].as_array().context("Missing exchanges")?;
    let names = exs
        .iter()
        .filter_map(|x| x["exchange"].as_str())
        .collect::<Vec<_>>()
        .join(",");
    let min_as_of = exs
        .iter()
        .filter_map(|x| x["as_of"].as_str())
        .min()
        .context("Missing as_of")?;
    card(
        &format!("oi_{symbol}_{names}"),
        &format!("{symbol} open interest"),
        &names,
        number_val(&data["total_usd"])?,
        "USD",
        Some(min_as_of),
        5,
        None,
    )
}

fn defillama_list_chains(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    get_json(
        http,
        "https://api.llama.fi/v2/chains",
        &RequestOpts::default(),
    )
}

fn defillama_tvl_map(http: &dyn Http, chain: &str) -> Result<BTreeMap<String, f64>> {
    let url = format!(
        "https://api.llama.fi/v2/historicalChainTvl/{}",
        token(chain)?
    );
    let rows = get_json(http, &url, &RequestOpts::default())?;
    let mut out = BTreeMap::new();
    for r in rows.as_array().context("Invalid DefiLlama TVL")? {
        if !r["tvl"].is_null() {
            out.insert(stamp(number_val(&r["date"])?)?, number_val(&r["tvl"])?);
        }
    }
    Ok(out)
}

fn defillama_get_chain_tvl(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let chain = arg_str(p, "chain", "Ethereum")?;
    Ok(json!(defillama_tvl_map(http, chain)?))
}

fn defillama_stable_map(http: &dyn Http) -> Result<BTreeMap<String, f64>> {
    let rows = get_json(
        http,
        "https://stablecoins.llama.fi/stablecoincharts/all",
        &RequestOpts::default(),
    )?;
    let mut out = BTreeMap::new();
    for r in rows.as_array().context("Invalid DefiLlama stablecoins")? {
        if let Some(val) = r
            .get("totalCirculatingUSD")
            .and_then(|t| t.get("peggedUSD"))
            .and_then(|v| number_val(v).ok())
            && val != 0.0
        {
            out.insert(stamp(number_val(&r["date"])?)?, val);
        }
    }
    Ok(out)
}

fn defillama_get_stablecoin_supply(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(json!(defillama_stable_map(http)?))
}

fn defillama_stablecoin_signal(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let pts = defillama_stable_map(http)?;
    series(
        "stable_usd",
        "Dollar stablecoins",
        "DefiLlama",
        &pts,
        "USD",
        5,
    )
}

fn defillama_defi_tvl_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let chain = arg_str(p, "chain", "Ethereum")?;
    let pts = defillama_tvl_map(http, chain)?;
    series(
        &format!("tvl_{chain}"),
        &format!("{chain} value locked"),
        "DefiLlama",
        &pts,
        "USD",
        5,
    )
}

fn defi_yields_pools(http: &dyn Http, symbol: &str, chain: &str) -> Result<Vec<V>> {
    let opts = RequestOpts {
        limit: Some(48_000_000),
        ..Default::default()
    };
    let rows = get_json(http, "https://yields.llama.fi/pools", &opts)?;
    let mut out: Vec<V> = rows["data"]
        .as_array()
        .context("Missing DefiLlama pools")?
        .iter()
        .filter(|x| {
            x["symbol"].as_str() == Some(symbol)
                && x["chain"].as_str() == Some(chain)
                && matches!(x["project"].as_str(), Some("aave-v3" | "compound-v3"))
                && !x["apy"].is_null()
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        let ta = a["tvlUsd"].as_f64().unwrap_or(0.0);
        let tb = b["tvlUsd"].as_f64().unwrap_or(0.0);
        tb.total_cmp(&ta)
    });
    Ok(out)
}

fn defi_yields_get_rates(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "USDC")?;
    let chain = arg_str(p, "chain", "Ethereum")?;
    Ok(V::Array(defi_yields_pools(http, symbol, chain)?))
}

fn defi_yields_signal(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    let symbol = arg_str(p, "symbol", "USDC")?;
    let chain = arg_str(p, "chain", "Ethereum")?;
    let pools = defi_yields_pools(http, symbol, chain)?;
    let first = pools.first().context("No matching lending pool")?;
    let pool = first["pool"].as_str().context("Missing pool ID")?;
    let project = first["project"].as_str().context("Missing project")?;
    card(
        &format!("yield_{pool}"),
        &format!("{chain} {symbol} supply APY"),
        project,
        number_val(&first["apy"])?,
        "%",
        None,
        5,
        None,
    )
}

fn btc_hashrate_map(http: &dyn Http) -> Result<BTreeMap<String, f64>> {
    let data = get_json(
        http,
        &format!("{MEM}mining/hashrate/1m"),
        &RequestOpts::default(),
    )?;
    let mut out = BTreeMap::new();
    for x in data["hashrates"].as_array().context("Missing hashrates")? {
        out.insert(
            stamp(number_val(&x["timestamp"])?)?,
            number_val(&x["avgHashrate"])? / 1e18,
        );
    }
    Ok(out)
}

fn btc_get_hashrate(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    Ok(json!(btc_hashrate_map(http)?))
}

fn btc_get_fees(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    get_json(
        http,
        &format!("{MEM}fees/recommended"),
        &RequestOpts::default(),
    )
}

fn btc_get_difficulty(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    get_json(
        http,
        &format!("{MEM}difficulty-adjustment"),
        &RequestOpts::default(),
    )
}

fn btc_get_snapshot(http: &dyn Http, p: &Map<String, V>) -> Result<V> {
    Ok(json!({
        "hashrate": btc_get_hashrate(http, p)?,
        "fees": btc_get_fees(http, p)?,
        "difficulty": btc_get_difficulty(http, p)?,
    }))
}

fn btc_mining_signal(http: &dyn Http, _p: &Map<String, V>) -> Result<V> {
    let pts = btc_hashrate_map(http)?;
    series(
        "btc_hash",
        "Bitcoin hash rate",
        "mempool.space",
        &pts,
        "EH/s",
        5,
    )
}

pub const ACTIONS: &[ActionDef] = &[
    ActionDef {
        full_name: "coingecko.get_prices",
        signature: "(ids=('bitcoin', 'ethereum'), currency='usd')",
        params: &[opt_list("ids"), opt("currency")],
        handler: coingecko_get_prices,
    },
    ActionDef {
        full_name: "coingecko.get_global",
        signature: "()",
        params: &[],
        handler: coingecko_get_global,
    },
    ActionDef {
        full_name: "coingecko.list_markets",
        signature: "(limit=10, currency='usd')",
        params: &[opt("limit"), opt("currency")],
        handler: coingecko_list_markets,
    },
    ActionDef {
        full_name: "deribit.list_instruments",
        signature: "(currency='BTC', kind='future')",
        params: &[opt("currency"), opt("kind")],
        handler: deribit_list_instruments,
    },
    ActionDef {
        full_name: "deribit.get_order_book",
        signature: "(instrument='BTC-PERPETUAL', depth=10)",
        params: &[opt("instrument"), opt("depth")],
        handler: deribit_get_order_book,
    },
    ActionDef {
        full_name: "deribit.get_option_chain",
        signature: "(currency='BTC')",
        params: &[opt("currency")],
        handler: deribit_get_option_chain,
    },
    ActionDef {
        full_name: "deribit.get_futures_term_structure",
        signature: "(currency='BTC')",
        params: &[opt("currency")],
        handler: deribit_get_futures_term_structure,
    },
    ActionDef {
        full_name: "hyperliquid.list_assets",
        signature: "()",
        params: &[],
        handler: hyperliquid_list_assets,
    },
    ActionDef {
        full_name: "hyperliquid.get_assets",
        signature: "()",
        params: &[],
        handler: hyperliquid_get_assets,
    },
    ActionDef {
        full_name: "hyperliquid.get_asset",
        signature: "(symbol='BTC')",
        params: &[opt("symbol")],
        handler: hyperliquid_get_asset,
    },
    ActionDef {
        full_name: "hyperliquid.get_predicted_fundings",
        signature: "()",
        params: &[],
        handler: hyperliquid_get_predicted_fundings,
    },
    ActionDef {
        full_name: "hyperliquid.hyperliquid_funding_signal",
        signature: "(symbol='BTC')",
        params: &[opt("symbol")],
        handler: hyperliquid_funding_signal,
    },
    ActionDef {
        full_name: "hyperliquid.hyperliquid_perp_signal",
        signature: "(symbol='BTC')",
        params: &[opt("symbol")],
        handler: hyperliquid_perp_signal,
    },
    ActionDef {
        full_name: "crypto_oi.get_venue",
        signature: "(symbol='BTC', exchange='okx')",
        params: &[opt("symbol"), opt("exchange")],
        handler: crypto_oi_get_venue,
    },
    ActionDef {
        full_name: "crypto_oi.get_open_interest",
        signature: "(symbol='BTC')",
        params: &[opt("symbol")],
        handler: crypto_oi_get_open_interest,
    },
    ActionDef {
        full_name: "crypto_oi.get_many",
        signature: "(symbols=('BTC', 'ETH'))",
        params: &[opt_list("symbols")],
        handler: crypto_oi_get_many,
    },
    ActionDef {
        full_name: "crypto_oi.crypto_oi_signal",
        signature: "(symbol='BTC')",
        params: &[opt("symbol")],
        handler: crypto_oi_signal,
    },
    ActionDef {
        full_name: "defillama.list_chains",
        signature: "()",
        params: &[],
        handler: defillama_list_chains,
    },
    ActionDef {
        full_name: "defillama.get_chain_tvl",
        signature: "(chain='Ethereum')",
        params: &[opt("chain")],
        handler: defillama_get_chain_tvl,
    },
    ActionDef {
        full_name: "defillama.get_stablecoin_supply",
        signature: "()",
        params: &[],
        handler: defillama_get_stablecoin_supply,
    },
    ActionDef {
        full_name: "defillama.stablecoin_signal",
        signature: "()",
        params: &[],
        handler: defillama_stablecoin_signal,
    },
    ActionDef {
        full_name: "defillama.defi_tvl_signal",
        signature: "(chain='Ethereum')",
        params: &[opt("chain")],
        handler: defillama_defi_tvl_signal,
    },
    ActionDef {
        full_name: "defi_yields.get_stablecoin_lending_rates",
        signature: "(symbol='USDC', chain='Ethereum')",
        params: &[opt("symbol"), opt("chain")],
        handler: defi_yields_get_rates,
    },
    ActionDef {
        full_name: "defi_yields.defi_yield_signal",
        signature: "(symbol='USDC', chain='Ethereum')",
        params: &[opt("symbol"), opt("chain")],
        handler: defi_yields_signal,
    },
    ActionDef {
        full_name: "btc_mining.get_hashrate",
        signature: "()",
        params: &[],
        handler: btc_get_hashrate,
    },
    ActionDef {
        full_name: "btc_mining.get_fees",
        signature: "()",
        params: &[],
        handler: btc_get_fees,
    },
    ActionDef {
        full_name: "btc_mining.get_difficulty_adjustment",
        signature: "()",
        params: &[],
        handler: btc_get_difficulty,
    },
    ActionDef {
        full_name: "btc_mining.get_snapshot",
        signature: "()",
        params: &[],
        handler: btc_get_snapshot,
    },
    ActionDef {
        full_name: "btc_mining.btc_mining_signal",
        signature: "()",
        params: &[],
        handler: btc_mining_signal,
    },
];
