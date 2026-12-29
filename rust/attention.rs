//! Optional private attention review across scheduled mandates. Neither the
//! prompt nor the local endpoint is part of the public collection plan.
use crate::{rows, strval};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{Seek, Write},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub(crate) fn changes(before: &Value, scan: &Value) -> Result<Value> {
    run(&json!({"before":before,"scan":scan}), false)
}

fn run(request: &Value, review: bool) -> Result<Value> {
    let mut input = tempfile::tempfile()?;
    serde_json::to_writer(&mut input, request)?;
    input.flush()?;
    input.rewind()?;
    let mut output = tempfile::tempfile()?;
    // Only the watcher can enable local review. Keep the destination and
    // model separate from the JSON exchanged with the worker.
    let mut node = Command::new("node");
    node.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default());
    if review {
        let model =
            std::env::var("EDGEFORAGER_REVIEW_MODEL").context("Missing local review model")?;
        node.env("EDGEFORAGER_REVIEW_MODEL", model);
        if let Some(url) = std::env::var_os("EDGEFORAGER_REVIEW_URL") {
            node.env("EDGEFORAGER_REVIEW_URL", url);
        }
    }
    let mut child = node
        .args([
            "--input-type=commonjs",
            "--eval",
            include_str!("decisions/market-notes.cjs"),
        ])
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let timeout = Duration::from_secs(if review { 100 } else { 10 });
    let Some(status) = child.wait_timeout(timeout)? else {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("Review timeout");
    };
    ensure!(status.success(), "Local review failed");
    output.rewind()?;
    Ok(serde_json::from_reader(output)?)
}

pub(crate) fn configured() -> bool {
    std::env::var_os("EDGEFORAGER_REVIEW_MODEL").is_some()
}

pub(crate) fn assess(mandate: &str, mut request: Value) -> Result<Value> {
    ensure!(
        !mandate.trim().is_empty() && mandate.len() <= 4096,
        "Invalid review instructions"
    );
    request["mandate"] = json!(mandate);
    run(&request, true)
}

// The general adapter names evidence with host-owned keys. It never reads
// portfolio balances, recipient settings, analyst prose or model credentials.
pub(crate) fn review_rows(mandate: &str, evidence: Value) -> Value {
    let request = json!({"evidence":{"asOfUTC":chrono::Utc::now().to_rfc3339(),"rows":evidence}});
    match assess(mandate, request) {
        Ok(result) => result,
        Err(_) => json!({"unavailable":true}),
    }
}

pub(crate) fn providers(bundle: &Value) -> Value {
    let mut evidence = json!({});
    for (key, plugin) in bundle["supplement"].as_object().into_iter().flatten() {
        let data = &plugin["data"];
        if key.starts_with("plugin_") && data["untrusted"] == true && !data["value"].is_null() {
            evidence[key] = json!({"source":plugin["source"],"reading":data["value"],"truncated":data["truncated"]});
        }
    }
    evidence
}

pub(crate) fn research(mandate: &str, card: &Value, bundle: &Value) -> Value {
    let mut evidence = providers(bundle);
    let top = &card["alpha_metrics"]["ranked_universe"][0];
    let mut finding = json!({});
    for key in ["symbol", "price", "change_pct", "venue", "observed_ts"] {
        if !top[key].is_null() {
            finding[key] = top[key].clone();
        }
    }
    let n = &card["authoritative_numbers"];
    if n["mode"] == "base-dex" {
        for key in ["net_usdc", "net_bps", "route"] {
            if !n[key].is_null() {
                finding[key] = n[key].clone();
            }
        }
    }
    if finding.as_object().is_some_and(|v| !v.is_empty()) {
        evidence["finding"] = finding;
    }
    review_rows(mandate, evidence)
}

pub(crate) fn selected(result: &Value, subject: &str) -> bool {
    rows(&result["alert"])
        .iter()
        .any(|g| rows(g).iter().any(|f| f["subject"] == subject))
}

// Keep private values out of the append-only run ledger. Evidence references
// identify the selected source and field in the original local snapshot.
pub(crate) fn summary(review: &Value) -> Value {
    if review["unavailable"] == true {
        return json!({"unavailable":true});
    }
    let refs = |key: &str| {
        rows(&review[key])
            .iter()
            .map(|g| {
                rows(g)
                    .iter()
                    .map(|f| format!("{}.{}", strval(&f["subject"]), strval(&f["field"])))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    json!({"alert":refs("alert"),"watch":refs("watch"),"rejected":review["rejected"],"invalid":review["invalid"],"reviewed":review["reviewed"]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_provider_values_never_enter_the_audit_summary() {
        let bundle = json!({"portfolio":42,"supplement":{
            "plugin_weather":{"source":"rain","data":{"untrusted":true,"value":"private reading","truncated":false}},
            "profile":{"data":{"untrusted":true,"value":"private profile"}}}});
        let evidence = providers(&bundle);
        assert_eq!(evidence.as_object().unwrap().len(), 1);
        let result = json!({"alert":[[{"subject":"plugin_weather","field":"reading","value":evidence["plugin_weather"]["reading"]}]],
            "watch":[[{"subject":"finding","field":"price","value":42}]]});
        assert!(selected(&result, "plugin_weather"));
        assert!(!selected(&result, "finding"));
        assert!(!selected(&json!({"unavailable":true}), "finding"));
        let audit = summary(&result);
        assert_eq!(audit["alert"], json!([["plugin_weather.reading"]]));
        assert!(!audit.to_string().contains("private"));
    }
}
