#![cfg(analyst_host)]

//! Verify the native guest, OpenClaw and a deterministic loopback model together.
//! Run with cargo test --release --test analyst -- --ignored on an OpenShell host.
mod common;
use serde_json::{Value as V, json};
use std::{fs, path::Path, process::Command, time::Duration};
use tiny_http::{Header, Method, Response, Server};

fn command(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env("EDGEFORAGER_HOME", home)
        .env("EDGEFORAGER_ROOT", env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn local_endpoint_cannot_redefine_builtin_or_route_to_cloud() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("models.local.json");
    let base = json!({"role":"chat","backend":"external-openai","display_name":"synthetic","alias":"offline","base_url":"http://localhost:8000","context_window":32768,"api_key":"must-not-leak"});
    for (key, url, valid) in [
        ("desk", "http://127.0.0.1:8000", true),
        ("bedrock-oss-20b", "http://localhost:8000", false),
        ("desk", "http://localhost:8000@invalid.example", false),
    ] {
        let mut item = base.clone();
        item["base_url"] = json!(url);
        fs::write(&path, json!({(key):item}).to_string()).unwrap();
        let result = command(dir.path(), &["models", "list"]);
        assert_eq!(result.status.success(), valid);
        for stream in [result.stdout, result.stderr] {
            assert!(!String::from_utf8_lossy(&stream).contains("must-not-leak"));
        }
    }
}

#[test]
fn switching_chat_models_preserves_settings_and_requires_hosted_consent() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let cli = |args: &[&str]| {
        // Even a broken route check must not find real credentials or a gateway.
        Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("HOME", home)
            .env("PATH", home)
            .env("EDGEFORAGER_HOME", home)
            .env("EDGEFORAGER_ROOT", env!("CARGO_MANIFEST_DIR"))
            .args(args)
            .output()
            .unwrap()
    };
    let success = |args: &[&str]| {
        let result = cli(args);
        assert!(result.status.success(), "{args:?}: {result:?}");
        result
    };
    let refused = |args: &[&str], reason: &str| {
        let result = cli(args);
        assert!(!result.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
    };
    success(&[
        "setup",
        "--non-interactive",
        "--markets",
        "crypto",
        "--model",
        "inkling-2-mini",
    ]);
    let profile =
        || serde_json::from_slice::<V>(&fs::read(home.join("profile.json")).unwrap()).unwrap();
    let original = profile();
    let collection = fs::read(home.join("collection.json")).unwrap();

    // A one-off hosted override must be checked even with a local default.
    refused(
        &["run", "--asset-class", "crypto", "--model", "bedrock-ergo"],
        "--bedrock-region",
    );
    assert_eq!(profile(), original);
    let weights = home.join("Models/Chat/Inkling-2-Mini/Inkling-2-Mini-NVFP4.gguf");
    fs::create_dir_all(weights.parent().unwrap()).unwrap();
    for id in ["bedrock-ergo", "bedrock-oss-20b", "inkling-2-mini"] {
        if id == "inkling-2-mini" {
            let before = profile();
            refused(&["models", "use", id], "not installed");
            assert_eq!(profile(), before);
            fs::write(&weights, []).unwrap();
            refused(&["models", "use", id], "not installed");
            assert_eq!(profile(), before);
            fs::write(&weights, b"catalog fixture").unwrap();
        }
        success(&["models", "use", id]);
        let mut expected = original.clone();
        expected["active_chat_model"] = json!(id);
        assert_eq!(profile(), expected);
        let shown: V = serde_json::from_slice(&success(&["config", "show"]).stdout).unwrap();
        assert_eq!(shown["model"], id);
        if id.starts_with("bedrock-") {
            refused(&["run", "--asset-class", "crypto"], "--bedrock-region");
            refused(&["watch", "--cycles", "1"], "--bedrock-region");
        }
        for invalid in ["unknown-provider", "nemotron-3.5-decision-8b"] {
            refused(&["models", "use", invalid], "chat model");
        }
        assert_eq!(profile(), expected);
        assert_eq!(fs::read(home.join("collection.json")).unwrap(), collection);
    }
    assert!(!home.join("state/audit/broker_meta.jsonl").exists());
}

#[derive(Copy, Clone, PartialEq)]
enum Case {
    Default,
    Numeric,
    Comparison,
}

fn chat_request(server: &Server) -> (tiny_http::Request, V) {
    let health = server
        .recv_timeout(Duration::from_secs(120))
        .unwrap()
        .expect("missing model health request");
    assert_eq!(health.method(), &Method::Get);
    assert_eq!(health.url(), "/v1/models");
    health
        .respond(Response::from_string(r#"{"data":[{"id":"offline"}]}"#))
        .unwrap();
    let mut req = server
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .expect("missing chat request");
    assert_eq!(req.method(), &Method::Post);
    assert_eq!(req.url(), "/v1/chat/completions");
    assert!(
        req.headers().iter().any(
            |h| h.field.equiv("Authorization") && h.value.as_str() == "Bearer host-only-marker"
        )
    );
    let data: V = serde_json::from_reader(req.as_reader()).unwrap();
    assert_eq!(data["model"], "offline");
    assert!(!data.to_string().contains("host-only-marker"));
    (req, data)
}

fn reply(req: tiny_http::Request, delta: V, finish: &str) {
    let chunk = |delta: V, finish: V| json!({"id":"cmpl-123","object":"chat.completion.chunk","created":1750000000,"model":"offline","choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
    let raw = format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        chunk(delta, V::Null),
        chunk(json!({}), json!(finish))
    );
    req.respond(
        Response::from_string(raw)
            .with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap()),
    )
    .unwrap();
}

fn fixture(server: Server, case: Case) {
    let custom = case != Case::Default;
    // First ask OpenClaw to execute the read-only Rust check. Then cite the
    // snapshot identifier from that actual tool result in a synthetic verdict.
    let re = regex::Regex::new("base-dex-66205625-[a-f0-9]{8}").unwrap();
    let tag = regex::Regex::new(r#""id"\s*:\s*"([a-f0-9]{16})""#).unwrap();
    let turns = match case {
        Case::Default => 4,
        Case::Numeric => 6,
        Case::Comparison => 8,
    };
    for turn in 0..turns {
        let (req, data) = chat_request(&server);
        let planning = custom && turn < 2;
        assert_eq!(
            data.to_string().contains("independent mandate verifier"),
            planning
        );
        let reviewing = turn >= if custom { 4 } else { 2 };
        assert_eq!(
            data.to_string().contains("independent result verifier"),
            reviewing
        );
        let (delta, finish) = if (planning || reviewing) && turn % 2 == 0 {
            let args = json!({"path":"/sandbox/inputs/challenge.json"}).to_string();
            (
                json!({"role":"assistant","tool_calls":[{"index":0,"id":"call_plan","type":"function","function":{"name":"read","arguments":args}}]}),
                "tool_calls",
            )
        } else if planning || reviewing {
            let tool = data["messages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["role"] == "tool")
                .unwrap()["content"]
                .to_string();
            // Tool wrappers can carry their own hex identifiers.
            let tool = tool.replace(r#"\""#, "\"");
            let id = &tag.captures(&tool).expect("missing challenge id")[1];
            let text = if planning {
                assert!(tool.contains(if case == Case::Numeric { "1000 bps" } else { "opposite signs" }));
                for excluded in ["66205625", "portfolio", "Synthetic result", "holdings"] {
                    assert!(!tool.contains(excluded));
                }
                if case == Case::Comparison {
                    json!({"id":id,"checks":[{"question":"Compare the net signs."},{"question":"Check units."}]})
                } else {
                    json!({"id":id,"checks":[{"base_net":{"min_bps":1000}}]})
                }
            } else {
                assert!(tool.contains("Synthetic result") && tool.contains("66205625"));
                assert!(!tool.contains("holdings") && !tool.contains("notifications"));
                assert!(tool.contains("quotes"));
                if case == Case::Comparison {
                    assert_eq!(tool.contains("Compare the net signs."), turn==5);
                    assert_eq!(tool.contains("Check units."), turn==7);
                }
                json!({"id":id,"status":if turn == 7 {"CONTRADICTED"} else {"SUPPORTED"},"evidence":"quotes","reason":"Synthetic verifier output."})
            }.to_string();
            (json!({"role":"assistant","content":text}), "stop")
        } else if turn % 2 == 1 {
            let tool = data["messages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["role"] == "tool")
                .unwrap()
                .to_string();
            assert!(tool.contains("edgeforager_review_allowed"));
            let id = re.find(&tool).unwrap().as_str();
            let text=json!({"snapshot_id":id,"block":66205625,"verdict":if custom {"REVIEW"} else {"REJECT"},"summary":"Synthetic result"}).to_string();
            (json!({"role":"assistant","content":text}), "stop")
        } else {
            let args = json!({"command":"/sandbox/agent agent-worker tools --limits"}).to_string();
            (
                json!({"role":"assistant","tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"exec","arguments":args}}]}),
                "tool_calls",
            )
        };
        reply(req, delta, finish);
    }
}

#[test]
#[ignore = "requires an active OpenShell gateway and the OpenClaw image"]
fn guest_and_host_checks_agree_on_archive_with_loopback_model() {
    archive(Case::Default);
}

#[test]
#[ignore = "requires an active OpenShell gateway and the OpenClaw image"]
fn independent_c_plan_can_veto_b_in_a_fresh_worker() {
    archive(Case::Numeric);
}

#[test]
#[ignore = "requires an active OpenShell gateway and the OpenClaw image"]
fn free_form_verifier_can_veto_b_without_a_numeric_rule() {
    archive(Case::Comparison);
}

fn archive(case: Case) {
    let custom = case != Case::Default;
    let server = Server::http(("127.0.0.1", 0)).unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let catalog = json!({"fake":{"role":"chat","backend":"external-openai","display_name":"synthetic","alias":"offline","base_url":format!("http://127.0.0.1:{port}"),"api_key":"host-only-marker","context_window":32768}});
    fs::write(home.join("models.local.json"), catalog.to_string()).unwrap();
    let setup = command(
        home,
        &[
            "setup",
            "--non-interactive",
            "--model",
            "bedrock-oss-20b",
            "--markets",
            "crypto",
            "--no-decision-model",
        ],
    );
    assert!(setup.status.success(), "{setup:?}");
    // Exercise a local override of a hosted default without authorizing AWS.
    if custom {
        let path = home.join("profile.json");
        let mut p: V = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        p["research_mandate"] = json!(if case == Case::Numeric {
            "Require a net Base WETH/USDC edge of at least 1000 bps."
        } else {
            "Do the two net quotes have opposite signs?"
        });
        fs::write(path, p.to_string()).unwrap();
    }
    let saved_profile = fs::read(home.join("profile.json")).unwrap();
    let handle = std::thread::spawn(move || fixture(server, case));
    let run = command(
        home,
        &[
            "run",
            "--asset-class",
            "crypto",
            "--block",
            "66205625",
            "--model",
            "fake",
        ],
    );
    assert!(run.status.success(), "{run:?}");
    handle.join().unwrap();
    assert_eq!(fs::read(home.join("profile.json")).unwrap(), saved_profile);
    let file = fs::read_dir(home.join("state/cards"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let card: V = serde_json::from_reader(fs::File::open(file.path()).unwrap()).unwrap();
    assert_eq!(card["sandbox_checks_matched"], true);
    assert!(
        card["validator_sandbox"]
            .as_str()
            .unwrap()
            .starts_with("ef-c-")
    );
    assert!(
        card["runtime"]["sandbox"]
            .as_str()
            .unwrap()
            .starts_with("ef-b-")
    );
    assert_ne!(card["validator_sandbox"], card["runtime"]["sandbox"]);
    let team = &card["verification"];
    assert_eq!(
        team["status"],
        if custom { "FAIL" } else { "PASS" },
        "{team}"
    );
    assert_eq!(
        team["rules"]["status"],
        if case == Case::Numeric {
            "FAIL"
        } else {
            "PASS"
        }
    );
    let agents = team["agents"].as_array().unwrap();
    assert_eq!(agents.len(), if case == Case::Comparison { 2 } else { 1 });
    for (index, agent) in agents.iter().enumerate() {
        assert_eq!(
            agent["status"],
            if index == 1 {
                "CONTRADICTED"
            } else {
                "SUPPORTED"
            },
            "{agent}"
        );
        let runtime = &agent["runtime"];
        assert_eq!(runtime["tools"], json!(["read"]));
        assert_eq!(runtime["agent_runtime"], "openshell-c");
        assert!(matches!(
            runtime["review_input"].as_str(),
            Some("complete" | "restored")
        ));
        assert_ne!(runtime["sandbox"], card["validator_sandbox"]);
        assert_ne!(runtime["sandbox"], card["runtime"]["sandbox"]);
        assert_ne!(runtime["sandbox"], team["planner"]["runtime"]["sandbox"]);
    }
    assert_eq!(card["rejected_by_validator"], custom);
    if custom {
        let planner = &team["planner"]["runtime"];
        assert_eq!(planner["agent_runtime"], "openshell-c");
        assert_eq!(planner["tools"], json!(["read"]));
        assert_ne!(planner["sandbox"], card["validator_sandbox"]);
        assert_ne!(planner["sandbox"], card["runtime"]["sandbox"]);
        assert_eq!(card["model_verdict"], "REVIEW");
        assert_eq!(card["verdict"], "REJECT");
    }
    if case == Case::Comparison {
        assert_eq!(
            team["planner"]["questions"],
            json!(["Compare the net signs.", "Check units."])
        );
        assert_ne!(
            agents[0]["runtime"]["sandbox"],
            agents[1]["runtime"]["sandbox"]
        );
        assert!(card["validator_flags"].to_string().contains("conflict"));
    }
    if case == Case::Numeric {
        assert_eq!(team["rules"]["mandate"]["status"], "FAIL");
        assert!(
            team["rules"]["mandate"]["results"][0]["observed"]
                .as_f64()
                .unwrap()
                > 0.
        );
    } else {
        assert!(team["rules"]["mandate"].is_null());
    }
    assert_eq!(card["runtime"]["limits_result_seen"], true);
    assert_eq!(card["runtime"]["agent_runtime"], "openshell-b");
    assert_eq!(card["runtime"]["model_id"], "fake");
    assert_eq!(card["runtime"]["backend"], "external-openai");
    assert_eq!(card["runtime"]["fallback_used"], false);
    let saved: V = serde_json::from_reader(
        fs::File::open(home.join("state/traces").join(file.file_name())).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["card_id"], card["card_id"]);
    assert_eq!(saved["trace"]["requests"].as_array().unwrap().len(), 2);
    let tool = &saved["trace"]["requests"][1]["tools"][0];
    assert_eq!(tool["operations"], json!(["--limits"]));
    assert_eq!(tool["limits"]["review_allowed"], true);
    assert!(!saved.to_string().contains("host-only-marker"));
    let log = fs::read_to_string(home.join("state/audit/broker_meta.jsonl")).unwrap();
    assert_eq!(
        log.lines().count(),
        if custom { 4 } else { 2 } + agents.len() * 2
    );
    for marker in [
        "host-only-marker",
        "edgeforager_review_allowed",
        "Synthetic result",
    ] {
        assert!(!log.contains(marker));
    }
}

#[test]
fn resources_follow_the_selected_endpoint_without_contacting_it() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let endpoint = json!({"role":"chat","backend":"external-openai","display_name":"synthetic","alias":"offline","base_url":"http://127.0.0.1:1","context_window":32768,"api_key":"must-not-leak"});
    fs::write(
        home.join("models.local.json"),
        json!({"desk":endpoint}).to_string(),
    )
    .unwrap();
    let read = |id: &str| {
        fs::write(
            home.join("profile.json"),
            json!({"active_chat_model":id}).to_string(),
        )
        .unwrap();
        let out = command(home, &["resources"]);
        assert!(out.status.success());
        assert!(!String::from_utf8_lossy(&out.stdout).contains("must-not-leak"));
        serde_json::from_slice::<V>(&out.stdout).unwrap()
    };
    let managed = read("inkling-2-mini");
    let external = read("desk");
    assert!(managed["memory_floor_bytes"].as_u64().unwrap() >= 8 << 30);
    assert!(managed["memory_route"].is_null());
    if cfg!(target_os = "macos") {
        assert_eq!(external["memory_route"], "external-openai");
        assert_eq!(
            external["memory_start_bytes"],
            external["memory_floor_bytes"].as_u64().unwrap() + (1 << 30)
        );
    } else {
        assert!(external["memory_route"].is_null());
        assert_eq!(
            external["memory_floor_bytes"],
            managed["memory_floor_bytes"]
        );
    }
}

#[test]
fn retry_review_rejects_new_study_options() {
    let dir = tempfile::tempdir().unwrap();
    for (flag, value) in [
        ("--agents", "2"),
        ("--rounds", "1"),
        ("--question", "other"),
        ("--panel", "panel.json"),
        ("--as-of", "2026-12-05T00:47:00Z"),
        ("--holdout-from", "2026-12-05T00:46:00Z"),
        ("--model", "another"),
    ] {
        let out = command(
            dir.path(),
            &["research", "--retry-review", "study-abc123", flag, value],
        );
        assert_eq!(out.status.code(), Some(2), "{flag}");
    }
    assert!(!dir.path().join("state").exists());
}

#[test]
#[ignore = "requires an active OpenShell gateway and the OpenClaw image"]
fn failed_review_can_resume_without_repeating_research() {
    let server = Server::http(("127.0.0.1", 0)).unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let catalog = json!({"desk":{"role":"chat","backend":"external-openai","display_name":"synthetic","alias":"offline","base_url":format!("http://127.0.0.1:{port}"),"api_key":"host-only-marker","context_window":32768,"max_tokens":4096}});
    fs::write(home.join("models.local.json"), catalog.to_string()).unwrap();
    let setup = command(
        home,
        &[
            "setup",
            "--non-interactive",
            "--model",
            "desk",
            "--markets",
            "crypto",
            "--no-decision-model",
        ],
    );
    assert!(setup.status.success(), "{setup:?}");
    let handle = std::thread::spawn(move || {
        // Exactly two researchers, then one truncated and one successful review.
        for turn in 0..8 {
            let (req, data) = chat_request(&server);
            let reviewer = turn >= 4;
            assert_eq!(data.to_string().contains("three short bullets"), reviewer);
            if turn % 2 == 0 {
                let name = if reviewer { "challenge" } else { "study" };
                let args = json!({"path":format!("/sandbox/inputs/{name}.json")}).to_string();
                reply(
                    req,
                    json!({"role":"assistant","tool_calls":[{"index":0,"id":"call_read","type":"function","function":{"name":"read","arguments":args}}]}),
                    "tool_calls",
                );
            } else {
                if reviewer {
                    let body = data.to_string();
                    assert!(body.contains("draft 1") && body.contains("draft 3"));
                }
                let text = match turn {
                    5 => "private partial output".to_owned(),
                    7 => "Independent review complete".to_owned(),
                    _ => format!("draft {turn}"),
                };
                reply(
                    req,
                    json!({"role":"assistant","content":text}),
                    if turn == 5 { "length" } else { "stop" },
                );
            }
        }
    });
    let failed = command(
        home,
        &[
            "research",
            "--agents",
            "2",
            "--as-of",
            "2026-12-05T00:47:00Z",
        ],
    );
    let err = String::from_utf8_lossy(&failed.stderr);
    assert!(
        !failed.status.success() && err.contains("output token limit"),
        "{err}"
    );
    assert!(!err.contains("private partial output"));
    let id = err
        .split("--retry-review ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    let study = home.join("state/research").join(id);
    let read =
        |name: &str| serde_json::from_slice::<V>(&fs::read(study.join(name)).unwrap()).unwrap();
    let pending = read("pending-review.json");
    assert!(!study.join("report.json").exists());
    let board = read("board-1-1.json");
    let retry = ["research", "--retry-review", id];
    let resumed = command(home, &retry);
    assert!(resumed.status.success(), "{resumed:?}");
    handle.join().unwrap();
    let report = read("report.json");
    assert_eq!(report["review"]["text"], "Independent review complete");
    assert_eq!(report["contributions"], pending["notes"]);
    assert_eq!(report["runtime"]["sessions"], 3);
    assert_eq!(report["discovery"], pending["manifest"]);
    assert_eq!(board, read("board-1-1.json"));
    assert!(!study.join("pending-review.json").exists());
    assert!(!command(home, &retry).status.success());
}

#[test]
#[ignore = "requires local OpenShell, document image and synthetic fixtures"]
fn private_files_in_openshell() {
    let server = Server::http(("127.0.0.1", 0)).unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let catalog = json!({"desk":{"vision":true,"role":"chat","backend":"external-openai","display_name":"synthetic","alias":"offline","base_url":format!("http://127.0.0.1:{port}"),"api_key":"host-only-marker","context_window":32768,"max_tokens":4096}});
    fs::write(home.join("models.local.json"), catalog.to_string()).unwrap();
    let fixtures = std::env::var("EDGEFORAGER_FILE_FIXTURES").expect("Generate fixtures first");
    let sync = command(home, &["files", "sync", &fixtures]);
    assert!(sync.status.success(), "{sync:?}");
    let with_python = std::env::var("EDGEFORAGER_TEST_PYTHON").as_deref() == Ok("1");
    let handle = std::thread::spawn(move || {
        for turn in 0..5 {
            let (req, data) = chat_request(&server);
            let body = data.to_string();
            match turn {
                0 => {
                    assert!(body.contains("agent-worker documents read"));
                    let mut cmd = String::from(
                        r#"set -e
cd /sandbox/inputs
test ! -w source-1.csv
test ! -e source-7.txt
test ! -e documents.py
(
    PATH=/nonexistent
    /sandbox/agent agent-worker documents list
    /sandbox/agent agent-worker documents inspect 2
    /sandbox/agent agent-worker documents query 1 --start 2 --count-by A --sign B
    /sandbox/agent agent-worker documents query 2 --sheet History --select C
    for n in 1 2 3 4 5; do /sandbox/agent agent-worker documents read "$n"; done
    /sandbox/agent agent-worker documents read 2 --sheet History --start 3
    /sandbox/agent agent-worker documents read 6 --raw
    /sandbox/agent agent-worker documents read 6 --delimiter '^'
)"#,
                    );
                    if with_python {
                        cmd.push_str(r#"
python3 -I -c 'from pathlib import Path; print("parsed lots", int(Path("source-6.txt").read_text().split("^")[1]))'"#);
                    }
                    let args = json!({"command":cmd}).to_string();
                    reply(
                        req,
                        json!({"role":"assistant","tool_calls":[{"index":0,"id":"call_files","type":"function","function":{"name":"exec","arguments":args}}]}),
                        "tool_calls",
                    );
                }
                1 => {
                    assert!(
                        body.contains("SYNTHETIC")
                            && body.contains("header_candidate")
                            && body.contains("count_by")
                            && body.contains("78,342.00")
                            && body.contains("desk~lots|SAMPLE^17")
                            && body.contains("parsed lots 17") == with_python
                            && body.contains("2026-12-30 09:15:00")
                            && body.contains("-17.25")
                            && body.contains("hidden")
                            && body.contains("Balances")
                            && body.contains("=1+2")
                            && body.matches("78342").count() >= 3,
                        "Missing sandbox output: {body}"
                    );
                    let args = json!({"path":"/sandbox/inputs/source-3.png"}).to_string();
                    reply(
                        req,
                        json!({"role":"assistant","tool_calls":[{"index":0,"id":"call_image","type":"function","function":{"name":"read","arguments":args}}]}),
                        "tool_calls",
                    );
                }
                2 => {
                    assert!(
                        body.contains("data:image/png;base64,")
                            || body.contains("data:image/jpeg;base64,"),
                        "No inline image reached the configured local vision endpoint"
                    );
                    reply(
                        req,
                        json!({"role":"assistant","content":"Source 1 reports 43 units. Check for duplicate statements."}),
                        "stop",
                    );
                }
                3 => {
                    let args = json!({"path":"/sandbox/inputs/challenge.json"}).to_string();
                    reply(
                        req,
                        json!({"role":"assistant","tool_calls":[{"index":0,"id":"call_challenge","type":"function","function":{"name":"read","arguments":args}}]}),
                        "tool_calls",
                    );
                }
                _ => {
                    assert!(
                        body.contains("43 units")
                            && !body.contains("parsed lots 17")
                            && !body.contains("78342")
                            && !body.contains("SYNTHETIC")
                            && !body.contains("data:image/")
                    );
                    reply(
                        req,
                        json!({"role":"assistant","content":"Check duplicate coverage."}),
                        "stop",
                    );
                }
            }
        }
    });
    let setup = command(
        home,
        &[
            "setup",
            "--non-interactive",
            "--model",
            "desk",
            "--markets",
            "crypto",
            "--no-decision-model",
        ],
    );
    assert!(setup.status.success(), "{setup:?}");
    let port = common::free_port().unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
    cmd.env("EDGEFORAGER_HOME", home)
        .env("EDGEFORAGER_ROOT", env!("CARGO_MANIFEST_DIR"))
        .args(["dashboard", "--port", &port.to_string()]);
    let dash =
        common::DashboardHarness::from_command(cmd, format!("http://127.0.0.1:{port}")).unwrap();
    let api = |payload: V| -> V {
        dash.post_json("/api/files", &payload)
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .unwrap()
    };
    // A dashboard attachment must not enter even an "all" manual study.
    let roster = dash.get_json("/api/summary").unwrap();
    let owner = &roster["mandates"][0];
    let uploads = api(
        json!({"action":"add","mandate_id":owner["id"],"revision":owner["revision"],
        "name":"unselected.txt","content":"ZXhjbHVkZWQ="}),
    );
    assert_eq!(uploads["files"].as_array().unwrap().len(), 1);
    let study = command(
        home,
        &[
            "research",
            "--files",
            "all",
            "--question",
            "Which entries overlap?",
            "--trust-local-endpoint",
        ],
    );
    assert!(study.status.success(), "{study:?}");
    let reports = dash.get_json("/api/reports").unwrap();
    assert!(reports.to_string().contains("Private file study"));
    handle.join().unwrap();
    let study = fs::read_dir(home.join("state/research"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let report = fs::read_to_string(study.join("report.json")).unwrap();
    assert!(
        !report.contains("parsed lots 17")
            && !report.contains("78342")
            && !report.contains("SYNTHETIC")
            && !report.contains("data:image/")
    );
    let data: V = serde_json::from_str(&report).unwrap();
    assert_eq!(
        data["discovery"]["private_files"].as_array().unwrap().len(),
        6
    );
    assert_eq!(
        data["contributions"][0]["runtime"]["agent_runtime"],
        "openshell-b"
    );
    assert_eq!(data["review"]["runtime"]["agent_runtime"], "openshell-c");
}
