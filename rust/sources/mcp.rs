//! Read-only EdgeForager tools over MCP stdio or local stateless HTTP.
use super::{core::Http, history, predictions, research};
use anyhow::{Result, bail, ensure};
use serde_json::{Map, Value as V, json};
use std::{
    io::{BufRead, Read, Write},
    path::Path,
    sync::Arc,
};
use tiny_http::{Header, Method, Response, Server};

struct MethodSpec {
    name: &'static str,
    description: &'static str,
    required: &'static [&'static str],
    fields: &'static [(&'static str, &'static str)],
}

const METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "list_topics",
        description: "List research topics",
        required: &[],
        fields: &[],
    },
    MethodSpec {
        name: "list_providers",
        description: "Show enabled providers and action signatures",
        required: &[],
        fields: &[("provider", "string")],
    },
    MethodSpec {
        name: "snapshot",
        description: "Collect a public topic without saving",
        required: &["topic"],
        fields: &[("topic", "string")],
    },
    MethodSpec {
        name: "signal",
        description: "Read public data using a listed action",
        required: &["provider", "action"],
        fields: &[
            ("provider", "string"),
            ("action", "string"),
            ("params", "object"),
            ("max_items", "integer"),
        ],
    },
    MethodSpec {
        name: "search_predictions",
        description: "Search public contracts. Use public terms only",
        required: &["query"],
        fields: &[("query", "string"), ("limit", "integer")],
    },
    MethodSpec {
        name: "history",
        description: "Read previously saved observations",
        required: &[],
        fields: &[
            ("action", "string"),
            ("metric_id", "string"),
            ("market_id", "string"),
            ("limit", "integer"),
            ("days", "integer"),
        ],
    },
];

pub fn dispatch(http: Arc<dyn Http>, folder: &Path, message: &V) -> Option<V> {
    let obj = message.as_object()?;
    if !obj.contains_key("id") {
        return None;
    }
    let ident = obj.get("id").cloned().unwrap_or(V::Null);
    let reply = |result: V| json!({"jsonrpc": "2.0", "id": ident, "result": result});
    let error = |code: i64, text: &str| json!({"jsonrpc": "2.0", "id": ident, "error": {"code": code, "message": text}});

    let method = obj.get("method").and_then(V::as_str).unwrap_or("");
    if method == "initialize" {
        let req_ver = obj
            .get("params")
            .and_then(|p| p.get("protocolVersion"))
            .and_then(V::as_str);
        let ver = req_ver
            .filter(|v| {
                matches!(
                    *v,
                    "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25"
                )
            })
            .unwrap_or("2025-06-18");
        return Some(reply(json!({
            "protocolVersion": ver,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "edgeforager", "version": "1.0"},
        })));
    }
    if method == "ping" {
        return Some(reply(json!({})));
    }
    if method == "tools/list" {
        let tools: Vec<V> = METHODS
            .iter()
            .map(|m| {
                let mut props = Map::new();
                for &(k, t) in m.fields {
                    props.insert(k.to_owned(), json!({"type": t}));
                }
                json!({
                    "name": format!("edgeforager_{}", m.name),
                    "description": m.description,
                    "inputSchema": {
                        "type": "object",
                        "required": m.required,
                        "properties": props,
                        "additionalProperties": false,
                    }
                })
            })
            .collect();
        return Some(reply(json!({"tools": tools})));
    }
    if method != "tools/call" {
        return Some(error(-32601, "Unknown method"));
    }

    let p = obj.get("params").and_then(V::as_object);
    let raw_name = p
        .and_then(|m| m.get("name"))
        .and_then(V::as_str)
        .unwrap_or("");
    let name = raw_name.strip_prefix("edgeforager_").unwrap_or(raw_name);
    let args = match p.and_then(|m| m.get("arguments")) {
        None => Map::new(),
        Some(V::Object(m)) => m.clone(),
        Some(_) => return Some(error(-32602, "Invalid tool or arguments")),
    };
    let Some(spec) = METHODS.iter().find(|m| m.name == name) else {
        return Some(error(-32602, "Invalid tool or arguments"));
    };
    if args
        .keys()
        .any(|k| !spec.fields.iter().any(|(fk, _)| fk == k))
    {
        return Some(error(-32602, "Invalid tool or arguments"));
    }

    let outcome: Result<String> = (|| {
        if name == "signal" && args.get("action").and_then(V::as_str) == Some("fetch_page") {
            bail!("Page downloads are disabled for agents");
        }
        let data = match name {
            "list_topics" => research::topics_json(),
            "list_providers" => {
                let prov = args.get("provider").and_then(V::as_str).unwrap_or("");
                research::catalogue(folder, prov)?
            }
            "snapshot" => {
                let topic = args
                    .get("topic")
                    .and_then(V::as_str)
                    .ok_or_else(|| anyhow::anyhow!("Missing required parameter: topic"))?;
                research::snapshot(http, folder, topic, 75.0)?
            }
            "signal" => {
                let prov = args
                    .get("provider")
                    .and_then(V::as_str)
                    .ok_or_else(|| anyhow::anyhow!("Missing required parameter: provider"))?;
                let act = args
                    .get("action")
                    .and_then(V::as_str)
                    .ok_or_else(|| anyhow::anyhow!("Missing required parameter: action"))?;
                let params = match args.get("params") {
                    None | Some(V::Null) => Map::new(),
                    Some(V::Object(m)) => m.clone(),
                    Some(_) => bail!("params must be a JSON object"),
                };
                let max_items = args.get("max_items").and_then(V::as_i64).unwrap_or(30);
                research::signal(http.as_ref(), folder, prov, act, &params, max_items)?
            }
            "search_predictions" => {
                let q = args
                    .get("query")
                    .and_then(V::as_str)
                    .ok_or_else(|| anyhow::anyhow!("Missing required parameter: query"))?;
                let limit = args.get("limit").and_then(V::as_i64).unwrap_or(5);
                predictions::search(http.as_ref(), folder, q, limit)?
            }
            "history" => {
                let action = args.get("action").and_then(V::as_str).unwrap_or("status");
                let metric_id = args.get("metric_id").and_then(V::as_str).unwrap_or("");
                let market_id = args.get("market_id").and_then(V::as_str).unwrap_or("");
                let limit = args.get("limit").and_then(V::as_i64).unwrap_or(200);
                let days = args.get("days").and_then(V::as_f64).unwrap_or(30.0);
                history::query(folder, action, metric_id, market_id, days, limit)?
            }
            _ => bail!("Unknown tool"),
        };
        let text = serde_json::to_string(&data)?;
        ensure!(text.len() <= 1_000_000, "Request a smaller result");
        Ok(text)
    })();

    let (text, failed) = match outcome {
        Ok(t) => (t, false),
        Err(e) => {
            let msg: String = e.to_string().chars().take(200).collect();
            (
                if msg.is_empty() {
                    "Tool error".into()
                } else {
                    msg
                },
                true,
            )
        }
    };
    Some(reply(json!({
        "content": [{"type": "text", "text": text}],
        "isError": failed,
    })))
}

pub fn process_bytes(http: Arc<dyn Http>, folder: &Path, data: &[u8]) -> Vec<u8> {
    match serde_json::from_slice::<V>(data) {
        Ok(req) if req.is_object() => match dispatch(http, folder, &req) {
            None => Vec::new(),
            Some(res) => serde_json::to_vec(&res).unwrap_or_default(),
        },
        _ => br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid request"}}"#
            .to_vec(),
    }
}

pub fn handle_http_request(
    http: Arc<dyn Http>,
    folder: &Path,
    expected_host: &str,
    mut request: tiny_http::Request,
) {
    if request.method() == &Method::Get {
        let _ = request.respond(Response::empty(405));
        return;
    }
    if request.method() != &Method::Post {
        let _ = request.respond(Response::empty(405));
        return;
    }
    let header = |name: &'static str| {
        request
            .headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map(|h| h.value.as_str())
    };
    if request.url() != "/mcp"
        || header("Host") != Some(expected_host)
        || header("Origin").is_some()
    {
        let _ = request.respond(Response::empty(403));
        return;
    }
    let content_type = header("Content-Type")
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    let Some(size) = request.body_length() else {
        let _ = request.respond(Response::empty(400));
        return;
    };
    if size == 0
        || size > 65536
        || !content_type.eq_ignore_ascii_case("application/json")
        || header("Transfer-Encoding").is_some()
    {
        let _ = request.respond(Response::empty(400));
        return;
    }
    let mut body = Vec::with_capacity(size);
    if request
        .as_reader()
        .take(65537)
        .read_to_end(&mut body)
        .is_err()
        || body.len() != size
    {
        let _ = request.respond(Response::empty(400));
        return;
    }
    let reply = process_bytes(http, folder, &body);
    let status = if reply.is_empty() { 202 } else { 200 };
    let resp = Response::from_data(reply)
        .with_status_code(status)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap());
    let _ = request.respond(resp);
}

pub fn serve(
    http: Arc<dyn Http>,
    folder: &Path,
    transport: &str,
    host: &str,
    port: u16,
) -> Result<()> {
    ensure!(host == "127.0.0.1", "Only IPv4 loopback is supported");
    if transport == "stdio" {
        let stdin = std::io::stdin();
        let mut stdout = std::io::stdout();
        for line in stdin.lock().lines() {
            let line = line?;
            if line.len() > 65536 {
                continue;
            }
            let reply = process_bytes(http.clone(), folder, line.as_bytes());
            if !reply.is_empty() {
                stdout.write_all(&reply)?;
                stdout.write_all(b"\n")?;
                stdout.flush()?;
            }
        }
        return Ok(());
    }

    let server =
        Server::http((host, port)).map_err(|e| anyhow::anyhow!("Cannot bind MCP server: {e}"))?;
    let actual_port = server
        .server_addr()
        .to_ip()
        .map(|a| a.port())
        .unwrap_or(port);
    let expected_host = format!("127.0.0.1:{actual_port}");
    for request in server.incoming_requests() {
        handle_http_request(http.clone(), folder, &expected_host, request);
    }
    Ok(())
}
