#![cfg(analyst_host)]
//! Both supported platforms run these tests against the installed analyst,
//! outside the checkout, without host OpenClaw or live market requests.
mod common;
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::{Command, Output, Stdio},
    time::Duration,
};

fn setup(home: &Path, replies: &str) -> Result<Output> {
    let mut child = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/setup.sh"))
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("EDGEFORAGER_ROOT", home.join("missing-checkout"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(replies.as_bytes())?;
    Ok(child.wait_with_output()?)
}

fn read(path: impl AsRef<Path>) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

#[test]
fn installed_setup_creates_a_model_free_watch_and_keeps_cancelled_edits_private() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    common::installed_analyst(home)?;
    let profile = home.join(".edgeforager");
    let cancelled = setup(home, "\nn\n")?;
    assert!(!cancelled.status.success());
    for file in [
        "profile.json",
        "mandates.json",
        "collection.json",
        "live.json",
    ] {
        assert!(!profile.join(file).exists());
    }
    let out = setup(home, "maybe\n\ns\n\n")?;
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr)?;
    for label in [
        "Private analyst",
        "Mo, your scout",
        "1 of 3",
        "2 of 3",
        "3 of 3",
        "Local only",
    ] {
        assert!(stderr.contains(label), "{stderr}");
    }
    assert!(stderr.contains("Model number") && !stderr.contains(['\x1b', '▀', '▄']));
    let stdout = String::from_utf8(out.stdout)?;
    assert!(stdout.contains("See you in the dashboard!"));
    assert!(stdout.contains("edgeforager dashboard") && stdout.contains("Start research"));
    let p = read(profile.join("profile.json"))?;
    assert_eq!(p["active_chat_model"], Value::Null);
    assert_eq!(p["mandate_enabled"], false);
    assert_eq!(p["notifications"]["mode"], "local");
    let mandates = read(profile.join("mandates.json"))?;
    assert!(stderr.contains("Market Insights") && stderr.contains("Yahoo Finance"));
    assert_eq!(mandates.as_array().unwrap().len(), 2);
    assert_eq!(mandates[0]["enabled"], true);
    let template: Value = serde_json::from_str(include_str!("../mandates/market-insights.json"))?;
    let second = &mandates[1];
    assert_ne!(second["id"], mandates[0]["id"]);
    assert_eq!(second["name"], template["name"]);
    assert_eq!(second["enabled"], false);
    assert_eq!(
        second["settings"]["extras"],
        serde_json::json!(["market-insights"])
    );
    assert_eq!(second["settings"]["interval"], 300);
    for k in ["stocks", "commodities"] {
        assert_eq!(second["settings"][k], template["feeds"][k]);
    }
    assert!(!profile.join("live.json").exists());
    let out = setup(home, "stocks\nAMD\n60\nPRIVATE TEST\ns\nn\n")?;
    assert!(!out.status.success());
    assert_eq!(read(profile.join("profile.json"))?, p);
    assert_eq!(read(profile.join("mandates.json"))?, mandates);
    Ok(())
}

#[test]
fn missing_models_do_not_route_a_private_profile_to_aws() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    common::installed_analyst(home)?;
    let out = setup(
        home,
        "n\ninvalid\nstocks\nmsft\n0\n60\n\ninkling-2-mini\nr\ns\ny\n",
    )?;
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr)?;
    assert!(stderr.contains("No local chat models") && !stderr.contains("inkling-2-mini"));
    assert!(!stderr.contains("bedrock-ergo"));
    let profile = home.join(".edgeforager");
    assert!(read(profile.join("profile.json"))?["active_chat_model"].is_null());
    assert_eq!(
        read(profile.join("collection.json"))?["stocks"],
        json!(["MSFT"])
    );
    assert!(!profile.join("mandates.json").exists());
    let out = setup(home, "\n\n\n\nh\nbedrock-ergo\ny\n")?;
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr)?;
    assert!(stderr.contains("Charges may apply") && stderr.contains("global inference"));
    assert_eq!(
        read(profile.join("profile.json"))?["active_chat_model"],
        "bedrock-ergo"
    );
    Ok(())
}

#[test]
fn server_alias_mismatch_can_be_retried_without_requesting_inference() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    common::installed_analyst(home)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let profile = home.join(".edgeforager");
    fs::create_dir_all(&profile)?;
    fs::write(
        profile.join("models.local.json"),
        json!({"desk":{
            "backend":"external-openai","role":"chat","alias":"test","display_name":"Local",
            "context_window":16384,"base_url":format!("http://{}",listener.local_addr()?),
            "api_key":"secret-fixture"
        }})
        .to_string(),
    )?;
    let server = std::thread::spawn(move || -> Result<()> {
        for id in ["other", "test"] {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut lines = BufReader::new(&stream).lines();
            assert_eq!(lines.next().unwrap()?, "GET /v1/models HTTP/1.1");
            for line in lines {
                if line?.is_empty() {
                    break;
                }
            }
            let body = json!({"data":[{"id":id}]}).to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
        }
        Ok(())
    });
    let out = setup(home, "n\nstocks\nMSFT\n60\n\n1\ndesk\ny\n")?;
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr)?;
    assert!(
        stderr.contains("Can't verify") && stderr.contains("confirmed the model ID"),
        "{stderr}"
    );
    assert!(stderr.contains("Your market choices are still here"));
    assert!(!stderr.contains("secret-fixture"));
    assert_eq!(stderr.matches("Stock and ETF tickers").count(), 1);
    assert_eq!(
        read(profile.join("profile.json"))?["active_chat_model"],
        "desk"
    );
    server.join().unwrap()?;
    Ok(())
}
