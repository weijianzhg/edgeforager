//! Comprehensive offline unit tests for pure-Rust financial data connectors, history, MCP, and dashboard settings.
use super::*;
use crate::sources::core::{Http, HttpError, RequestOpts, build_url, check_same_host_redirect};
use anyhow::{Result, bail};
use flate2::{Compression, write::DeflateEncoder};
use rusqlite::Connection;
use serde_json::{Map, Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    net::TcpStream,
    sync::{Arc, Mutex},
    time::Duration,
};
use tiny_http::Server;
use url::Url;

type MockHandler = Box<dyn Fn(&str, &RequestOpts<'_>) -> Result<Vec<u8>> + Send + Sync>;

struct MockHttp {
    calls: Mutex<Vec<String>>,
    handler: MockHandler,
}

impl MockHttp {
    fn new<F>(f: F) -> Arc<Self>
    where
        F: Fn(&str, &RequestOpts<'_>) -> Result<Vec<u8>> + Send + Sync + 'static,
    {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            handler: Box::new(f),
        })
    }

    fn panic_on_call() -> Arc<Self> {
        Self::new(|url, _| panic!("Unexpected network access to {url}"))
    }

    fn recorded_calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Http for MockHttp {
    fn read(&self, url: &str, opts: &RequestOpts<'_>) -> Result<Vec<u8>> {
        let full = build_url(url, &opts.query)?;
        self.calls.lock().unwrap().push(full.clone());
        (self.handler)(&full, opts)
    }
}

/// Build a minimal valid ZIP archive containing one deflated file for testing `bis_bulk`.
fn make_zip(filename: &str, content: &[u8]) -> Vec<u8> {
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    enc.write_all(content).unwrap();
    let compressed = enc.finish().unwrap();
    let name_bytes = filename.as_bytes();
    let mut out = Vec::new();
    // Local file header
    out.extend_from_slice(b"PK\x03\x04");
    out.extend_from_slice(&20u16.to_le_bytes()); // version
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&8u16.to_le_bytes()); // deflate
    out.extend_from_slice(&0u16.to_le_bytes()); // mod time
    out.extend_from_slice(&0u16.to_le_bytes()); // mod date
    out.extend_from_slice(&0u32.to_le_bytes()); // crc
    out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra len
    out.extend_from_slice(name_bytes);
    out.extend_from_slice(&compressed);

    let cd_offset = out.len() as u32;
    // Central directory header
    out.extend_from_slice(b"PK\x01\x02");
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    out.extend_from_slice(name_bytes);
    let cd_size = out.len() as u32 - cd_offset;

    // End of central directory
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn run_cli(http: Arc<dyn Http>, folder: &Path, cmd: SourcesCommand) -> (i32, String) {
    let mut buf = Vec::new();
    let code = run_with(http, folder, cmd, &mut buf).unwrap();
    (code, String::from_utf8(buf).unwrap())
}

#[test]
fn parity_providers_actions_checks_and_topics() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let expected: BTreeSet<&str> = [
        "polymarket",
        "kalshi",
        "yahoo",
        "options",
        "deribit",
        "treasury",
        "cftc",
        "coingecko",
        "edgar",
        "bis",
        "worldbank",
        "fear_greed",
        "eastmoney",
        "web",
        "fred",
        "cboe",
        "nyfed",
        "fiscal_data",
        "hyperliquid",
        "defillama",
        "gpu_spot",
        "china_macro",
        "finra",
        "fed_funds",
        "openrouter",
        "gpu_cloud",
        "crypto_oi",
        "defi_yields",
        "btc_mining",
        "sge_gold",
        "china_futures",
        "real_assets",
        "zillow",
        "forecast_crowd",
    ]
    .into_iter()
    .collect();

    let cat = research::catalogue(dir.path(), "")?;
    let providers = cat["providers"].as_array().unwrap();
    let actual: BTreeSet<&str> = providers
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(actual, expected);

    let check_ids: BTreeSet<&str> = research::CHECKS.iter().map(|(id, _)| *id).collect();
    assert_eq!(check_ids, expected);

    let actions = research::all_actions();
    let unique_names: BTreeSet<&str> = actions.iter().map(|a| a.full_name).collect();
    assert_eq!(actions.len(), unique_names.len(), "Duplicate action names");
    assert_eq!(actions.len(), 132);

    let check_map: BTreeMap<&str, &str> = research::CHECKS.iter().copied().collect();
    for item in providers {
        assert_eq!(item["enabled"], json!(true));
        let id = item["id"].as_str().unwrap();
        assert!(item["actions"].get(check_map[id]).is_some());
    }

    assert_eq!(research::TOPICS.len(), 9);
    for &(_, specs) in research::TOPICS {
        for &spec in specs {
            let key = spec.split(':').next().unwrap();
            assert!(unique_names.contains(key), "Missing topic action {key}");
        }
    }
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    Ok(())
}

#[test]
fn setup_disabled_sources_and_dependency_skipping() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let http = MockHttp::panic_on_call();

    let (code, text) = run_cli(http.clone(), dir.path(), SourcesCommand::Setup);
    assert_eq!(code, 0);
    assert!(text.contains("34 of 34 providers enabled"));
    assert!(text.contains("snapshot recession --save"));

    fs::write(dir.path().join("providers.json"), "[]")?;
    let (code, raw) = run_cli(
        http.clone(),
        dir.path(),
        SourcesCommand::Snapshot {
            topic: "gold".into(),
            timeout: 75.0,
            json: true,
            prompt: false,
            save: true,
        },
    );
    assert_eq!(code, 1);
    let snap: V = serde_json::from_str(&raw)?;
    assert!(!snap["skipped"].as_array().unwrap().is_empty());
    assert!(!dir.path().join("latest.json").exists());

    // Preserve previous latest.json when all sources are disabled
    fs::write(dir.path().join("latest.json"), r#"{"topic":"gold"}"#)?;
    let (code, _) = run_cli(
        http.clone(),
        dir.path(),
        SourcesCommand::Snapshot {
            topic: "fed_rates".into(),
            timeout: 75.0,
            json: true,
            prompt: false,
            save: true,
        },
    );
    assert_eq!(code, 1);
    assert_eq!(
        serde_json::from_slice::<V>(&fs::read(dir.path().join("latest.json"))?)?,
        json!({"topic": "gold"})
    );
    assert!(!dir.path().join("history.sqlite").exists());

    // Prediction search with all disabled
    let (code, raw) = run_cli(
        http.clone(),
        dir.path(),
        SourcesCommand::Search {
            query: "recession".into(),
            limit: 5,
            save: false,
        },
    );
    assert_eq!(code, 1);
    let s: V = serde_json::from_str(&raw)?;
    assert_eq!(s["skipped"].as_array().unwrap().len(), 3);

    // Smoke with all disabled
    let sm = research::smoke(http.clone(), dir.path(), None, 4, 75.0)?;
    assert!(
        sm["providers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] == "SKIP")
    );

    // Enabling only fed_funds (without yahoo) skips in snapshot & smoke and errors in signal
    fs::write(dir.path().join("providers.json"), r#"["fed_funds"]"#)?;
    let err = research::signal(
        http.as_ref(),
        dir.path(),
        "fed_funds",
        "fed_path_signal",
        &Map::new(),
        30,
    )
    .unwrap_err();
    assert!(err.to_string().contains("yahoo"));

    let snap = research::snapshot(http.clone(), dir.path(), "fed_rates", 75.0)?;
    assert!(
        snap["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "yahoo")
    );
    assert!(snap["unavailable"].as_object().unwrap().is_empty());

    let sm = research::smoke(
        http.clone(),
        dir.path(),
        Some(&["fed_funds".into()]),
        4,
        75.0,
    )?;
    assert_eq!(sm["providers"][0]["status"], "SKIP");

    // Unknown topic returns a clear error
    let err = research::snapshot(http.clone(), dir.path(), "unknown_topic", 75.0).unwrap_err();
    assert!(err.to_string().contains("Unknown topic"));

    // Corrupted providers.json fails setup & enabled()
    fs::write(dir.path().join("providers.json"), r#"["unknown"]"#)?;
    assert!(core::enabled(dir.path()).is_err());
    let (code, raw) = run_cli(http.clone(), dir.path(), SourcesCommand::Setup);
    assert_eq!(code, 1);
    assert!(raw.contains("Invalid provider settings"));
    assert!(http.recorded_calls().is_empty());
    Ok(())
}

#[test]
fn core_validation_deltas_and_security_guards() -> Result<()> {
    let mut hist = BTreeMap::new();
    hist.insert("2026-01-01".into(), 100.0);
    hist.insert("2026-01-25".into(), 110.0);
    hist.insert("2026-02-01".into(), 120.0);
    let c = core::series("k", "Metric", "Test", &hist, "USD", 5)?;
    assert_eq!(c["latest"], json!(120.0));
    assert_eq!(c["delta_7d"], json!(10.0));
    assert_eq!(c["baseline_7d"], json!("2026-01-25"));
    assert_eq!(c["delta_30d"], json!(20.0));
    assert_eq!(c["baseline_30d"], json!("2026-01-01"));

    assert!(core::token("../files").is_err());
    assert!(core::token("SPY").is_ok());
    assert!(core::bound(0, 10).is_err());
    assert!(core::bound(11, 10).is_err());
    assert!(build_url("http://example.com/", &[]).is_err());

    let cur = Url::parse("https://a.example.com/path")?;
    assert!(check_same_host_redirect(&cur, "https://b.example.com/other").is_err());
    assert!(check_same_host_redirect(&cur, "/same-host").is_ok());

    let http = MockHttp::panic_on_call();
    let mut bad_len = Map::new();
    bad_len.insert("series_id".into(), json!("A".repeat(513)));
    assert!(research::call_action(http.as_ref(), "fred", "get_series", &bad_len).is_err());

    let mut bad_list = Map::new();
    bad_list.insert("series_ids".into(), json!("UNRATE"));
    assert!(research::call_action(http.as_ref(), "fred", "get_many", &bad_list).is_err());

    let mut too_many = Map::new();
    too_many.insert("series_ids".into(), json!(vec!["X"; 21]));
    assert!(research::call_action(http.as_ref(), "fred", "get_many", &too_many).is_err());

    assert!(research::call_action(http.as_ref(), "fred", "unknown", &Map::new()).is_err());
    assert!(predictions::web_fetch_page_url(http.as_ref(), "http://localhost/").is_err());
    assert!(predictions::web_fetch_page_url(http.as_ref(), "https://evil.example/").is_err());
    Ok(())
}

#[test]
fn connectors_securities_economy_crypto_global_and_predictions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let day = core::business_days(6)[0].format("%Y-%m-%d").to_string();
    let day_clone = day.clone();
    let attempts = Arc::new(Mutex::new(0usize));
    let attempts_cl = attempts.clone();

    let http = MockHttp::new(move |url, _opts| {
        if url.contains("query1.finance.yahoo.com") {
            return Ok(serde_json::to_vec(&json!({
                "chart": {"result": [{
                    "meta": {"symbol": "SPY", "currency": "USD"},
                    "timestamp": [1000, 2000, 3000],
                    "indicators": {"quote": [{"close": [41, null, 42]}]}
                }]}
            }))?);
        }
        if url.contains("fred.stlouisfed.org") {
            return Ok(b"observation_date,DFF\n2026-01-01,.\n2026-01-02,3.8\n".to_vec());
        }
        if url.contains("api.worldbank.org") {
            return Ok(serde_json::to_vec(&json!([{"message": [{"id": "120"}]}]))?);
        }
        if url.contains("files.zillowstatic.com") {
            return Ok(b"RegionName,2026-01\nNew York,3000\n".to_vec());
        }
        if url.contains("data.sec.gov/submissions") {
            return Ok(serde_json::to_vec(&json!({
                "filings": {"recent": {
                    "filingDate": ["2026-01-10"],
                    "accessionNumber": ["0001-23-000001"],
                    "primaryDocument": ["doc.xml"],
                    "form": ["4"]
                }}
            }))?);
        }
        if url.contains("www.sec.gov/Archives") {
            return Ok(b"<!DOCTYPE foo><ownershipDocument/>".to_vec());
        }
        if url.contains("cdn.finra.org") {
            let mut n = attempts_cl.lock().unwrap();
            *n += 1;
            if *n == 1 {
                return Err(HttpError {
                    code: 404,
                    url: url.to_owned(),
                }
                .into());
            }
            return Ok(b"Date|Symbol|ShortVolume|TotalVolume\n20260201|NVDA|40|100\n".to_vec());
        }
        if url.contains("okx.com/api/v5/public/open-interest") {
            return Ok(serde_json::to_vec(
                &json!({"data": [{"oiUsd": "100", "ts": "1700000000000"}]}),
            )?);
        }
        if url.contains("okx.com/api/v5/public/funding-rate") {
            return Ok(serde_json::to_vec(
                &json!({"data": [{"fundingRate": "0.0001"}]}),
            )?);
        }
        if url.contains("bybit.com") {
            return Ok(serde_json::to_vec(&json!({
                "time": 1700000000000i64,
                "result": {"list": [{"openInterestValue": "50", "fundingRate": "0.0002"}]}
            }))?);
        }
        if url.contains("fapi.binance.com") {
            bail!("geo-blocked");
        }
        if url.contains("api.hyperliquid.xyz") {
            return Ok(serde_json::to_vec(&json!([
                {"universe": [{"name": "BTC"}, {"name": "OLD", "isDelisted": true}]},
                [{"funding": "0.0002", "markPx": "90000"}, {"funding": "0", "markPx": "1"}]
            ]))?);
        }
        if url.contains("push2his.eastmoney.com") {
            bail!("connection reset");
        }
        if url.contains("push2delay.eastmoney.com") {
            return Ok(serde_json::to_vec(
                &json!({"data": {"klines": ["2026-02-01,100"]}}),
            )?);
        }
        if url.contains("sge.com.cn") {
            return Ok(format!(
                "<table><tr><td>{day_clone}</td><td>Au99.99</td><td>1</td><td>2</td><td>3</td><td>612.50</td></tr></table>"
            )
            .into_bytes());
        }
        if url.contains("data-api.polymarket.com/v2/prices-history") {
            return Ok(serde_json::to_vec(&json!({
                "data": [{"timestamp": 1700000000, "price": 0.42}]
            }))?);
        }
        if url.contains("api.elections.kalshi.com/trade-api/v2/series") {
            return Ok(serde_json::to_vec(&json!({"series": []}))?);
        }
        bail!("Unhandled mock URL: {url}")
    });

    // Yahoo & FRED
    let y = research::call_action(http.as_ref(), "yahoo", "yahoo_signal", &Map::new())?;
    assert_eq!(y["latest"], json!(42.0));
    assert_eq!(y["stale"], json!(true));

    let mut fred_p = Map::new();
    fred_p.insert("series_id".into(), json!("DFF"));
    let f = research::call_action(http.as_ref(), "fred", "fred_signal", &fred_p)?;
    assert_eq!(f["latest"], json!(3.8));

    // World Bank error guard & Zillow nationwide check
    assert!(
        research::call_action(http.as_ref(), "worldbank", "get_indicator", &Map::new()).is_err()
    );
    assert!(research::call_action(http.as_ref(), "zillow", "get_series", &Map::new()).is_err());

    // EDGAR XXE rejection
    assert!(
        research::call_action(http.as_ref(), "edgar", "get_form4_trades", &Map::new()).is_err()
    );

    // FINRA 404 retry on prior business day
    let finra = research::call_action(http.as_ref(), "finra", "finra_short_signal", &Map::new())?;
    assert_eq!(finra["latest"], json!(40.0));
    assert_eq!(*attempts.lock().unwrap(), 2);

    // Crypto OI fallback (OKX + Bybit succeed, Binance fails)
    let oi = research::call_action(http.as_ref(), "crypto_oi", "get_open_interest", &Map::new())?;
    assert_eq!(oi["total_usd"], json!(150.0));
    assert!(oi["missing"]["binance"].is_string());

    // Hyperliquid delisted filtering & funding card
    let hl = research::call_action(http.as_ref(), "hyperliquid", "get_assets", &Map::new())?;
    assert_eq!(hl.as_object().unwrap().len(), 1);
    assert!(hl.get("BTC").is_some());
    let hl_card = research::call_action(
        http.as_ref(),
        "hyperliquid",
        "hyperliquid_funding_signal",
        &Map::new(),
    )?;
    assert!((hl_card["latest"].as_f64().unwrap() - 0.02).abs() < 1e-9);

    // Eastmoney fallback & secid validation
    let em = research::call_action(http.as_ref(), "eastmoney", "get_fund_flow", &Map::new())?;
    assert_eq!(em["feed"], json!("push2delay"));
    let mut bad_secid = Map::new();
    bad_secid.insert("secid".into(), json!("bad"));
    assert!(research::call_action(http.as_ref(), "eastmoney", "get_history", &bad_secid).is_err());

    // SGE gold HTML parsing
    let sge = research::call_action(http.as_ref(), "sge_gold", "get_quote", &Map::new())?;
    assert_eq!(sge["close"], json!(612.5));
    assert_eq!(sge["date"], json!(day));

    // Polymarket v2 price history
    let mut pm_p = Map::new();
    pm_p.insert("token_id".into(), json!("123"));
    let pm = research::call_action(http.as_ref(), "polymarket", "polymarket_signal", &pm_p)?;
    assert_eq!(pm["latest"], json!(42.0));

    // Venue selection in search() only queries enabled Kalshi
    fs::write(dir.path().join("providers.json"), r#"["kalshi"]"#)?;
    let before = http.recorded_calls().len();
    let res = predictions::search(http.as_ref(), dir.path(), "inflation", 5)?;
    assert_eq!(res["markets"], json!({"kalshi": []}));
    let new_calls = &http.recorded_calls()[before..];
    assert!(new_calls.iter().all(|u| u.contains("kalshi.com")));
    Ok(())
}

#[test]
fn bis_bulk_zip_filtering() -> Result<()> {
    let csv = b"FREQ:Frequency,REF_AREA,OBS_VALUE,TIME_PERIOD\nD,US,4,2026-01-01\nM: Monthly,GB,3,2026-02\nM,US,1,2020-02\nM,US: United States,2,2026-02\n";
    let zip_bytes = make_zip("WS_CBPOL_csv_flat.csv", csv);
    let mut dims = BTreeMap::new();
    dims.insert("FREQ", BTreeSet::from(["M".into()]));
    dims.insert("REF_AREA", BTreeSet::from(["US".into()]));
    let out = economy::bis_bulk(&zip_bytes, "WS_CBPOL", &dims, 2024)?;
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        vec!["REF_AREA,TIME_PERIOD,OBS_VALUE", "US,2026-02,2"]
    );
    Ok(())
}

#[test]
fn history_recording_querying_and_privacy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    assert!(history::query(dir.path(), "status", "", "", 30.0, 200).is_err());

    let item = json!({
        "id": "a",
        "source": "test",
        "title": "indicator",
        "latest": 12.0,
        "unit": "USD",
        "as_of": "2000-01-01",
        "stale": true,
    });
    let payload = json!({"topic": "gold", "cards": [item], "derived": []});
    history::record(dir.path(), &payload)?;
    assert_eq!(
        serde_json::from_slice::<V>(&fs::read(dir.path().join("latest.json"))?)?,
        payload
    );
    let series = history::query(dir.path(), "series", "a", "", 30.0, 200)?;
    assert_eq!(series["last"], json!(12.0));

    let row = json!({
        "id": "xyz",
        "title": "Question?",
        "probability_pct": 42.5,
        "volume": 150.0,
        "volume_unit": "contracts",
        "closes": null,
    });
    history::record(
        dir.path(),
        &json!({"markets": {"kalshi": [row]}, "query": "secret-query"}),
    )?;
    let books = history::query(dir.path(), "books", "", "", 30.0, 200)?;
    assert_eq!(books["markets"][0]["market_id"], json!("kalshi:xyz"));

    let conn = Connection::open(dir.path().join("history.sqlite"))?;
    let prob: f64 = conn.query_row("SELECT probability FROM prediction_books", [], |r| r.get(0))?;
    assert!((prob - 0.425).abs() < 1e-9);
    let db_bytes = fs::read(dir.path().join("history.sqlite"))?;
    assert!(!String::from_utf8_lossy(&db_bytes).contains("secret-query"));
    Ok(())
}

#[test]
fn render_markdown_formatting() {
    let rendered = research::render(&json!({
        "topic": "us_equities",
        "generated_at": "2026-02-01T00:00:00+00:00",
        "cards": [{
            "stale": true,
            "summary_line": "SPY · 500 USD · Yahoo Finance · 2026-02-01",
            "delta_7d": 5.5,
            "delta_30d": -2.0,
        }],
        "skipped": ["cboe"],
        "unavailable": {"fear_greed.fear_greed_signal": "Timeout"},
        "divergences": ["SPY and QQQ moved in opposite directions over the past week."],
    }));
    assert!(rendered.contains("# Us Equities"));
    assert!(rendered.contains("Older reading · SPY"));
    assert!(rendered.contains("7d change +5.5"));
    assert!(rendered.contains("30d change -2"));
    assert!(rendered.contains("Disabled: cboe"));
    assert!(rendered.contains("Unavailable: fear_greed.fear_greed_signal"));
    assert!(rendered.contains("opposite directions"));
}

#[test]
fn mcp_protocol_and_loopback_http_security() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let http = MockHttp::panic_on_call();

    let list = mcp::dispatch(
        http.clone(),
        dir.path(),
        &json!({"id": 1, "method": "tools/list"}),
    )
    .unwrap();
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);

    let init = mcp::dispatch(
        http.clone(),
        dir.path(),
        &json!({"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
    )
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], json!("2025-06-18"));

    assert!(
        mcp::dispatch(
            http.clone(),
            dir.path(),
            &json!({"method": "notifications/initialized"}),
        )
        .is_none()
    );

    let topics = mcp::dispatch(
        http.clone(),
        dir.path(),
        &json!({"id": 1, "method": "tools/call", "params": {"name": "edgeforager_list_topics", "arguments": {}}}),
    )
    .unwrap();
    assert_eq!(topics["result"]["isError"], json!(false));

    let providers = mcp::dispatch(
        http.clone(),dir.path(),
        &json!({"id":2,"method":"tools/call","params":{"name":"edgeforager_list_providers","arguments":{"provider":"web"}}})
    ).unwrap();
    assert_eq!(providers["result"]["isError"], false);
    assert!(!providers.to_string().contains("fetch_page"));

    let blocked = mcp::dispatch(
        http.clone(),
        dir.path(),
        &json!({"id": 1, "method": "tools/call", "params": {"name": "edgeforager_signal", "arguments": {"provider": "web", "action": "fetch_page"}}}),
    )
    .unwrap();
    assert_eq!(blocked["result"]["isError"], json!(true));

    fs::write(dir.path().join("providers.json"), "[]")?;
    let disabled = mcp::dispatch(
        http.clone(),
        dir.path(),
        &json!({"id": 1, "method": "tools/call", "params": {"name": "edgeforager_signal", "arguments": {"provider": "fred", "action": "get_series"}}}),
    )
    .unwrap();
    assert_eq!(disabled["result"]["isError"], json!(true));

    // Reject non-loopback host
    assert!(mcp::serve(http.clone(), dir.path(), "http", "0.0.0.0", 0).is_err());

    // Live loopback HTTP transport test on ephemeral port
    let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
    let port = server.server_addr().to_ip().unwrap().port();
    let expected_host = format!("127.0.0.1:{port}");
    let srv_cl = server.clone();
    let dir_cl = dir.path().to_path_buf();
    let http_cl = http.clone();
    let expected_cl = expected_host.clone();
    let handle = std::thread::spawn(move || {
        for _ in 0..4 {
            if let Ok(Some(req)) = srv_cl.recv_timeout(Duration::from_secs(3)) {
                mcp::handle_http_request(http_cl.clone(), &dir_cl, &expected_cl, req);
            }
        }
    });

    let send = |raw: &str| -> Result<String> {
        let mut s = TcpStream::connect(&expected_host)?;
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        s.write_all(raw.as_bytes())?;
        let mut resp = String::new();
        s.read_to_string(&mut resp)?;
        Ok(resp)
    };

    let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let ok = send(&format!(
        "POST /mcp HTTP/1.1\r\nHost: {expected_host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ))?;
    assert!(ok.starts_with("HTTP/1.1 200") && ok.contains(r#""result":{}"#));

    let get_405 = send(&format!(
        "GET /mcp HTTP/1.1\r\nHost: {expected_host}\r\nConnection: close\r\n\r\n"
    ))?;
    assert!(get_405.starts_with("HTTP/1.1 405"));

    let origin_403 = send(&format!(
        "POST /mcp HTTP/1.1\r\nHost: {expected_host}\r\nOrigin: https://evil.example\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ))?;
    assert!(origin_403.starts_with("HTTP/1.1 403"));

    let bad_ct_400 = send(&format!(
        "POST /mcp HTTP/1.1\r\nHost: {expected_host}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ))?;
    assert!(bad_ct_400.starts_with("HTTP/1.1 400"));

    handle.join().unwrap();
    Ok(())
}

#[test]
fn renders_only_saved_readings_as_text() -> Result<()> {
    let dir = tempfile::tempdir()?;
    assert!(section(dir.path()).is_empty());
    let path = dir.path().join("sources/latest.json");
    crate::save_json(
        &path,
        &json!({"topic":"<script>","cards":[{"stale":true,"summary_line":"<img>"}],"derived":[{"summary_line":"Ratio 1.1"}],"unavailable":{"test":"secret"}}),
    )?;
    let html = section(dir.path());
    assert!(
        html.contains("Older reading")
            && html.contains("Ratio 1.1")
            && html.contains("1 unavailable")
    );
    assert!(!html.contains("<script>") && !html.contains("<img>") && !html.contains("secret"));
    fs::write(&path, "bad")?;
    assert!(section(dir.path()).is_empty());
    Ok(())
}

#[test]
fn settings_preserves_order_presets_and_validation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let tok = "tok123";
    let page = settings(dir.path(), tok, None)?;
    assert!(page.contains("34 of 34 sources saved"));
    for (tool, _) in mcp::tools() {
        assert!(page.contains(&format!("edgeforager_{tool}")));
    }
    for (topic, _) in research::TOPICS {
        assert!(page.contains(&format!("<code>{topic}</code>")));
    }
    assert!(page.contains("fred_signal(") && !page.contains("fetch_page"));
    assert!(!page.contains("Requires yahoo"));
    let pred_pos = page
        .find("Prediction markets and research")
        .expect("prediction group");
    let stocks_pos = page
        .find("Stocks, options and filings")
        .expect("stocks group");
    let compute_pos = page.find("Computing costs").expect("compute group");
    assert!(pred_pos < stocks_pos && stocks_pos < compute_pos);

    let rev = |html: &str| {
        html.split("name=\"revision\" value=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    };

    let r1 = rev(&page);
    let after_none = settings(
        dir.path(),
        tok,
        Some(format!("token={tok}&revision={r1}&preset=none").as_bytes()),
    )?;
    assert!(after_none.contains("0 of 34 sources saved"));
    assert!(after_none.contains("Requires yahoo"));
    assert!(after_none.contains("Saved on this computer."));

    assert!(
        settings(
            dir.path(),
            tok,
            Some(format!("token={tok}&revision={r1}&preset=all").as_bytes()),
        )
        .is_err()
    );

    let r2 = rev(&after_none);
    let after_all = settings(
        dir.path(),
        tok,
        Some(format!("token={tok}&revision={r2}&preset=all").as_bytes()),
    )?;
    assert!(after_all.contains("34 of 34 sources saved"));

    let r3 = rev(&after_all);
    let after_empty = settings(
        dir.path(),
        tok,
        Some(format!("token={tok}&revision={r3}").as_bytes()),
    )?;
    assert!(after_empty.contains("0 of 34 sources saved"));

    let r4 = rev(&after_empty);
    assert!(
        settings(
            dir.path(),
            tok,
            Some(format!("token={tok}&revision={r4}&provider=fred&provider=fred").as_bytes()),
        )
        .is_err()
    );
    assert!(
        settings(
            dir.path(),
            tok,
            Some(format!("token={tok}&revision={r4}&provider=nope").as_bytes()),
        )
        .is_err()
    );
    assert!(
        settings(
            dir.path(),
            tok,
            Some(format!("token=bad&revision={r4}&provider=fred").as_bytes()),
        )
        .is_err()
    );
    assert!(settings(dir.path(), tok, Some(&vec![b'a'; 4097])).is_err());

    fs::write(dir.path().join("sources/providers.json"), "not-json")?;
    assert!(settings(dir.path(), tok, None).is_err());
    Ok(())
}

#[test]
fn connectors_broad_provider_coverage() -> Result<()> {
    let http = MockHttp::new(|url, _opts| {
        if url.contains("home.treasury.gov") {
            return Ok(b"Date,10 Yr\n01/02/2026,4.25\n01/03/2026,4.30\n".to_vec());
        }
        if url.contains("operating_cash_balance") {
            return Ok(serde_json::to_vec(&json!({
                "data": [{"record_date": "2026-02-01", "account_type": "Treasury General Account (TGA) Closing Balance", "open_today_bal": "750000"}]
            }))?);
        }
        if url.contains("treasurydirect.gov") {
            return Ok(serde_json::to_vec(&json!([
                {"competitiveAuctionCloseDate": "2026-02-01T13:00:00", "cusip": "912828XX1", "bidToCoverRatio": "2.65"}
            ]))?);
        }
        if url.contains("markets.newyorkfed.org/api/rp/results") {
            return Ok(serde_json::to_vec(&json!({
                "repo": {"operations": [
                    {"term": "Overnight", "operationType": "Reverse Repo", "operationDate": "2026-02-01", "totalAmtAccepted": 150000000000.0},
                    {"term": "Overnight", "operationType": "Reverse Repo", "operationDate": "2026-02-01", "totalAmtAccepted": 50000000000.0}
                ]}
            }))?);
        }
        if url.contains("api.marketdata.app/v1/options/chain") {
            return Ok(serde_json::to_vec(&json!({
                "optionSymbol": ["AAPL260116C00200000"],
                "strike": [200.0],
                "s": "ok"
            }))?);
        }
        if url.contains("publicreporting.cftc.gov") {
            return Ok(serde_json::to_vec(&json!([
                {"contract_market_name": "GOLD", "report_date_as_yyyy_mm_dd": "2026-02-01T00:00:00", "m_money_positions_long_all": "120000", "m_money_positions_short_all": "20000"}
            ]))?);
        }
        if url.contains("cdn-api.cboe.com") {
            return Ok(b"DATE,CLOSE\n02/01/2026,18.5\n".to_vec());
        }
        if url.contains("production.dataviz.cnn.io") {
            return Ok(serde_json::to_vec(&json!({
                "fear_and_greed": {"score": 61.5, "timestamp": "2026-02-01T12:00:00+00:00"}
            }))?);
        }
        if url.contains("query1.finance.yahoo.com") {
            return Ok(serde_json::to_vec(&json!({
                "chart": {"result": [{
                    "meta": {"symbol": "ZQ.CBT", "currency": "USD"},
                    "timestamp": [1769904000],
                    "indicators": {"quote": [{"close": [96.25]}]}
                }]}
            }))?);
        }
        if url.contains("api.coingecko.com") {
            return Ok(serde_json::to_vec(&json!({"bitcoin": {"usd": 95000}}))?);
        }
        if url.contains("deribit.com") && url.contains("get_instruments") {
            return Ok(serde_json::to_vec(&json!({
                "result": [
                    {"instrument_name": "BTC-27MAR26", "settlement_period": "month", "expiration_timestamp": 2000},
                    {"instrument_name": "BTC-27FEB26", "settlement_period": "month", "expiration_timestamp": 1000},
                    {"instrument_name": "BTC-PERPETUAL", "settlement_period": "perpetual", "expiration_timestamp": 9999}
                ]
            }))?);
        }
        if url.contains("deribit.com") && url.contains("get_book_summary") {
            return Ok(serde_json::to_vec(&json!({
                "result": [
                    {"instrument_name": "BTC-27MAR26", "mark_price": 96000},
                    {"instrument_name": "BTC-27FEB26", "mark_price": 95500}
                ]
            }))?);
        }
        if url.contains("stablecoins.llama.fi") {
            return Ok(serde_json::to_vec(&json!([
                {"date": 1769904000, "totalCirculatingUSD": {"peggedUSD": 210000000000.0}}
            ]))?);
        }
        if url.contains("yields.llama.fi/pools") {
            return Ok(serde_json::to_vec(&json!({
                "data": [
                    {"pool": "p1", "symbol": "USDC", "chain": "Ethereum", "project": "aave-v3", "apy": 4.2, "tvlUsd": 500.0},
                    {"pool": "p2", "symbol": "USDC", "chain": "Ethereum", "project": "compound-v3", "apy": 5.1, "tvlUsd": 900.0}
                ]
            }))?);
        }
        if url.contains("mempool.space") {
            return Ok(serde_json::to_vec(&json!({
                "hashrates": [{"timestamp": 1769904000, "avgHashrate": 8e20}]
            }))?);
        }
        if url.contains("chinamoney.com.cn") {
            return Ok(serde_json::to_vec(&json!({
                "data": {"head": ["USD/CNY"]},
                "records": [{"date": "2026-02-01", "values": ["7.1850"]}]
            }))?);
        }
        if url.contains("futsseapi.eastmoney.com") {
            return Ok(serde_json::to_vec(&json!({
                "qt": {"p": 1800.5, "vol": 12345, "utime": 1769904000}
            }))?);
        }
        if url.contains("unitedcompute.ai/api/v1/offers") {
            return Ok(serde_json::to_vec(&json!({
                "offers": [
                    {"gpu_name": "NVIDIA H100", "currency": "USD", "pricing": "on_demand", "in_stock": true, "gpu_count": 1, "price_per_hour": 2.0},
                    {"gpu_name": "NVIDIA H100", "currency": "USD", "pricing": "on_demand", "in_stock": true, "gpu_count": 1, "price_per_hour": 4.0}
                ]
            }))?);
        }
        if url.contains("console-api.akash.network") {
            return Ok(serde_json::to_vec(&json!({
                "models": [
                    {"model": "H100", "price": {"currency": "USD", "min": 1.85}, "availability": {"available": 2}}
                ]
            }))?);
        }
        if url.contains("openrouter.ai/api/v1/models") {
            return Ok(serde_json::to_vec(&json!({
                "data": [
                    {"id": "m1", "architecture": {"output_modalities": ["text"]}, "pricing": {"prompt": "0.000001", "completion": "0.000002"}},
                    {"id": "m2", "architecture": {"output_modalities": ["text"]}, "pricing": {"prompt": "0.000003", "completion": "0.000004"}}
                ]
            }))?);
        }
        if url.contains("api.manifold.markets") {
            return Ok(serde_json::to_vec(&json!([
                {"id": "m1", "outcomeType": "BINARY", "question": "Recession?", "probability": 0.35}
            ]))?);
        }
        if url.contains("html.duckduckgo.com") {
            return Ok(
                br#"<a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.federalreserve.gov%2F">Fed <b>Home</b></a>"#
                    .to_vec(),
            );
        }
        if url == "https://www.federalreserve.gov/" {
            return Ok(
                b"<html><script>bad()</script><body>Hello   &amp;  world</body></html>".to_vec(),
            );
        }
        bail!("Unhandled mock URL: {url}")
    });

    assert_eq!(
        research::call_action(http.as_ref(), "treasury", "latest_yield_curve", &Map::new())?["Date"],
        json!("01/03/2026")
    );
    assert_eq!(
        research::call_action(http.as_ref(), "fiscal_data", "tga_signal", &Map::new())?["latest"],
        json!(750000.0)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "fiscal_data", "auction_signal", &Map::new())?["latest"],
        json!(2.65)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "nyfed",
            "nyfed_liquidity_signal",
            &Map::new()
        )?["latest"],
        json!(200.0)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "options", "get_chain", &Map::new())?[0]["strike"],
        json!(200.0)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "cftc", "cftc_cot_signal", &Map::new())?["latest"],
        json!(100000.0)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "cboe", "cboe_volatility_signal", &Map::new())?["latest"],
        json!(18.5)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "fear_greed",
            "fear_greed_signal",
            &Map::new()
        )?["latest"],
        json!(61.5)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "fed_funds", "fed_path_signal", &Map::new())?["latest"],
        json!(3.75)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "coingecko", "get_prices", &Map::new())?["bitcoin"]["usd"],
        json!(95000)
    );
    let term = research::call_action(
        http.as_ref(),
        "deribit",
        "get_futures_term_structure",
        &Map::new(),
    )?;
    assert_eq!(term[0]["instrument_name"], json!("BTC-27FEB26"));
    assert_eq!(
        research::call_action(http.as_ref(), "defillama", "stablecoin_signal", &Map::new())?["latest"],
        json!(210000000000.0)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "defi_yields",
            "defi_yield_signal",
            &Map::new()
        )?["latest"],
        json!(5.1)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "btc_mining",
            "btc_mining_signal",
            &Map::new()
        )?["latest"],
        json!(800.0)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "china_macro",
            "china_macro_signal",
            &Map::new()
        )?["latest"],
        json!(7.185)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "china_futures",
            "china_futures_signal",
            &Map::new()
        )?["latest"],
        json!(1800.5)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "gpu_cloud", "gpu_cloud_signal", &Map::new())?["latest"],
        json!(3.0)
    );
    assert_eq!(
        research::call_action(http.as_ref(), "gpu_spot", "gpu_spot_signal", &Map::new())?["latest"],
        json!(1.85)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "openrouter",
            "token_price_signal",
            &Map::new()
        )?["latest"],
        json!(2.0)
    );
    assert_eq!(
        research::call_action(
            http.as_ref(),
            "forecast_crowd",
            "crowd_forecast_signal",
            &Map::new()
        )?["latest"],
        json!(35.0)
    );
    let hits = research::call_action(http.as_ref(), "web", "search", &Map::new())?;
    assert_eq!(hits[0]["url"], json!("https://www.federalreserve.gov/"));
    assert_eq!(hits[0]["title"], json!("Fed Home"));
    assert_eq!(
        research::call_action(http.as_ref(), "web", "fetch_page", &Map::new())?,
        json!("Hello & world")
    );
    Ok(())
}

#[test]
fn signal_accepts_powershell_json_files_and_rejects_ambiguous_params() -> Result<()> {
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        sources: Sources,
    }
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("public inputs.json");
    fs::write(&file, b"\xef\xbb\xbf{\"series_id\":\"DFF\"}\r\n")?;
    let args = [
        "ef",
        "signal",
        "fred",
        "fred_signal",
        "--params-file",
        file.to_str().unwrap(),
    ];
    let cmd = Cli::try_parse_from(args)?.sources.command;
    let http = MockHttp::new(|url, _| {
        assert!(url.contains("id=DFF"));
        Ok(b"observation_date,DFF\n2026-01-02,3.8\n".to_vec())
    });
    let (code, out) = run_cli(http, dir.path(), cmd);
    assert_eq!(code, 0, "{out}");
    assert_eq!(serde_json::from_str::<V>(&out)?["latest"], 3.8);
    assert!(Cli::try_parse_from(args.into_iter().chain(["--params", "{}"])).is_err());
    Ok(())
}

#[test]
fn yahoo_optional_volume_tracks_the_matching_close() -> Result<()> {
    let http = MockHttp::new(|_, _| {
        Ok(serde_json::to_vec(&json!({
            "chart":{"result":[{
                "meta":{"symbol":"GC=F","currency":"USD","regularMarketTime":1800001201},
                "timestamp":[1800000000,1800000300,1800000600,1800000900],
                "indicators":{"quote":[{"close":[1500,null,1502,1503],"volume":[22,45,null,0]}]}
            }]}
        }))?)
    });
    let mut params = Map::from_iter([("symbol".to_owned(), json!("GC=F"))]);
    let plain = research::call_action(http.as_ref(), "yahoo", "get_history", &params)?;
    assert!(plain.get("volumes").is_none());
    params.insert("include_volume".into(), json!(true));
    let result = research::call_action(http.as_ref(), "yahoo", "get_history", &params)?;
    assert_eq!(result["prices"], plain["prices"]);
    assert_eq!(result["market_time"], 1800001201);
    assert_eq!(result["volumes"].as_object().unwrap().len(), 2);
    assert_eq!(result["volumes"][core::stamp(1800000000.0)?], 22);
    assert_eq!(result["volumes"][core::stamp(1800000900.0)?], 0);
    Ok(())
}

#[test]
fn five_minute_history_stops_at_the_provider_clock_and_keeps_latest_pairs() -> Result<()> {
    let start = 1_650_000_000i64;
    let times: Vec<_> = (0..30).map(|i| start + 300 * i).collect();
    let fixture = json!({"chart":{"result":[{
        "meta":{"symbol":"GC=F","dataGranularity":"5m","currency":"USD","regularMarketTime":start+29*300+10},
        "timestamp":times,"indicators":{"quote":[{"close":vec![100;30],"volume":(0..30).collect::<Vec<_>>()}]}
    }]}});
    let http = MockHttp::new(move |url, _| {
        assert!(url.contains("interval=5m"));
        Ok(serde_json::to_vec(&fixture)?)
    });
    let mut plugin: scheduled::Plugin = serde_json::from_value(json!({
        "provider":"yahoo","action":"get_history","params":{"symbol":"GC=F","include_volume":true,"interval":"5m"}
    }))?;
    scheduled::validate(std::slice::from_ref(&plugin))?;
    let bars = research::call_action(http.as_ref(), "yahoo", "get_history", &plugin.params)?;
    assert_eq!(bars["prices"].as_object().unwrap().len(), 29);
    assert!(
        bars["volumes"]
            .get(core::stamp(times[29] as f64)?)
            .is_none()
    );
    let report = scheduled::reading(http.as_ref(), &plugin)?;
    assert_eq!(report["truncated"], true);
    for k in ["prices", "volumes"] {
        assert_eq!(report["value"][k].as_object().unwrap().len(), 25);
        assert!(
            report["value"][k]
                .get(core::stamp(times[3] as f64)?)
                .is_none()
        );
    }
    assert_eq!(
        report["value"]["volumes"][core::stamp(times[28] as f64)?],
        28
    );
    plugin.params.insert("symbol".into(), json!("SI=F"));
    assert!(research::call_action(http.as_ref(), "yahoo", "get_history", &plugin.params).is_err());
    plugin.params.insert("include_volume".into(), json!("true"));
    assert!(scheduled::validate(&[plugin]).is_err());
    assert_eq!(completed_5m(&json!(start), start + 600, start + 299), None);
    assert_eq!(
        completed_5m(&json!(start + 1), start + 600, start + 600),
        None
    );
    Ok(())
}
