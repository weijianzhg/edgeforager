//! CLI public/private boundary checks use isolated, disposable profiles only.
use serde_json::{Value as V, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
fn cmd(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env("EDGEFORAGER_HOME", home)
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap()
}
fn ok(home: &Path, args: &[&str]) -> String {
    let out = cmd(home, args);
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}
fn preview(h: &Path) -> V {
    serde_json::from_str(&ok(h, &["collect", "--dry-run"])).unwrap()
}
#[cfg(analyst_host)]
#[test]
fn setup_multi_market_and_private_projection() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    ok(
        h,
        &[
            "setup",
            "--non-interactive",
            "--interests",
            "stocks,crypto,commodities",
            "--venues",
            "base-dex,equities-public",
            "--stocks",
            "AMD,TSLA",
            "--topics",
            "chips,oil",
            "--rss",
            "fed",
            "--size-weth",
            "0.70",
            "--mandate",
            "PRIVATE CANARY",
            "--usdc-balance",
            "54321.99",
            "--news-interval",
            "1800",
            "--interval",
            "300",
        ],
    );
    let public = preview(h);
    assert_eq!(public["stocks"], json!(["AMD", "TSLA"]));
    assert_eq!(public["base"], true);
    assert_eq!(public["commodities"], json!([]));
    assert_eq!(public["topics"], json!(["chips", "oil"]));
    assert_eq!(public["rss"], json!(["fed"]));
    for marker in [
        "PRIVATE",
        "54321",
        "mandate",
        "0.7",
        "interval",
        "portfolio",
        "notifications",
        "disabled",
        "owner",
        "model",
        "venue",
    ] {
        assert!(!public.to_string().contains(marker), "{marker}")
    }
    ok(
        h,
        &[
            "setup",
            "--non-interactive",
            "--size-weth",
            "0.07",
            "--mandate",
            "OTHER PRIVATE",
        ],
    );
    assert_eq!(preview(h), public);
    let private = fs::read(h.join("profile.json")).unwrap();
    ok(
        h,
        &[
            "collection",
            "--markets",
            "prediction-markets",
            "--event-ids",
            "100,200",
            "--event-limit",
            "2",
            "--hacker-news",
            "false",
            "--rss",
            "",
        ],
    );
    let p = preview(h);
    assert_eq!(p["base"], false);
    assert_eq!(p["stocks"], json!([]));
    assert_eq!(p["event_ids"], json!(["100", "200"]));
    assert_eq!(p["topics"], json!([]));
    assert_eq!(fs::read(h.join("profile.json")).unwrap(), private);
    let override_p: V =
        serde_json::from_str(&ok(h, &["collect", "--dry-run", "--asset-class", "stocks"])).unwrap();
    assert_eq!(override_p["stocks"], public["stocks"]);
    assert_eq!(preview(h), p);
}
#[test]
fn invalid_inputs_do_not_replace_settings() {
    let temp = tempfile::tempdir().unwrap();
    let h = temp.path();
    ok(
        h,
        &["collection", "--markets", "stocks", "--stocks", "ABCD"],
    );
    let before = fs::read(h.join("collection.json")).unwrap();
    for (k, v) in [
        ("--markets", "unknown"),
        ("--venues", "unknown"),
        ("--stocks", "NVDA/../../A"),
        ("--stocks", ""),
        ("--rss", "https://example.com"),
        ("--event-ids", "1&limit=500"),
        ("--topics", "\nhttp://localhost"),
        ("--interval", "0"),
        ("--news-interval", "0"),
        ("--retention-days", "90000"),
    ] {
        assert!(!cmd(h, &["collection", k, v]).status.success(), "{k} {v}");
    }
    ok(h, &["collection", "--dry-run", "--stocks", "NVDA"]);
    assert_eq!(before, fs::read(h.join("collection.json")).unwrap());
}
#[test]
fn handles_legacy_profiles_without_silent_broadening() {
    let temp = tempfile::tempdir().unwrap();
    let h = temp.path();
    fs::write(
        h.join("profile.json"),
        r#"{"interests":["stocks","commodities"],"venues":["futures-energy"]}"#,
    )
    .unwrap();
    let p = preview(h);
    assert_eq!(p["base"], false);
    assert_eq!(p["stocks"], json!([]));
    assert_eq!(p["commodities"].as_array().unwrap().len(), 5);
    fs::write(
        h.join("profile.json"),
        r#"{"interests":["stocks"],"venues":["base-dex"]}"#,
    )
    .unwrap();
    assert!(!cmd(h, &["collect", "--dry-run"]).status.success());
    ok(h, &["collection", "--markets", "crypto"]);
    assert_eq!(preview(h)["base"], true);
}

#[test]
fn event_news_is_an_explicit_choice_for_the_two_venue_preset() {
    let temp = tempfile::tempdir().unwrap();
    let h = temp.path();
    ok(
        h,
        &[
            "collection",
            "--markets",
            "prediction-markets",
            "--hacker-news",
            "false",
        ],
    );
    assert_eq!(preview(h)["extras"], json!([]));
    assert!(
        !cmd(h, &["collection", "--extras", "event-news"])
            .status
            .success()
    );
    assert!(
        !cmd(h, &["collection", "--venues", "kalshi"])
            .status
            .success()
    );
    ok(h, &["collection", "--extras", "event-moves"]);
    assert_eq!(preview(h)["extras"], json!(["event-moves"]));
    ok(
        h,
        &[
            "collection",
            "--extras",
            "event-moves,event-news",
            "--venues",
            "polymarket,kalshi",
        ],
    );
    let public = preview(h);
    assert_eq!(public["extras"], json!(["event-moves", "event-news"]));
    assert_eq!(public["topics"], json!([]));
    assert_eq!(public["rss"], json!([]));
    for (key, val) in [
        ("--markets", "stocks"),
        ("--venues", "polymarket"),
        ("--event-ids", "123"),
        ("--rss", "fed"),
        ("--hacker-news", "true"),
        ("--extras", "event-moves,books"),
    ] {
        assert!(
            !cmd(h, &["collection", key, val]).status.success(),
            "{key} {val}"
        );
        assert_eq!(preview(h), public);
    }
    let stocks: V =
        serde_json::from_str(&ok(h, &["collect", "--dry-run", "--asset-class", "stocks"])).unwrap();
    assert_eq!(stocks["extras"], json!([]));
    ok(h, &["collection", "--extras", "event-moves"]);
    assert_eq!(preview(h)["extras"], json!(["event-moves"]));
}

#[test]
fn evidence_planning_and_previews_need_no_private_profile() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path().join("My profile");
    let response = ok(
        &h,
        &["evidence", "--question", "PRIVATE question about NVDA"],
    );
    let suggestion: V = serde_json::from_str(&response).unwrap();
    assert_eq!(suggestion["semantic"], false);
    assert_eq!(suggestion["needs"]["stocks"], json!(["NVDA"]));
    assert!(!response.contains("PRIVATE"));
    assert_eq!(preview(&h)["base"], true);
    assert!(!h.exists());
    #[cfg(not(analyst_host))]
    {
        assert!(!cmd(&h, &["collect"]).status.success());
        assert!(
            !cmd(
                &h,
                &["evidence", "--model", "example", "--question", "NVDA"]
            )
            .status
            .success()
        );
        assert!(!h.exists());
    }
}

#[test]
fn stock_benchmarks_are_bounded_and_legacy_plans_stay_stable() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    ok(
        h,
        &[
            "collection",
            "--markets",
            "stocks",
            "--stocks",
            "AMD",
            "--extras",
            "tech-index",
        ],
    );
    let legacy = preview(h);
    assert!(legacy.get("benchmark").is_none());
    for symbol in ["SPY", "IWM", "DIA"] {
        ok(h, &["collection", "--benchmark", symbol]);
        let plan = preview(h);
        assert_eq!(plan["benchmark"], symbol);
        assert_eq!(plan["stocks"], json!(["AMD"]));
        assert_eq!(plan["extras"], json!(["tech-index"]));
    }
    assert!(
        !cmd(h, &["collection", "--benchmark", "unapproved"])
            .status
            .success()
    );
    ok(h, &["collection", "--extras", ""]);
    let disabled = preview(h);
    assert!(disabled.get("benchmark").is_none());
    assert_eq!(disabled["extras"], json!([]));
    ok(h, &["collection", "--benchmark", "qqq"]);
    assert_eq!(preview(h), legacy);
}

#[cfg(analyst_host)]
#[test]
fn watch_preview_uses_enabled_public_plans_even_while_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    ok(
        h,
        &["setup", "--non-interactive", "--model", "inkling-2-mini"],
    );
    let path = h.join("mandates.json");
    let mut roster: V = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    roster[0]["name"] = json!("PRIVATE NAME");
    roster[0]["question"] = json!("PRIVATE QUESTION");
    let mut other = roster[0].clone();
    other["id"] = json!("second");
    roster.as_array_mut().unwrap().push(other);
    fs::write(&path, roster.to_string()).unwrap();
    let mode = h.join("state/research-mode.json");
    fs::write(&mode, r#""stopped""#).unwrap();
    let preview = |extra: &[&str]| {
        let output = ok(h, &[&["watch", "--dry-run"][..], extra].concat());
        assert!(!output.contains("PRIVATE"));
        serde_json::from_str::<V>(&output).unwrap()
    };
    let plans = preview(&[]);
    assert_eq!(plans.as_array().unwrap().len(), 2);
    assert_eq!(plans[1]["extras"], json!(["market-insights"]));
    assert_eq!(plans[1]["stocks"].as_array().unwrap().len(), 12);
    assert_eq!(plans[1]["commodities"].as_array().unwrap().len(), 10);
    assert_eq!(plans[0]["venues"], json!(["Polymarket", "Kalshi"]));
    assert_eq!(plans[0]["base"], false);
    assert_eq!(plans[0]["google_news_topics"].as_array().unwrap().len(), 5);
    assert_eq!(preview(&["--asset-class", "crypto"])[0]["base"], true);
    let single = cmd(h, &["collect", "--dry-run"]);
    assert!(String::from_utf8_lossy(&single.stderr).contains("watch --dry-run"));
    assert_eq!(
        serde_json::from_slice::<V>(&single.stdout).unwrap()["base"],
        true
    );
    for m in roster.as_array_mut().unwrap() {
        m["enabled"] = json!(false);
    }
    fs::write(&path, roster.to_string()).unwrap();
    assert_eq!(preview(&[]), json!([]));
    assert_eq!(fs::read_to_string(mode).unwrap(), r#""stopped""#);
    assert!(!h.join("state/watch.lock").exists());
    assert!(!h.join("state/audit/mandate_runs.jsonl").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_preflight_requires_a_working_local_collector_and_cleans_up() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let stub = |tool: &str, body: &str| {
        let path = home.join(tool);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    };
    stub("gtimeout", r#"shift 3; exec "$@""#);
    stub(
        "openshell",
        r#"
[ -z "${OPENSHELL_GATEWAY_INSECURE-}" ]
if [ "$1" = status ]; then
    case "$CASE" in
      offline) exit 1 ;;
      disconnected) echo '{"status":"disconnected","server":"https://localhost:17670"}' ;;
      remote) echo '{"status":"connected","server":"https://localhost.example.org"}' ;;
      *) echo '{"status":"connected","server":"https://localhost:17670"}' ;;
    esac
    exit 0
fi
echo "$2" >> "$HOME/calls"
[ "$OPENSHELL_GATEWAY_ENDPOINT" = https://localhost:17670 ]
case "$2" in
  create)
    [ "${#4}" -le 19 ] && [ "$3" = --name ] || exit 1
    echo "$4" > "$HOME/name"
    [ "$5" = --from ] && [ "$6" = docker.io/library/debian:trixie-slim ] || exit 1
    [ "$7" = --no-auto-providers ] && [ "$8" = --policy ] && [ "$9" = "$PWD/policies/collector.yaml" ] || exit 1
    case "$CASE" in
      vm) echo 'private-marker: mke2fs or mkfs.ext4 not found' >&2; exit 1 ;;
      timeout) exit 124 ;;
    esac ;;
  exec) [ "$4" = "$(cat "$HOME/name")" ] && [ "$6" = /bin/true ] && [ "$CASE" != exec ] ;;
  delete) [ "$3" = "$(cat "$HOME/name")" ] && [ "$CASE" != delete ] ;;
  *) exit 1 ;;
esac"#,
    );
    let calls = home.join("calls");
    for (case, expected, hint) in [
        ("offline", "", "OPENSHELL_COMPUTE_DRIVER=vm"),
        ("disconnected", "", "local HTTPS"),
        ("remote", "", "local HTTPS"),
        ("vm", "create delete", "brew install e2fsprogs"),
        ("timeout", "create delete", "compute driver"),
        ("exec", "create exec delete", "could not run a command"),
        ("delete", "create exec delete", "Check cleanup"),
        ("ok", "create exec delete", "collector sandbox ready"),
    ] {
        fs::write(&calls, "").unwrap();
        let out = Command::new("./install.sh")
            .arg("--check")
            .env_clear()
            .env("HOME", home)
            .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
            .env("CASE", case)
            .env("OPENSHELL_GATEWAY_INSECURE", "1")
            .output()
            .unwrap();
        assert_eq!(out.status.success(), case == "ok", "{case}: {out:?}");
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            msg.contains(hint)
                && !msg.contains("private-marker")
                && msg.contains("e2fsprogs") == (case == "vm"),
            "{case}: {msg}"
        );
        assert_eq!(
            fs::read_to_string(&calls)
                .unwrap()
                .lines()
                .collect::<Vec<_>>()
                .join(" "),
            expected,
            "{case}"
        );
    }
}
