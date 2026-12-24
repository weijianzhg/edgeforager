"""Read-only EdgeForager tools over MCP stdio or local stateless HTTP."""

import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

import predictions
import research

METHODS = {
    "list_topics": ("List research topics", [], {}),
    "list_providers": (
        "Show enabled providers and action signatures",
        [],
        {"provider": "string"},
    ),
    "snapshot": (
        "Collect a public topic without saving",
        ["topic"],
        {"topic": "string"},
    ),
    "signal": (
        "Read public data using a listed action",
        ["provider", "action"],
        {
            "provider": "string",
            "action": "string",
            "params": "object",
            "max_items": "integer",
        },
    ),
    "search_predictions": (
        "Search public contracts. Use public terms only",
        ["query"],
        {"query": "string", "limit": "integer"},
    ),
    "history": (
        "Read previously saved observations",
        [],
        {
            "action": "string",
            "metric_id": "string",
            "market_id": "string",
            "limit": "integer",
            "days": "integer",
        },
    ),
}


def dispatch(folder, history, message):
    ident = message.get("id")

    def reply(result):
        return {"jsonrpc": "2.0", "id": ident, "result": result}

    def error(code, text):
        return {"jsonrpc": "2.0", "id": ident, "error": {"code": code, "message": text}}

    method = message.get("method")
    if "id" not in message:
        return None
    if method == "initialize":
        version = message.get("params", {}).get("protocolVersion")
        return reply(
            {
                "protocolVersion": version
                if version in ("2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25")
                else "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "edgeforager", "version": "1.0"},
            }
        )
    if method == "ping":
        return reply({})
    if method == "tools/list":
        return reply(
            {
                "tools": [
                    {
                        "name": "edgeforager_" + name,
                        "description": description,
                        "inputSchema": {
                            "type": "object",
                            "required": required,
                            "properties": {k: {"type": t} for k, t in fields.items()},
                            "additionalProperties": False,
                        },
                    }
                    for name, (description, required, fields) in METHODS.items()
                ]
            }
        )
    if method != "tools/call":
        return error(-32601, "Unknown method")
    p = message.get("params", {})
    name = p.get("name", "").removeprefix("edgeforager_")
    args = p.get("arguments", {})
    if (
        name not in METHODS
        or not isinstance(args, dict)
        or args.keys() - METHODS[name][2].keys()
    ):
        return error(-32602, "Invalid tool or arguments")
    try:
        if name == "signal" and args.get("action") == "fetch_page":
            raise ValueError("Page downloads are disabled for agents")
        handlers = {
            "list_topics": lambda folder: research.TOPICS,
            "list_providers": research.catalogue,
            "snapshot": research.snapshot,
            "signal": research.signal,
            "search_predictions": predictions.search,
            "history": history,
        }
        data = handlers[name](folder, **args)
        text = json.dumps(data, allow_nan=False)
        if len(text) > 1_000_000:
            raise ValueError("Request a smaller result")
        failed = False
    except Exception as exc:  # noqa: BLE001 - isolate individual tool and data source failures
        text = str(exc)[:200] or "Tool error"
        failed = True
    return reply({"content": [{"type": "text", "text": text}], "isError": failed})


def serve(folder, history, transport, host, port):
    if host != "127.0.0.1":
        raise ValueError("Only IPv4 loopback is supported")

    def process(data):
        try:
            request = json.loads(data)
            result = dispatch(folder, history, request)
            if result is None:
                return b""
            return json.dumps(result, allow_nan=False).encode()
        except (ValueError, TypeError, AttributeError, RecursionError):
            return b'{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid request"}}'

    if transport == "stdio":
        for data in sys.stdin.buffer:
            if len(data) > 65536:
                continue
            reply = process(data)
            if reply:
                print(reply.decode(), flush=True)
        return 0

    class Local(BaseHTTPRequestHandler):
        timeout = 10

        def log_message(self, *_):
            pass

        def do_POST(self):
            if (
                self.path != "/mcp"
                or self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}"
                or "Origin" in self.headers
            ):
                self.send_error(403)
                return
            size = self.headers.get("Content-Length", "")
            if (
                not size.isdecimal()
                or len(size) > 5
                or not 0 < int(size) <= 65536
                or self.headers.get_content_type() != "application/json"
                or "Transfer-Encoding" in self.headers
            ):
                self.send_error(400)
                return
            reply = process(self.rfile.read(int(size)))
            self.send_response(200 if reply else 202)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(reply)))
            self.end_headers()
            self.wfile.write(reply)

        def do_GET(self):
            self.send_error(405)

    with HTTPServer((host, port), Local) as server:
        server.serve_forever()
