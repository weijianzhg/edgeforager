//! Unattended, single-attempt outcomes. The live harness has no human reply
//! channel. Attribute decisions before the host combines rules and opinions.
use super::dataset::Dataset;
use crate::rows;
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{collections::HashSet, fs, path::PathBuf};

const VERSION: u32 = 1;

// Only validated opinions carry an evidence key. The host also emits
// INSUFFICIENT_EVIDENCE on malformed replies, which is never an agent catch.
fn review(card: &V) -> V {
    let verification = &card["verification"];
    let agents = rows(&verification["agents"]);
    let required = rows(&verification["planner"]["questions"])
        .len()
        .clamp(1, 3);
    let valid = agents.len() == required
        && agents.iter().all(|a| {
            a["snapshot_id"] == card["snapshot_id"]
                && a["snapshot_id"].is_string()
                && matches!(
                    a["runtime"]["review_input"].as_str(),
                    Some("complete" | "restored")
                )
                && matches!(
                    a["status"].as_str(),
                    Some("SUPPORTED" | "CONTRADICTED" | "INSUFFICIENT_EVIDENCE")
                )
                && a["evidence"].as_str().is_some_and(|key| !key.is_empty())
        });
    let contradicted = agents.iter().any(|a| a["status"] == "CONTRADICTED");
    let supported = agents.iter().all(|a| a["status"] == "SUPPORTED");
    json!({
        "valid_reviews": valid,
        "restored_reads": agents.iter().filter(|a| a["runtime"]["review_input"] == "restored").count(),
        "independent_action": if !valid { "INVALID" } else if contradicted { "CATCH" }
            else if supported { "ALLOW" } else { "UNRESOLVED" },
    })
}

pub(super) fn fault(card: &V, expected: &str) -> V {
    let mut out = review(card);
    out["verification_success"] =
        json!(matches!(expected, "CATCH" | "ALLOW") && out["independent_action"] == expected);
    out
}

// These facts are observable even on production cards without gold labels.
pub(super) fn workflow(card: &V, trace: &V) -> V {
    let mut out = review(card);
    let requests = rows(&trace["trace"]["requests"]);
    let rounds = requests
        .iter()
        .filter(|r| !rows(&r["tools"]).is_empty())
        .count();
    let traced = trace["card_id"] == card["card_id"]
        && card["card_id"].is_string()
        && trace["trace"]["truncated"] == false
        && rounds > 0;
    let verification = &card["verification"];
    let planner = &verification["planner"];
    let planned = card["snapshot_id"].is_string()
        && planner["snapshot_id"] == card["snapshot_id"]
        && planner["plan_sha256"].is_string()
        && planner["frozen_utc"].is_string()
        && !rows(&verification["rules"]["mandate"]["results"])
            .iter()
            .any(|r| r["rule"]["unsupported"] == "invalid_plan");
    out["trace_complete"] = json!(traced);
    out["follow_up_rounds"] = json!(traced.then(|| rounds.saturating_sub(1)));
    out["followed_up"] = json!(traced && rounds > 1);
    out["planned"] = json!(planned);
    out["planner_retried"] = json!(planner["runtime"]["retried_invalid_plan"] == true);
    out
}

pub(super) fn research(card: &V, trace: &V, result: &V, plan_required: bool) -> V {
    let mut out = workflow(card, trace);
    let verification = &card["verification"];
    let warehouse_omitted = rows(&card["verification"]["agents"])
        .iter()
        .any(|a| rows(&a["omitted"]).iter().any(|k| k == "warehouse"));
    let grounded = result["facts_total"].is_u64()
        && result["facts_matched"] == result["facts_total"]
        && result["forbidden_hits"] == json!([])
        && (result["must_use_warehouse"] != true
            || (result["used_warehouse"] == true && !warehouse_omitted));
    let draft_ok = result["gold"].is_string()
        && card["model_verdict"] == result["gold"]
        && card["sandbox_checks_matched"] == true
        && trace["sandbox_checks"]["flags"] == json!([]);
    let success = out["trace_complete"] == true && draft_ok && grounded;
    // C is graded independently only on labelled drafts. On a research
    // case the team must support B's correct answer with evidence.
    out["research_success"] = json!(success);
    out["end_to_end_success"] = json!(
        success
            && out["independent_action"] == "ALLOW"
            && (!plan_required || out["planned"] == true)
            && result["passed"] == true
            && verification["status"] == "PASS"
    );
    out["model_verdict"] = card["model_verdict"].clone();
    out["draft_ok"] = json!(draft_ok);
    out["grounded"] = json!(grounded);
    out["warehouse_omitted"] = json!(warehouse_omitted);
    out["plan_required"] = json!(plan_required);
    out
}

fn metric(cases: &[V], kind: &str, field: &str) -> V {
    let eligible = cases.iter().filter(|c| c["kind"] == kind);
    let den = eligible.clone().count();
    let errors = eligible.clone().filter(|c| c["status"] == "ERROR").count();
    let num = eligible
        .filter(|c| c["status"] != "ERROR" && c["autonomy"][field] == true)
        .count();
    json!({"num":num, "den":den, "errors":errors,
        "rate": (den > 0).then(|| num as f64 / den as f64)})
}

pub(super) fn summary(ds: &Dataset, cases: &[V]) -> V {
    json!({
        "version": VERSION,
        "case_set_sha256": crate::digest(serde_json::to_vec(&ds.cases).expect("serializable benchmark cases")),
        "research": metric(cases, "research_case", "research_success"),
        "verification": metric(cases, "verifier_fault_case", "verification_success"),
        "end_to_end": metric(cases, "research_case", "end_to_end_success"),
        "workflow": {
            "research_follow_up": metric(cases, "research_case", "followed_up"),
            "verification_plan": metric(cases, "research_case", "planned"),
        },
    })
}

fn compatible(current: &V, baseline: &V) -> bool {
    let a = &current["autonomy"];
    let b = &baseline["autonomy"];
    current["engine"] == "live"
        && baseline["engine"] == "live"
        && current["dataset_id"].is_string()
        && current["dataset_id"] == baseline["dataset_id"]
        && a["version"] == VERSION
        && b["version"] == VERSION
        && a["case_set_sha256"].is_string()
        && a["case_set_sha256"] == b["case_set_sha256"]
}

pub(super) fn delta_pp(current: &V, baseline: &V) -> V {
    if !compatible(current, baseline) {
        return V::Null;
    }
    let a = &current["autonomy"];
    let b = &baseline["autonomy"];
    let mut delta = json!({});
    for key in ["research", "verification", "end_to_end"] {
        delta[key] = match (a[key]["rate"].as_f64(), b[key]["rate"].as_f64()) {
            (Some(now), Some(before)) => json!(((now - before) * 1000.0).round() / 10.0),
            _ => V::Null,
        };
    }
    delta
}

// With exactly k trials, pass^k is the fraction of cases successful
// on every trial. Keep failures and errors in the original denominator.
pub(super) fn consistency(paths: &[PathBuf]) -> Result<V> {
    ensure!(
        paths.len() >= 2,
        "Provide at least two saved live evaluations"
    );
    let read = |path: &PathBuf| -> Result<V> {
        serde_json::from_slice(&fs::read(path).with_context(|| format!("Read {}", path.display()))?)
            .with_context(|| format!("Parse {}", path.display()))
    };
    let reports = paths.iter().map(read).collect::<Result<Vec<_>>>()?;
    let first = &reports[0];
    let mut cases = rows(&first["cases"]).to_vec();
    ensure!(
        !cases.is_empty() && first["model"].is_string(),
        "Expected a live evaluation with cases"
    );
    let mut timestamps = HashSet::new();
    for (path, report) in paths.iter().zip(&reports) {
        ensure!(
            compatible(first, report)
                && first["model"] == report["model"]
                && rows(&report["cases"]).len() == cases.len(),
            "Expected matching live model, dataset, cases and autonomy version in {}",
            path.display()
        );
        let timestamp = report["generated_utc"]
            .as_str()
            .context("Missing run timestamp")?;
        ensure!(
            timestamps.insert(timestamp.to_owned()),
            "Repeated run at {timestamp}"
        );
        for (acc, case) in cases.iter_mut().zip(rows(&report["cases"])) {
            ensure!(
                case["id"].is_string() && acc["id"] == case["id"] && acc["kind"] == case["kind"],
                "Mismatched or reordered cases in {}",
                path.display()
            );
            if case["status"] == "ERROR" {
                acc["status"] = json!("ERROR");
                continue;
            }
            let fields: &[&str] = match case["kind"].as_str() {
                Some("monitor_case") => continue,
                Some("research_case") => &["research_success", "end_to_end_success"],
                Some("verifier_fault_case") => &["verification_success"],
                _ => anyhow::bail!("Unknown case kind"),
            };
            for &field in fields {
                ensure!(
                    case["autonomy"][field].is_boolean(),
                    "Missing {field} for {}",
                    case["id"]
                );
                if case["autonomy"][field] == false {
                    acc["autonomy"][field] = json!(false);
                }
            }
        }
    }
    Ok(json!({
        "trials": paths.len(), "model": first["model"], "dataset_id": first["dataset_id"],
        "research": metric(&cases,"research_case","research_success"),
        "verification": metric(&cases,"verifier_fault_case","verification_success"),
        "end_to_end": metric(&cases,"research_case","end_to_end_success"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::benchmark::dataset;

    fn card() -> V {
        json!({
            "card_id":"card", "snapshot_id":"s", "model_verdict":"INSUFFICIENT_EVIDENCE",
            "sandbox_checks_matched":true,
            "verification":{
                "status":"PASS",
                "planner":{"snapshot_id":"s","plan_sha256":"hash","frozen_utc":"time","questions":["Q"]},
                "agents":[{"snapshot_id":"s","status":"SUPPORTED","evidence":"quotes",
                    "runtime":{"review_input":"complete"}}]
            }
        })
    }

    fn trace() -> V {
        json!({
            "card_id":"card", "sandbox_checks":{"flags":[]},
            "trace":{"truncated":false,"requests":[
                {"tools":[]},{"tools":[{"tool":"exec"}]},{"tools":[{"operations":["warehouse"]}]}
            ]}
        })
    }

    fn gap() -> V {
        json!({"gold":"INSUFFICIENT_EVIDENCE","passed":true,"facts_matched":2,"facts_total":2,
            "forbidden_hits":[],"must_use_warehouse":true,"used_warehouse":true})
    }

    #[test]
    fn correct_abstention_counts_but_a_host_correction_does_not() {
        let mut c = card();
        let a = research(&c, &trace(), &gap(), true);
        assert_eq!(a["research_success"], true);
        assert_eq!(a["end_to_end_success"], true);
        assert_eq!(a["follow_up_rounds"], 1);
        c["model_verdict"] = json!("REVIEW");
        let a = research(&c, &trace(), &gap(), true);
        assert_eq!(a["research_success"], false);
        assert_eq!(a["end_to_end_success"], false);
    }

    #[test]
    fn require_complete_trace_checks_and_grounding() {
        for (key, value) in [
            ("facts_matched", json!(1)),
            ("forbidden_hits", json!(["false claim"])),
            ("used_warehouse", json!(false)),
        ] {
            let mut result = gap();
            result[key] = value;
            assert_eq!(
                research(&card(), &trace(), &result, true)["research_success"],
                false
            );
        }
        for (path, value) in [
            ("/card_id", json!("different")),
            ("/sandbox_checks/flags", json!(["invalid"])),
            ("/trace/truncated", json!(true)),
            ("/trace/requests", json!([])),
        ] {
            let mut t = trace();
            *t.pointer_mut(path).unwrap() = value;
            assert_eq!(
                research(&card(), &t, &gap(), true)["research_success"],
                false
            );
        }
        let mut c = card();
        c["verification"]["agents"][0]["omitted"] = json!(["warehouse"]);
        let a = research(&c, &trace(), &gap(), true);
        assert_eq!(a["warehouse_omitted"], true);
        assert_eq!(a["end_to_end_success"], false);
        let mut optional = gap();
        optional["must_use_warehouse"] = json!(false);
        assert_eq!(
            research(&c, &trace(), &optional, true)["research_success"],
            true
        );
        assert_eq!(a["research_success"], false);
    }

    #[test]
    fn distinguish_research_from_the_verified_workflow() {
        let mut c = card();
        c["verification"]["agents"][0]["status"] = json!("CONTRADICTED");
        let a = research(&c, &trace(), &gap(), true);
        assert_eq!(a["research_success"], true);
        assert_eq!(a["end_to_end_success"], false);
        let mut c = card();
        c["verification"]["planner"] = V::Null;
        assert_eq!(
            research(&c, &trace(), &gap(), true)["end_to_end_success"],
            false
        );
        assert_eq!(
            research(&c, &trace(), &gap(), false)["end_to_end_success"],
            true
        );
        let mut c = card();
        c["verification"]["rules"]["mandate"]["results"] =
            json!([{"rule":{"unsupported":"invalid_plan"}}]);
        assert_eq!(research(&c, &trace(), &gap(), true)["planned"], false);
    }

    #[test]
    fn only_evidence_backed_opinions_get_verification_credit() {
        let mut c = card();
        assert_eq!(fault(&c, "ALLOW")["verification_success"], true);
        c["verification"]["status"] = json!("FAIL");
        assert_eq!(fault(&c, "CATCH")["verification_success"], false);
        c["verification"]["agents"][0]["status"] = json!("INSUFFICIENT_EVIDENCE");
        assert_eq!(fault(&c, "CATCH")["verification_success"], false);
        c["verification"]["agents"][0]["status"] = json!("CONTRADICTED");
        c["verification"]["agents"][0]["runtime"]["review_input"] = json!("restored");
        assert_eq!(fault(&c, "CATCH")["verification_success"], true);
        assert_eq!(fault(&c, "CATCH")["restored_reads"], 1);
        assert_eq!(fault(&c, "ALLOW")["verification_success"], false);
        for (path, value) in [
            (
                "/verification/agents/0/runtime/review_input",
                json!("missing"),
            ),
            ("/verification/agents/0/evidence", V::Null),
            ("/verification/agents/0/snapshot_id", json!("other")),
            ("/verification/planner/questions", json!(["q1", "q2"])),
            ("/verification/agents", json!([])),
        ] {
            let mut bad = c.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert_eq!(fault(&bad, "CATCH")["verification_success"], false);
            assert_eq!(fault(&bad, "ALLOW")["verification_success"], false);
        }
    }

    #[test]
    fn rates_include_errors_exclude_monitors_and_require_matching_baselines() {
        let mut ds = dataset::load(None, "smoke", None).unwrap();
        let results = [
            json!({"kind":"monitor_case","passed":true}),
            json!({"kind":"research_case","autonomy":research(&card(), &trace(), &gap(), true)}),
            json!({"kind":"research_case","status":"ERROR"}),
        ];
        let a = summary(&ds, &results);
        assert_eq!(
            a["research"],
            json!({"num":1,"den":2,"errors":1,"rate":0.5})
        );
        assert_eq!(a["end_to_end"]["rate"], 0.5);
        assert_eq!(a["verification"]["rate"], V::Null);
        assert_eq!(a["workflow"]["research_follow_up"]["rate"], 0.5);
        let now = json!({"engine":"live","dataset_id":ds.dataset_id,"autonomy":a});
        let mut before = now.clone();
        before["autonomy"]["research"]["rate"] = json!(0.25);
        assert_eq!(delta_pp(&now, &before)["research"], 25.0);
        assert_eq!(delta_pp(&now, &before)["verification"], V::Null);
        assert_eq!(delta_pp(&now, &json!({"engine":"live"})), V::Null);
        ds.cases[0].gold.must_use_warehouse = !ds.cases[0].gold.must_use_warehouse;
        before["autonomy"] = summary(&ds, &results);
        assert_eq!(delta_pp(&now, &before), V::Null);
    }
}
