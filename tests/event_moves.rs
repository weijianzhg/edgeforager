#![cfg(analyst_host)]

// Exercise watcher restarts and receipts with local fixtures for both external commands.
mod common;
use anyhow::Result;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

type Watcher<F> = (tempfile::TempDir, F);
fn watcher(delivery: &str) -> Result<Watcher<impl Fn(i64, i64, i64) -> Result<Value>>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let analyst = common::installed_analyst(dir)?;
    let home = dir.join(".edgeforager");
    fs::create_dir_all(&home)?;
    fs::create_dir(dir.join(".openclaw"))?;
    fs::write(
        dir.join(".openclaw/openclaw.json"),
        json!({"commands":{"ownerAllowFrom":["1234567"]},
        "channels":{"telegram":{"dmPolicy":"allowlist","allowFrom":["1234567"]}}})
        .to_string(),
    )?;
    fs::write(home.join("profile.json"),json!({"research_mandate":"PRIVATE","notifications":{"mode":"openclaw-channel","channel":"telegram","target":"1234567",
        "account":"default","delivery":delivery,"scheduled_only":false,"min_score":100}}).to_string())?;
    fs::write(home.join("collection.json"),json!({"markets":["prediction-markets"],"stocks":[],"commodities":[],"event_ids":[],"event_limit":30,"hacker_news":false,
        "topics":[],"rss":[],"extras":["event-moves","event-news"],"base_status":false,"interval":1200,"news_interval":3600,"retention_days":0}).to_string())?;
    let executable = |name: &str, script: &str| -> Result<()> {
        let path = dir.join(name);
        fs::write(&path, script)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        Ok(())
    };
    executable(
        "openclaw",
        r#"#!/bin/sh
[ "$1 $2" = 'message send' ] || exit 2
[ ! -f "$HOME/fail-delivery" ] || exit 1
printf '%s\n' "$*" >> "$HOME/outbox"
printf '%s\n' '{"channel":"telegram","action":"send","messageId":1}'
"#,
    )?;
    #[cfg(target_os = "macos")]
    executable(
        "gtimeout",
        r#"#!/bin/sh
shift 2
[ "$2" = status ] || [ "$OPENSHELL_GATEWAY_ENDPOINT" = https://127.0.0.1:17670 ] || exit 3
exec "$@"
"#,
    )?;
    executable(
        "openshell",
        r#"#!/bin/sh
if [ "$1" = status ]; then
  printf '{"status":"connected","server":"https://127.0.0.1:17670"}'
elif [ "$1 $2" = "sandbox create" ]; then
  [ "$8" = --policy ] && grep -q public_market_feeds "$9" || exit 4
elif [ "$1" = policy ]; then
  printf '{"status":"effective","sandbox":"%s","policy":{"network_policies":{"public_market_feeds":{}}}}' "$6"
elif [ "$7" = depth-worker ]; then
  printf '{"request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":2},"collected_ts":%s,"books":%s}' "$8" "$RECEIVED" "$BOOKS"
elif [ "$7" = public-worker ]; then
  echo public >> "$HOME/captures"
  price=40000
  if [ -f "$HOME/price" ]; then price=$(cat "$HOME/price"); fi
  printf '{"asset_class":"all","request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":22},"collected_ts":%s,"instruments":[{"symbol":"BTC-USD","bars":[{"t":%s,"p":%s}]}]}' "$8" "$NOW" "$((NOW / 300))" "$price"
elif [ "$7" = event-worker ]; then
  echo events >> "$HOME/captures"
  printf '{"asset_class":"prediction-markets","request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":2},"started":%s,"collected_ts":%s,"errors":%s,"prices":%s,"news":%s,"news_coverage":%s}' "$8" "$NOW" "$NOW" "$ERRORS" "$PRICES" "$NEWS" "${COVERAGE:-null}"
fi
"#,
    )?;
    let dir = dir.to_owned();
    let history = std::cell::RefCell::new(Vec::new());
    let run = move |age: i64, p: i64, k: i64| -> Result<Value> {
        let ts = chrono::Utc::now().timestamp() - age;
        let prices = json!({"P:12":[p,ts,"Oregon Senate election","elections","123:456",ts+1000,"The certified statewide result determines settlement."],"K:KXCPI-27MAY-T0.0":[k,ts,"CPI in May · Above 0.0%","KXCPI","KXCPI-27MAY",ts+1000,"The official CPI release determines settlement."]});
        let received = chrono::Utc::now().timestamp();
        let mut books = json!({});
        let size = if age == 70 { 249999999 } else { 250000000 };
        if [100, 90, 70, 40].contains(&age) {
            books["P:123:456"] = json!({"yes":{"ask":[400000,size],"ts":received,"min_size":5000000},"no":{"ask":[610000,200000000],"ts":received,"min_size":5000000}});
        }
        if k > 0 {
            history.borrow_mut().push([ts - 1, k]);
        }
        if [100, 95, 70, 20].contains(&age) {
            let trades = match fs::read(dir.join("trades.json")) {
                Ok(raw) => serde_json::from_slice(&raw)?,
                Err(_) => json!(*history.borrow()),
            };
            books["K:KXCPI-27MAY-T0.0"] = json!({"trades":trades,"no":{"ask":[400000,size],"ts":received,"min_size":0},"yes":{"ask":[610000,200000000],"ts":received,"min_size":0}});
        }
        let missing = fs::read_to_string(dir.join("missing")).unwrap_or_default();
        let missing = missing.parse::<usize>().unwrap_or(0);
        let mut news = vec![];
        for _ in missing..5 {
            news.push(json!({"title":"Oregon Senate election results delayed","source":"https://apnews.com","published":ts-30,"link":"https://news.google.com/rss/articles/TestStory?oc=5"}));
        }
        let news = json!(news);
        let coverage = json!({"topics":5,"missing":missing,"items":5-missing,"retries":missing,
            "request_errors":missing*2,"parse_errors":0,"empty":0,"private":"RAW_ERROR"});
        let mut cmd = Command::new(&analyst);
        cmd.env_clear();
        if dir.join("node").exists() {
            cmd.env("EDGEFORAGER_REVIEW_MODEL", "local-fixture");
        }
        let o = cmd
            .env("EDGEFORAGER_ROOT", dir.join("no checkout"))
            .env("HOME", &dir)
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("NOW", ts.to_string())
            .env("PRICES", prices.to_string())
            .env("NEWS", news.to_string())
            .env("COVERAGE", coverage.to_string())
            .env("BOOKS", books.to_string())
            .env("RECEIVED", received.to_string())
            .env("ERRORS", if k == 0 { r#"["Kalshi"]"# } else { "[]" })
            .args(["watch", "--cycles", "1"])
            .output()?;
        assert_eq!(
            o.status.success(),
            k != 0 && !dir.join("fail-delivery").exists(),
            "age {age} {o:?}"
        );
        let log = fs::read_to_string(home.join("state/audit/mandate_runs.jsonl"))?;
        let rows: Vec<Value> = log
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        Ok(rows
            .into_iter()
            .rev()
            .find(|v| v["market_insights"].is_null())
            .unwrap())
    };
    Ok((tmp, run))
}

#[test]
fn fresh_kalshi_cpi_move_shows_trade_times_and_correct_event() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let t = chrono::Utc::now().timestamp();
    run(200, 400000, 470000)?;
    fs::write(
        tmp.path().join("trades.json"),
        json!([
            [t - 300, 470000],
            [t - 300, 480000],
            [t - 150, 560000],
            [t - 150, 570000]
        ])
        .to_string(),
    )?;
    assert_eq!(run(95, 400000, 560000)?["event_moves"]["sent"], 1);
    let outbox = fs::read_to_string(tmp.path().join("outbox"))?;
    let stamp = |ts| {
        chrono::DateTime::from_timestamp(ts, 0)
            .unwrap()
            .format("%d %b %H:%M")
    };
    assert!(outbox.contains("KXCPI-27MAY-T0.0 · +19.15%"));
    assert!(outbox.contains(&format!(
        "YES 47¢ → 56¢ · Trades {} → {} UTC\nhttps://kalshi.com/markets/kxcpi/cpi/kxcpi-27may",
        stamp(t - 300),
        stamp(t - 150)
    )));
    assert_eq!(outbox.matches("message send").count(), 1);
    Ok(())
}

#[test]
fn kalshi_cpi_suppresses_week_old_price_and_recovers_on_fresh_trades() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let outbox = tmp.path().join("outbox");
    let trades = tmp.path().join("trades.json");
    let t = chrono::Utc::now().timestamp();
    run(200, 400000, 470000)?;
    fs::write(
        &trades,
        json!([[t - 7 * 86400, 470000], [t - 150, 560000]]).to_string(),
    )?;
    let skipped = run(95, 400000, 560000)?;
    assert_eq!(skipped["event_moves"]["unverified_trades"], 1);
    assert_eq!(skipped["event_moves"]["trade_gaps"]["stale"], 1);
    assert_eq!(skipped["event_moves"]["sent"], 0);
    assert!(!outbox.exists());
    // The skipped move must still update the baseline for a fresh reversal.
    fs::remove_file(trades)?;
    assert_eq!(run(70, 400000, 560000)?["event_moves"]["triggered"], 0);
    assert_eq!(run(20, 400000, 470000)?["event_moves"]["sent"], 1);
    let text = fs::read_to_string(outbox)?;
    assert!(text.contains("KXCPI-27MAY-T0.0 · -16.07%"));
    assert!(text.contains("YES 56¢ → 47¢ · Trades"));
    assert!(text.contains("https://kalshi.com/markets/kxcpi/cpi/kxcpi-27may\n"));
    assert!(!text.contains("https://kalshi.com/markets/kxcpi\n"));
    Ok(())
}

#[test]
fn a_prediction_mandate_can_keep_a_qualified_move_on_watch() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let path = tmp.path().join("node");
    // Stub the embedded review host, leaving the watch, depth gates, audit
    // and notification route intact. No real model or network required.
    fs::write(
        &path,
        r#"#!/bin/sh
input=$(cat)
[ "$EDGEFORAGER_REVIEW_MODEL" = local-fixture ] || exit 1
case "$input" in *notifications*|*local-fixture*|*reviewer*) exit 2;; esac
case "$input" in *PRIVATE*) ;; *) exit 3;; esac
case "$input" in *event0*) ;; *) exit 4;; esac
echo '{"alert":[],"watch":[[{"subject":"event0","field":"pct","value":17.5}]],"reviewed":1,"invalid":0,"rejected":0}'
"#,
    )?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    run(110, 400000, 400000)?;
    let result = run(90, 470000, 340000)?;
    assert_eq!(result["event_moves"]["triggered"], 1);
    assert_eq!(result["event_moves"]["selected"], 0);
    assert_eq!(result["attention"]["watch"], json!([["event0.pct"]]));
    assert!(!tmp.path().join("outbox").exists());
    Ok(())
}

#[test]
fn movement_watch_uses_private_route_and_distinct_transitions() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let outbox = tmp.path().join("outbox");
    assert_eq!(run(190, 30000, 970000)?["event_moves"]["triggered"], 0);
    assert_eq!(run(150, 99999, 900000)?["event_moves"]["triggered"], 0);
    assert_eq!(run(110, 400000, 400000)?["event_moves"]["compared"], 0);
    assert!(!outbox.exists());
    assert_eq!(run(90, 470000, 340000)?["event_moves"]["triggered"], 1);
    assert_eq!(run(70, 600000, 500000)?["event_moves"]["thin"], 2);
    assert_eq!(run(60, 600000, 500000)?["event_moves"]["triggered"], 0);
    assert_eq!(run(40, 390000, 0)?["status"], "Missing prices");
    assert_eq!(run(20, 390000, 400000)?["event_moves"]["sent"], 1);
    assert_eq!(run(10, 900000, 99999)?["event_moves"]["sent"], 0);
    let text = fs::read_to_string(outbox)?;
    assert_eq!(text.matches("message send").count(), 3);
    assert_eq!(
        text.matches("**Main research · EdgeForager**\nPrice moves")
            .count(),
        3
    );
    assert_eq!(text.matches("Related news · AP").count(), 2);
    assert!(text.contains("Oregon Senate election results delayed"));
    assert!(text.contains("https://news.google.com/rss/articles/TestStory?oc=5"));
    assert_eq!(
        text.matches("Venue rules · The official CPI release")
            .count(),
        1
    );
    assert!(text.contains("40¢ → 47¢") && text.contains("60¢ → 39¢") && text.contains("50¢ → 40¢"));
    assert!(
        !text.contains("PRIVATE")
            && !text.contains("47¢ → 60¢")
            && text.contains("YES 40¢ ($100.00) · NO 61¢ ($122.00)")
    );
    Ok(())
}

#[test]
fn daily_digest_counts_each_qualifying_contract_once() -> Result<()> {
    let (tmp, run) = watcher("daily")?;
    let outbox = tmp.path().join("outbox");
    run(110, 400000, 400000)?;
    let first = run(100, 470000, 470000)?;
    assert_eq!(first["event_moves"]["triggered"], 2);
    assert_eq!(first["event_moves"]["delivery"], json!(["digest-queued"]));
    assert_eq!(run(40, 390000, 470000)?["event_moves"]["triggered"], 1);
    assert!(!outbox.exists());

    // Move the isolated queue into the previous window to exercise actual delivery.
    let db = rusqlite::Connection::open(tmp.path().join(".edgeforager/state/alerts.sqlite3"))?;
    db.execute("UPDATE digest SET period = period - 1", [])?;
    run(20, 390000, 470000)?;
    let text = fs::read_to_string(outbox)?;
    assert!(text.contains("2 markets qualified"), "{text}");
    assert!(!text.contains("Oregon Senate") && !text.contains("CPI in May"));
    Ok(())
}

#[test]
fn failed_alert_has_a_delivery_status_even_with_partial_prices() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    run(110, 400000, 400000)?;
    fs::write(tmp.path().join("fail-delivery"), "")?;
    let failed = run(40, 470000, 0)?;
    assert_eq!(failed["status"], "Alert delivery incomplete");
    assert_eq!(failed["event_moves"]["partial_prices"], true);
    assert_eq!(failed["event_moves"]["sent"], 0);
    assert_eq!(failed["failures"], 1);
    assert!(!tmp.path().join("outbox").exists());
    Ok(())
}

#[test]
fn news_outage_does_not_block_price_alerts_and_recovers_across_restarts() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let health = || -> Result<()> {
        let result = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("HOME", tmp.path())
            .env("PATH", format!("{}:/usr/bin:/bin", tmp.path().display()))
            .args(["alerts", "health", "--notify"])
            .output()?;
        assert!(result.status.success(), "{result:?}");
        Ok(())
    };
    let missing = tmp.path().join("missing");
    fs::write(&missing, "5")?;
    assert_eq!(run(110, 400000, 400000)?["news_failures"], 1);
    let alert = run(90, 470000, 400000)?;
    assert_eq!(alert["status"], "Completed");
    assert_eq!(alert["event_moves"]["sent"], 1);
    assert_eq!(alert["failures"], 0);
    assert_eq!(alert["news_failures"], 2);
    assert_eq!(alert["event_moves"]["news_coverage"]["missing"], 5);
    let text = fs::read_to_string(tmp.path().join("outbox"))?;
    assert!(text.contains("Venue rules") && !text.contains("Related news"));
    health()?;
    assert!(!fs::read_to_string(tmp.path().join("outbox"))?.contains("Scan health"));
    fs::write(&missing, "1")?;
    let partial = run(40, 390000, 400000)?;
    assert_eq!(partial["news_failures"], 3);
    assert_eq!(partial["event_moves"]["news_coverage"]["items"], 4);
    assert!(fs::read_to_string(tmp.path().join("outbox"))?.contains("Related news · AP"));
    health()?;
    health()?;
    fs::remove_file(&missing)?;
    assert_eq!(run(20, 390000, 400000)?["news_failures"], 0);
    health()?;
    health()?;
    let text = fs::read_to_string(tmp.path().join("outbox"))?;
    assert_eq!(
        text.matches("news coverage incomplete").count(),
        1,
        "{text}"
    );
    assert_eq!(text.matches("news coverage recovered").count(), 1);
    assert!(!text.contains("RAW_ERROR"));
    for file in ["mandate_runs.jsonl", "collector_requests.jsonl"] {
        let logs = fs::read_to_string(tmp.path().join(".edgeforager/state/audit").join(file))?;
        assert!(logs.contains("news_coverage") && !logs.contains("RAW_ERROR"));
    }
    Ok(())
}

#[test]
fn venue_only_ignores_unrequested_news_even_if_returned_by_worker() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let config = tmp.path().join(".edgeforager/collection.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&config)?)?;
    settings["extras"] = json!(["event-moves"]);
    fs::write(config, settings.to_string())?;
    run(110, 400000, 400000)?;
    let last = run(90, 470000, 400000)?;
    assert!(last["event_moves"]["news_coverage"].is_null());
    let text = fs::read_to_string(tmp.path().join("outbox"))?;
    assert!(text.contains("Venue rules · The certified statewide result"));
    assert!(!text.contains("news.google.com") && !text.contains("Related news"));
    Ok(())
}

#[test]
fn reminders_omit_news_and_market_details() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let config = tmp.path().join(".edgeforager/profile.json");
    let mut profile: Value = serde_json::from_slice(&fs::read(&config)?)?;
    profile["notifications"]["scheduled_only"] = json!(true);
    profile["notifications"]["titles"] = json!({"default":"US elections"});
    fs::write(config, profile.to_string())?;
    run(110, 400000, 400000)?;
    run(100, 480000, 480000)?;
    let text = fs::read_to_string(tmp.path().join("outbox"))?;
    assert!(text.contains("**US elections · EdgeForager**\nPrivate reminder"));
    for detail in [
        "news.google.com",
        "Oregon",
        "CPI in May",
        "Venue rules",
        "¢",
    ] {
        assert!(!text.contains(detail));
    }
    Ok(())
}

#[test]
fn fresh_setup_runs_both_starters_without_a_model() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let home = tmp.path().join(".edgeforager");
    for file in ["profile.json", "collection.json"] {
        fs::remove_file(home.join(file))?;
    }
    use std::{io::Write, process::Stdio};
    let mut setup = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env_clear()
        .env("HOME", tmp.path())
        .arg("setup")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    setup.stdin.take().unwrap().write_all(b"\n\n")?;
    let setup = setup.wait_with_output()?;
    assert!(setup.status.success(), "{setup:?}");
    let profile: Value = serde_json::from_slice(&fs::read(home.join("profile.json"))?)?;
    assert_eq!(profile["active_chat_model"], Value::Null);
    assert_eq!(run(200, 400000, 400000)?["event_moves"]["triggered"], 0);
    let second = run(100, 470000, 470000)?;
    assert_eq!(second["event_moves"]["triggered"], 2);
    assert_eq!(second["event_moves"]["delivery"], json!(["local"]));
    assert!(!tmp.path().join("outbox").exists());
    let log = fs::read_to_string(home.join("state/audit/mandate_runs.jsonl"))?;
    assert_eq!(log.lines().count(), 4);
    let rows: Vec<Value> = log
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(
        rows.iter()
            .filter(|row| row["market_insights"]["received"] == 1)
            .count(),
        2
    );
    let db = rusqlite::Connection::open(home.join("state/watch-snapshots.sqlite3"))?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM snapshots", [], |r| r.get::<_, i64>(0))?,
        2
    );
    // Repeated watches must also work on hosts without local model weights.
    let t = chrono::Utc::now().timestamp();
    let result = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env_clear()
        .env("HOME", tmp.path())
        .env("PATH", format!("{}:/usr/bin:/bin", tmp.path().display()))
        .env("NOW", t.to_string())
        .env(
            "PRICES",
            json!({"P:12":[470000,t,"Example","test"],"K:ABC":[470000,t,"Example","abc"]})
                .to_string(),
        )
        .env("NEWS", "[]")
        .env("ERRORS", "[]")
        .args(["watch", "--cycles", "2", "--interval", "1"])
        .output()?;
    assert!(result.status.success(), "{result:?}");
    let log = fs::read_to_string(home.join("state/audit/mandate_runs.jsonl"))?;
    let rows: Vec<Value> = log
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let last = rows
        .iter()
        .rev()
        .find(|row| row["event_moves"].is_object())
        .unwrap();
    assert_eq!(last["event_moves"]["news_coverage"]["missing"], 5);
    assert_eq!(last["news_failures"], 2);
    Ok(())
}

#[test]
fn opt_out_and_existing_profiles_are_preserved() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let setup = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("EDGEFORAGER_HOME", tmp.path())
            .env("HOME", tmp.path())
            .args(["setup", "--non-interactive"])
            .args(extra)
            .output()
    };
    assert!(setup(&["--no-starter"])?.status.success());
    assert!(setup(&[])?.status.success());
    assert!(!tmp.path().join("mandates.json").exists());
    Ok(())
}

#[test]
fn identical_prices_share_storage_until_a_slower_watch_advances() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let home = tmp.path().join(".edgeforager");
    for file in ["profile.json", "collection.json"] {
        fs::remove_file(home.join(file))?;
    }
    assert!(
        Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("HOME", tmp.path())
            .args(["setup", "--non-interactive"])
            .output()?
            .status
            .success()
    );
    let path = home.join("mandates.json");
    let mut list: Vec<Value> = serde_json::from_slice(&fs::read(&path)?)?;
    // Changing shared retention only updates collection.json. The dashboard
    // must derive the same revision as the watcher for every saved copy.
    let collection = home.join("collection.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&collection)?)?;
    settings["retention_days"] = json!(37);
    fs::write(collection, settings.to_string())?;
    for i in 0..2 {
        for interval in [300, 3600] {
            let mut copy = list[i].clone();
            copy.as_object_mut().unwrap().remove("built_in");
            copy["id"] = json!(format!("copy-{i}-{interval}"));
            copy["settings"]["interval"] = json!(interval);
            copy["settings"]["stocks"].as_array_mut().unwrap().reverse();
            list.push(copy);
        }
    }
    fs::write(&path, serde_json::to_vec(&list)?)?;
    run(200, 400000, 400000)?;
    let db = rusqlite::Connection::open(home.join("state/watch-snapshots.sqlite3"))?;
    let counts = || {
        db.query_row(
            "SELECT (SELECT count(*) FROM snapshots), count(*), count(DISTINCT snapshot) FROM watches",
            [],
            |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?)),
        )
    };
    assert_eq!(counts()?, (2, 6, 2));
    let dashboard = common::DashboardHarness::spawn(&home, std::path::Path::new(""))?;
    let read = |interval: u64| -> Result<Value> {
        use sha2::{Digest, Sha256};
        let key = hex::encode(Sha256::digest(format!("copy-1-{interval}")));
        dashboard.get_json(&format!("/api/market-insights/{key}/snapshot"))
    };
    for interval in [300, 3600] {
        let snapshot = read(interval)?;
        assert_eq!(snapshot["intervalSeconds"], interval);
        assert_eq!(snapshot["rows"][0]["bars"][0]["p"], 40000.);
    }
    let captures = fs::read_to_string(tmp.path().join("captures"))?;
    assert_eq!(captures.lines().count(), 2);
    assert!(captures.contains("events") && captures.contains("public"));

    // --cycles forces all enabled watches due. Withhold the hourly pair on
    // this turn, then let all six advance together on the next one.
    for item in &mut list {
        if item["settings"]["interval"] == 3600 {
            item["enabled"] = json!(false);
        }
    }
    fs::write(&path, serde_json::to_vec(&list)?)?;
    fs::write(tmp.path().join("price"), "41000")?;
    run(100, 410000, 410000)?;
    assert_eq!(counts()?, (4, 6, 4));
    assert_eq!(read(3600)?["status"], "disabled");
    assert_eq!(read(300)?["rows"][0]["bars"][0]["p"], 41000.);
    for item in &mut list {
        item["enabled"] = json!(true);
    }
    fs::write(&path, serde_json::to_vec(&list)?)?;
    assert_eq!(read(3600)?["rows"][0]["bars"][0]["p"], 40000.);
    fs::write(tmp.path().join("price"), "42000")?;
    run(90, 420000, 420000)?;
    for interval in [300, 3600] {
        assert_eq!(read(interval)?["rows"][0]["bars"][0]["p"], 42000.);
    }
    assert_eq!(counts()?, (2, 6, 2));
    assert_eq!(
        fs::read_to_string(tmp.path().join("captures"))?
            .lines()
            .count(),
        6
    );
    Ok(())
}
