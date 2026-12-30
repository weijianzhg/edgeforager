//! Mandate-guided Market Insights review using the profile's configured chat model.
//! The embedded Node worker is strictly offline: Rust owns all model traffic.
use crate::{analyst::Analyst, rows, strval};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{Seek, Write},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

fn run(request: &Value) -> Result<Value> {
    let mut input = tempfile::tempfile()?;
    serde_json::to_writer(&mut input, request)?;
    input.flush()?;
    input.rewind()?;
    let mut output = tempfile::tempfile()?;
    let mut cmd = Command::new("node");
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default());
    if let Some(home) = std::env::var_os("HOME") {
        cmd.env("HOME", home);
    }
    let mut child = cmd
        .args([
            "--input-type=commonjs",
            "--eval",
            include_str!("decisions/market-notes.cjs"),
        ])
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let Some(status) = child.wait_timeout(Duration::from_secs(10))? else {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("Review worker timeout");
    };
    ensure!(status.success(), "Review worker failed");
    output.rewind()?;
    Ok(serde_json::from_reader(output)?)
}

pub(crate) fn plan_communication(
    analyst: &Analyst,
    mandate: &str,
    scan: &Value,
) -> Result<Value> {
    ensure!(
        !mandate.trim().is_empty() && mandate.len() <= 4096,
        "Invalid review instructions"
    );
    let prepared = run(&json!({"mode":"plan","scan":scan}))?;
    let prompt = prepared["prompt"]
        .as_str()
        .context("Missing communication plan prompt")?;
    let draft = analyst.review_json(
        prompt,
        &json!({"mandate":mandate,"context":prepared["context"]}),
    )?;
    run(&json!({"mode":"parse_plan","draft":draft}))
}

pub(crate) fn review_market(
    analyst: &Analyst,
    mandate: &str,
    communication_plan: Option<&Value>,
    before: Option<&Value>,
    scan: &Value,
    history: &[Value],
) -> Result<Value> {
    ensure!(
        !mandate.trim().is_empty() && mandate.len() <= 4096,
        "Invalid review instructions"
    );
    let prepared = run(&json!({"mode":"prepare","before":before,"scan":scan,"history":history}))?;
    let prompt = prepared["prompt"]
        .as_str()
        .context("Missing review prompt")?;
    let review_prompt = prepared["reviewPrompt"]
        .as_str()
        .context("Missing alert reviewer prompt")?;
    let mut responses = serde_json::Map::new();
    for item in rows(&prepared["pending"]) {
        let t = item["t"].as_i64().context("Missing close index")?;
        let mut payload = json!({"mandate":mandate,"evidence":item["evidence"]});
        if let Some(plan) = communication_plan.filter(|v| v.is_object()) {
            payload["communication_plan"] = plan.clone();
        }
        if !rows(&item["recent_alerts"]).is_empty() {
            payload["recent_alerts"] = item["recent_alerts"].clone();
        }
        let mut draft = analyst.review_json(prompt, &payload)?;
        if !rows(&draft["alert"]).is_empty() {
            let mut review_payload = json!({
                "mandate": mandate,
                "evidence": item["evidence"],
                "drafted_alerts": draft["alert"],
            });
            if let Some(plan) = communication_plan.filter(|v| v.is_object()) {
                review_payload["communication_plan"] = plan.clone();
            }
            let checked = analyst.review_json(review_prompt, &review_payload)?;
            ensure!(checked["alert"].is_array(), "Invalid alert review output");
            draft["alert"] = checked["alert"].clone();
        }
        responses.insert(t.to_string(), draft);
    }
    run(&json!({
        "mode":"apply",
        "before":before,
        "scan":scan,
        "history":history,
        "responses":Value::Object(responses)
    }))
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
    json!({"alert":refs("alert"),"watch":refs("watch"),"invalid":review["invalid"],"reviewed":review["reviewed"]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_values_never_enter_the_audit_summary() {
        let result = json!({
            "alert":[[{"subject":"NG","field":"p60","value":-1.09}]],
            "watch":[[{"subject":"BTC","field":"p60","value":-0.86}]],
            "invalid":0,"reviewed":22
        });
        let audit = summary(&result);
        assert_eq!(audit["alert"], json!([["NG.p60"]]));
        assert_eq!(audit["watch"], json!([["BTC.p60"]]));
        assert_eq!(
            summary(&json!({"unavailable":true})),
            json!({"unavailable":true})
        );
    }
}
