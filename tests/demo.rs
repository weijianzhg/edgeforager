#![cfg(analyst_host)]

mod common;
use anyhow::Result;
use reqwest::blocking::Client;
use std::{fs, process::Command, time::Duration};

#[test]
fn installed_demo_is_offline_and_separate_from_the_live_dashboard() -> Result<()> {
    common::init_crypto();
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let profile = home.join(".edgeforager");
    fs::create_dir(&profile)?;
    fs::write(profile.join("profile.json"), "PRIVATE SENTINEL")?;
    let port = common::free_port()?;
    let url = format!("http://127.0.0.1:{port}");
    for flag in ["--live", "--installed", "--model", "--url", "--classic"] {
        let output = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .args(["demo", flag, "--help"])
            .output()?;
        assert!(!output.status.success(), "{flag} should not be accepted");
    }
    let _server = common::ChildGuard(
        Command::new(common::installed_analyst(home)?)
            .current_dir(home)
            .env_clear()
            .env("HOME", home)
            .env("PATH", "")
            .env("TMPDIR", home.join("missing"))
            .env("EDGEFORAGER_ROOT", home.join("missing"))
            .args(["demo", "--port", &port.to_string()])
            .spawn()?,
    );
    let timeout = Duration::from_secs(5);
    let client = Client::builder().no_proxy().timeout(timeout).build()?;
    common::wait_until(timeout, || client.head(&url).send().is_ok());
    let response = client.get(&url).send()?.error_for_status()?;
    let policy = response.headers()["Content-Security-Policy"].to_str()?;
    assert!(policy.contains("connect-src 'none'"));
    assert!(policy.contains("default-src 'none'") && !policy.contains("https:"));
    let body = response.text()?;
    assert!(body.contains("Market insights") && body.contains("data-mode=\"offline\""));

    assert!(!body.contains("PRIVATE SENTINEL") && !body.contains("{{examples}}"));
    for path in [
        "market.css",
        "market.js",
        "mo.png",
        "Mono.woff2",
        "Inter.woff2",
    ] {
        let bytes = client
            .get(format!("{url}/{path}"))
            .send()?
            .error_for_status()?
            .bytes()?;
        assert!(!bytes.is_empty(), "{path}");
    }
    assert_eq!(client.post(&url).send()?.status(), 405);
    assert_eq!(
        client
            .get(&url)
            .header("Host", "example.org")
            .send()?
            .status(),
        403
    );
    for path in [
        "profile.json",
        "api/summary",
        "api/profile",
        "edgeforager/insights.local.json",
        "scanner.mjs",
        "demo.js",
        "demo.css",
    ] {
        assert_eq!(client.get(format!("{url}/{path}")).send()?.status(), 404);
    }
    assert_eq!(fs::read_dir(&profile)?.count(), 1);
    assert_eq!(
        fs::read_to_string(profile.join("profile.json"))?,
        "PRIVATE SENTINEL"
    );
    Ok(())
}

#[test]
fn demo_starts_simulated_and_only_serves_the_enabled_watch() -> Result<()> {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    common::init_crypto();
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    assert!(
        common::cli_command(home)
            .args(["setup", "--non-interactive", "--model", "inkling-2-mini"])
            .output()?
            .status
            .success()
    );
    let roster = home.join("mandates.json");
    let mut entries: Value = serde_json::from_slice(&fs::read(&roster)?)?;
    let watch = &entries[1];
    let hash = |s: &str| hex::encode(Sha256::digest(s.as_bytes()));
    let revision = hash(&watch.to_string());
    let key = hash(watch["id"].as_str().unwrap());
    let port = common::free_port()?;
    let url = format!("http://127.0.0.1:{port}");
    let _server = common::ChildGuard(
        common::cli_command(home)
            .env("PATH", "")
            .args(["demo", "--port", &port.to_string()])
            .spawn()?,
    );
    let timeout = Duration::from_secs(5);
    let client = Client::builder().no_proxy().timeout(timeout).build()?;
    common::wait_until(timeout, || client.head(&url).send().is_ok());
    let html = client.get(&url).send()?.text()?;
    assert!(html.contains("data-mode=\"watch\"") && !html.contains("data-mode=\"live\""));
    let get = |route: &str| -> Result<Value> {
        Ok(client
            .get(format!("{url}/{route}"))
            .send()?
            .error_for_status()?
            .json()?)
    };
    let snapshot = || get("edgeforager/insights.local.json");
    assert_eq!(get("market-available")?, true);
    assert_eq!(snapshot()?, json!({"status":"waiting"}));
    let folder = home.join("state/market-insights");
    fs::create_dir_all(&folder)?;
    let file = folder.join(format!("{key}.json"));
    let end = chrono::Utc::now().timestamp() / 300;
    for (time, result) in [(end - 288, "waiting"), (end, "complete")] {
        fs::write(&file,json!({"revision":revision,"private":"secret","snapshot":{"end":time,"status":"complete","rows":[]}}).to_string())?;
        let data = snapshot()?;
        assert_eq!(data["status"], result);
        assert!(!data.to_string().contains("secret"));
    }
    assert_eq!(snapshot()?["intervalSeconds"], 300);
    entries[1]["settings"]["interval"] = json!(600);
    fs::write(&roster, entries.to_string())?;
    assert_eq!(snapshot()?["status"], "waiting");
    entries[1]["enabled"] = json!(false);
    fs::write(&roster, entries.to_string())?;
    assert_eq!(get("market-available")?, false);
    assert_eq!(snapshot()?, json!({"status":"disabled"}));
    fs::write(roster, "[]")?;
    assert_eq!(get("market-available")?, false);

    // A primary watch can also use the market feed. Respect its pause flag.
    fs::write(
        home.join("collection.json"),
        entries[1]["settings"].to_string(),
    )?;
    assert_eq!(get("market-available")?, false);
    let profile = home.join("profile.json");
    let mut p: Value = serde_json::from_slice(&fs::read(&profile)?)?;
    p["mandate_enabled"] = json!(true);
    fs::write(profile, p.to_string())?;
    assert_eq!(get("market-available")?, true);
    let db = home.join("state/watch-snapshots.sqlite3");
    fs::write(&db, b"unreadable database")?;
    assert_eq!(
        client
            .get(format!("{url}/edgeforager/insights.local.json"))
            .send()?
            .status(),
        503
    );
    fs::remove_file(db)?;
    assert_eq!(snapshot()?["status"], "waiting");
    Ok(())
}
