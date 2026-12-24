//! Check the timing totals, paired counts and medians in the published model study.
use serde_json::Value;

#[test]
fn published_model_comparison() {
    let report: Value = serde_json::from_str(include_str!(
        "../docs/reports/2026-12-21-muse-vs-inkling.json"
    ))
    .unwrap();
    let models = report["models"].as_object().unwrap();
    let studies = report["studies"].as_object().unwrap();
    assert!(!models.is_empty() && !studies.is_empty());
    for (model, spec) in models {
        let mut times = vec![];
        for study in studies.values() {
            let run = &study["runs"][model];
            let total: i64 = ["analyst_request_ms", "review_request_ms"]
                .iter()
                .flat_map(|phase| run[phase].as_array().unwrap())
                .map(|n| n.as_i64().unwrap())
                .sum();
            assert_eq!(run["total_ms"], total);
            times.push(total);
            for phase in ["discovery", "holdout"] {
                let n = |k: &str| study[phase][k].as_i64().unwrap();
                assert_eq!(n("dates"), n("observed") + n("missing") + n("ties"));
                assert_eq!(
                    n("signal_correct") - n("momentum_correct"),
                    n("signal_alone_correct") - n("momentum_alone_correct")
                );
            }
        }
        times.sort_unstable();
        let median = (times[times.len() / 2] + times[(times.len() - 1) / 2]) as f64 / 2.;
        assert_eq!(spec["median_ms"].as_f64(), Some(median));
        println!("{model} {} seconds", median / 1000.);
    }
}
