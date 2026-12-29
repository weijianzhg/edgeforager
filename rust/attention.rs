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

pub(crate) fn changes(before: &Value, scan: &Value) -> Result<Value> {
    run(&json!({"before":before,"scan":scan}))
}

fn run(request: &Value) -> Result<Value> {
    let mut input = tempfile::tempfile()?;
    serde_json::to_writer(&mut input, request)?;
    input.flush()?;
    input.rewind()?;
    let mut output = tempfile::tempfile()?;
    let mut child = Command::new("node")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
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

pub(crate) fn review_market(
    analyst: &Analyst,
    mandate: &str,
    before: Option<&Value>,
    scan: &Value,
    history: &[Value],
) -> Result<Value> {
    ensure!(
        !mandate.trim().is_empty() && mandate.len() <= 4096,
        "Invalid review instructions"
    );
    let prepared = run(&json!({"mode":"prepare","before":before,"scan":scan}))?;
    let prompt = prepared["prompt"]
        .as_str()
        .context("Missing review prompt")?;
    let mut responses = serde_json::Map::new();
    for item in rows(&prepared["pending"]) {
        let t = item["t"].as_i64().context("Missing close index")?;
        let draft = analyst.review_json(
            prompt,
            &json!({"mandate":mandate,"evidence":item["evidence"]}),
        )?;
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
