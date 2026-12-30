//! Private, bounded observations at the broker. Never copy system prompts,
//! reasoning fields, provider envelopes or arbitrary scan tool output into logs.
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Trace {
    // Transient query arguments for the host. Never include them in finish().
    pub(super) warehouse: Vec<Vec<String>>,
    requests: Vec<V>,
    seen: HashSet<String>,
    bytes: usize,
    truncated: bool,
}

fn text(v: &V) -> String {
    if let Some(s) = v.as_str() {
        return s.into();
    }
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn describe(call: &V, study: bool, warehouse: &mut Vec<Vec<String>>) -> V {
    let f = &call["function"];
    let name = f["name"]
        .as_str()
        .filter(|n| TOOLS.contains(n))
        .unwrap_or("unknown");
    let raw = f["arguments"].as_str().unwrap_or("");
    let args = serde_json::from_str::<V>(raw).unwrap_or_default();
    let command = args["command"].as_str().unwrap_or("").trim();
    let mut item = json!({"tool":name,"arguments_sha256":crate::digest(raw)});
    if let Some(path) = args["path"].as_str()
        && let Some(file) = Path::new(path).file_name().and_then(|f| f.to_str())
        && [
            "snapshot.json",
            "history.json",
            "alpha_metrics.json",
            "triage.json",
            "private_mandate.json",
            "portfolio_fit.json",
            "memory.json",
            "private_oms.json",
            "edge_rules.json",
            "lessons.json",
            "MEMORY.md",
        ]
        .contains(&file)
    {
        item["file"] = json!(file);
    }
    if let Some(question) = command.strip_prefix("/sandbox/agent agent-worker ask ") {
        // A shell command can append arbitrary reads to a helper invocation.
        // Neither the question nor the result is safe to copy from a scan.
        item["helper"] = json!(true);
        if study {
            item["question"] = json!(question.chars().take(2048).collect::<String>());
            item["question_clipped"] = json!(question.chars().count() > 2048);
        }
    } else if let Some(ops) = command.strip_prefix("/sandbox/agent agent-worker tools ") {
        // Capture direct warehouse calls only. Never forward B's tool output,
        // invoke a shell or let it supply a database path.
        if !study && name == "exec" && ops.split_whitespace().next() == Some("warehouse") {
            item["operations"] = json!(["warehouse"]);
            let args = (ops.len() <= 1024
                && !ops.contains([';', '|', '&', '<', '>', '$', '`', '\n', '\r']))
            .then(|| shlex::split(ops))
            .flatten()
            .unwrap_or_default();
            warehouse.push(args);
            return item;
        }
        let allowed = [
            "portfolio_fit",
            "edge_score",
            "market_overview",
            "triage",
            "--limits",
            "read_status",
            "read_social",
            "read_oms",
            "read_edge_rules",
            "recall_lessons",
            "past_failures",
            "history",
            "quant",
            "compare_sizes",
            "--help",
        ];
        let ops = ops
            .split_whitespace()
            .take(24)
            .filter(|op| allowed.contains(op))
            .collect::<Vec<_>>();
        item["operations"] = json!(ops);
    }
    // Studies have a public discovery workspace. Scans also have holdings,
    // mandates and OMS files, so keep only recognized operation names there.
    if study {
        item["arguments"] = json!(raw.chars().take(2048).collect::<String>());
        item["arguments_clipped"] = json!(raw.chars().count() > 2048);
    }
    item
}

// Only scalar evidence from a recognized check can be displayed inline.
// Even a valid JSON result can contain private fields or untrusted text.
fn check_result(result: &str) -> Option<V> {
    // OpenClaw may prepend shell diagnostics to the single-line JSON.
    let data = serde_json::from_str::<V>(result.lines().next_back()?).ok()?;
    let v = data.get("--limits").unwrap_or(&data);
    let allowed = v["edgeforager_review_allowed"].as_bool()?;
    Some(
        json!({"review_allowed":allowed,"fits_portfolio":v["fits_portfolio"].as_bool(),
        "expected_edge_bps":v["expected_edge_bps"].as_f64(),"block":v["block"].as_u64()}),
    )
}

impl Trace {
    // Each OpenAI-compatible request repeats history. Record tool exchanges
    // once, when the result first reaches the model, scoped to its session.
    pub fn observe(&mut self, chat: &V, session: &str, study: bool) {
        let Some(messages) = chat["messages"].as_array() else {
            return;
        };
        let mut calls = HashMap::new();
        let mut tools = vec![];
        for msg in messages {
            if self.truncated {
                break;
            }
            if msg["role"] == "assistant" {
                for call in msg["tool_calls"].as_array().into_iter().flatten() {
                    if let Some(id) = call["id"].as_str() {
                        calls.insert(id, call);
                    }
                }
            }
            if msg["role"] != "tool" {
                continue;
            }
            let id = msg["tool_call_id"].as_str().unwrap_or("");
            let key = crate::digest(format!("{session}/{id}/{}", msg["content"]));
            if !self.seen.insert(key) {
                continue;
            }
            let call = calls.get(id).copied();
            let mut item = describe(call.unwrap_or(&V::Null), study, &mut self.warehouse);
            let result = text(&msg["content"]);
            item["call_id"] = json!(id.chars().take(96).collect::<String>());
            item["bytes"] = json!(result.len());
            item["result_sha256"] = json!(crate::digest(&result));
            if !study && let Some(limits) = check_result(&result) {
                item["limits"] = limits;
            }
            if study {
                item["result"] = json!(result.chars().take(4096).collect::<String>());
                item["result_clipped"] = json!(result.chars().count() > 4096);
            }
            let size = item.to_string().len();
            if self.bytes + size > 64 * 1024 {
                self.truncated = true;
                break;
            }
            self.bytes += size;
            tools.push(item);
        }
        self.requests
            .push(json!({"at":chrono::Utc::now().to_rfc3339(),"session":session,"tools":tools}));
    }
    pub fn complete(&mut self, elapsed: Duration) {
        if let Some(row) = self.requests.last_mut() {
            row["latency_ms"] = json!(elapsed.as_millis());
            row["completed_utc"] = json!(chrono::Utc::now().to_rfc3339());
        }
    }
    pub fn finish(self, prompt: &str) -> V {
        json!({"task":prompt,"requests":self.requests,"truncated":self.truncated})
    }
}

#[test]
fn limits_ignore_shell_diagnostics_and_private_fields() {
    let v = check_result("warning\n{\"--limits\":{\"edgeforager_review_allowed\":false},\"portfolio\":\"private\"}\n").unwrap();
    assert_eq!(v["review_allowed"], false);
    assert!(!v.to_string().contains("private"));
}

#[test]
fn deduplicates_history_without_logging_private_inputs() {
    let mut trace = Trace::default();
    let req = json!({"messages":[{"role":"system","content":"SECRET"},
        {"role":"assistant","reasoning_content":"SECRET","tool_calls":[{"id":"abc","function":{"name":"exec","arguments":r#"{"command":"/sandbox/agent agent-worker tools portfolio_fit --limits"}"#}}]},
        {"role":"tool","tool_call_id":"abc","content":[{"text":"SECRET holdings","type":"text"}]}]});
    trace.observe(&req, "a", false);
    trace.observe(&req, "a", false);
    trace.observe(&req, "b", false);
    let data = trace.finish("test");
    assert!(!data.to_string().contains("SECRET"));
    assert_eq!(
        data["requests"][0]["tools"][0]["operations"],
        json!(["portfolio_fit", "--limits"])
    );
    assert_eq!(data["requests"][1]["tools"], json!([]));
    assert_eq!(data["requests"][2]["tools"][0]["bytes"], 15);
}

#[test]
fn scan_helper_cannot_expose_shell_input_or_output() {
    let req = json!({"messages":[
        {"role":"assistant","tool_calls":[{"id":"ask","function":{"name":"exec","arguments":r#"{"command":"/sandbox/agent agent-worker ask SECRET; cat /sandbox/inputs/private_mandate.json"}"#}}]},
        {"role":"tool","tool_call_id":"ask","content":"SECRET mandate"}]});
    let mut trace = Trace::default();
    trace.observe(&req, "lead", false);
    let data = trace.finish("test");
    assert_eq!(data["requests"][0]["tools"][0]["helper"], true);
    assert!(!data.to_string().contains("SECRET"));
}

#[test]
fn oversized_excerpts_stop_before_the_budget_and_keep_request_times() {
    let mut trace = Trace::default();
    for i in 0..10 {
        let req = json!({"messages":[{"role":"tool","tool_call_id":i.to_string(),"content":"🦀".repeat(4096)}]});
        trace.observe(&req, "study", true);
    }
    let data = trace.finish("test");
    assert_eq!(data["truncated"], true);
    assert_eq!(data["requests"].as_array().unwrap().len(), 10);
    assert_eq!(data["requests"][2]["tools"][0]["bytes"], 16384);
    assert_eq!(data["requests"][3]["tools"], json!([]));
}

#[test]
fn local_history_arguments_and_hits_are_private() {
    let mut trace = Trace::default();
    trace.observe(&json!({"messages":[
       {"role":"assistant","tool_calls":[{"id":"history","function":{"name":"exec","arguments":r#"{"command":"/sandbox/agent agent-worker tools history news SECRET"}"#}}]},
       {"role":"tool","tool_call_id":"history","content":"SECRET report"}
    ]}),"lead",false);
    let data = trace.finish("scan");
    assert_eq!(
        data["requests"][0]["tools"][0]["operations"],
        json!(["history"])
    );
    assert!(!data.to_string().contains("SECRET"));
}

#[test]
fn warehouse_replay_uses_the_frozen_slice_and_never_logs_search_arguments() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source.sqlite3");
    let slice = dir.path().join("slice.sqlite3");
    let db = crate::warehouse::open(&source)?;
    db.execute_batch(
        "INSERT INTO instruments VALUES ('ticker:X','stocks','ticker','X','{}',100);
        INSERT INTO observations(instrument_id,event_ts,seen_ts,snapshot_id,mid) VALUES
        ('ticker:X',110,120,'old',14), ('ticker:X',115,140,'delayed',99);",
    )?;
    crate::warehouse::slice::materialize_slice(&db, &slice, 130, Some(100), None)?;
    let mut trace = Trace::default();
    let request = |id: &str, cmd: &str| {
        json!({"messages":[
            {"role":"assistant","tool_calls":[{"id":id,"function":{"name":"exec","arguments":json!({"command":format!("/sandbox/agent agent-worker tools warehouse {cmd}")}).to_string()}}]},
            {"role":"tool","tool_call_id":id,"content":"SECRET claimed price 999"}
        ]})
    };
    let series = request("s", "series --instrument ticker:X --before 999");
    trace.observe(&series, "lead", false);
    trace.observe(&series, "lead", false);
    trace.observe(&request("f", "search 'SECRET search'"), "lead", false);
    let queries = std::mem::take(&mut trace.warehouse);
    assert_eq!(queries.len(), 2);
    assert_eq!(queries[1][2], "SECRET search");
    let log = trace.finish("test");
    assert_eq!(
        log["requests"][0]["tools"][0]["operations"],
        json!(["warehouse"])
    );
    assert!(!log.to_string().contains("SECRET"));
    let replay = crate::warehouse::query::replay;
    let evidence = replay(&slice, &queries)?;
    let prices = &evidence["readings"][0]["result"];
    assert_eq!(prices["before"], 130);
    assert_eq!(prices["count"], 1);
    assert_eq!(prices["rows"][0]["mid"], 14.0);
    assert!(replay(&source, &queries).is_err());
    for cmd in [
        "coverage; cat private",
        "import file.csv",
        "social-velocity --list-tag t --as-of 120 --baseline-days 999999",
    ] {
        let mut bad = Trace::default();
        bad.observe(&request("bad", cmd), "lead", false);
        assert!(replay(&slice, &bad.warehouse).is_err());
    }
    Ok(())
}
