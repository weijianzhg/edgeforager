"""Public data commands. No access to analyst inputs through this interface."""

import argparse
import csv
import io
import json
import os
import sqlite3
import sys
import tempfile
import time
from contextlib import closing
from pathlib import Path
from urllib.request import urlopen
from zipfile import ZipFile

from digital_oracle import cli, smoke
from digital_oracle import mcp_server as mcp
from digital_oracle.providers.bis import BisProvider, HttpClientError


def bis_bulk(archive, dataset, dimensions, year):
    """Keep BIS series dimensions intact when the primary SDMX endpoint is down."""
    output = io.StringIO()
    writer = csv.writer(output)
    writer.writerow(["REF_AREA", "TIME_PERIOD", "OBS_VALUE"])
    with ZipFile(archive) as zipped:
        info = zipped.getinfo(dataset + "_csv_flat.csv")
        if info.file_size > 600_000_000:
            raise ValueError("BIS archive exceeds size limit")
        with zipped.open(info) as raw:
            reader = csv.reader(io.TextIOWrapper(raw, encoding="utf-8-sig", newline=""))
            headers = [h.partition(":")[0] for h in next(reader)]
            filters = [(headers.index(k), allowed) for k, allowed in dimensions.items()]
            area = headers.index(
                "REF_AREA" if dataset == "WS_CBPOL" else "BORROWERS_CTY"
            )
            period, value = headers.index("TIME_PERIOD"), headers.index("OBS_VALUE")
            for row in reader:
                if not row or row[period][:4] < str(year):
                    continue
                if all(
                    row[idx].partition(":")[0] in allowed for idx, allowed in filters
                ):
                    writer.writerow(
                        [row[area].partition(":")[0], row[period], row[value]]
                    )
    return output.getvalue()


class BisWithBackup(BisProvider):
    def _get_csv(self, url, start_year, *, what, codes):
        try:
            return super()._get_csv(url, start_year, what=what, codes=codes)
        except HttpClientError as error:
            if error.status not in (500, 502, 503, 504):
                raise
        if what == "policy-rate":
            dataset = "WS_CBPOL"
            dimensions = {"FREQ": {"M"}, "REF_AREA": set(codes.split("+"))}
        else:
            dataset = "WS_CREDIT_GAP"
            dimensions = {
                "FREQ": {"Q"},
                "BORROWERS_CTY": set(codes.split("+")),
                "TC_BORROWERS": {"P"},
                "TC_LENDERS": {"A"},
                "CG_DTYPE": {url.rsplit(".", 1)[-1]},
            }
        print(
            f"BIS API unavailable. Reading BIS bulk data for {dataset}.",
            file=sys.stderr,
        )
        with urlopen(
            f"https://data.bis.org/static/bulk/{dataset}_csv_flat.zip", timeout=18
        ) as response:
            data = response.read(12_000_001)
        if len(data) > 12_000_000:
            raise ValueError("BIS download exceeds size limit")
        return bis_bulk(io.BytesIO(data), dataset, dimensions, start_year)


def record(folder, payload):
    """Only persist deliberately saved public readings. Never store the search query."""
    with closing(sqlite3.connect(folder / "history.sqlite")) as db, db:
        db.executescript("""
            CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY, ts INTEGER, topic TEXT);
            CREATE TABLE IF NOT EXISTS series_points(run_id INTEGER, metric_id TEXT, source TEXT,
                label TEXT, value REAL, unit TEXT, source_date TEXT, stale INTEGER);
            CREATE INDEX IF NOT EXISTS by_metric ON series_points(metric_id, run_id);
            CREATE TABLE IF NOT EXISTS prediction_books(run_id INTEGER, market_id TEXT,
                venue TEXT, title TEXT, probability REAL, volume REAL, volume_unit TEXT, closes TEXT);
            CREATE INDEX IF NOT EXISTS by_market ON prediction_books(market_id, run_id);
        """)
        run = db.execute(
            "INSERT INTO runs(ts,topic) VALUES (?,?)",
            (int(time.time()), payload.get("topic", "predictions")),
        ).lastrowid
        for card in payload.get("cards", []) + payload.get("derived", []):
            db.execute(
                "INSERT INTO series_points VALUES (?,?,?,?,?,?,?,?)",
                (
                    run,
                    card["id"],
                    card["source"],
                    card["title"],
                    card["latest"],
                    card["unit"],
                    card["as_of"],
                    card["stale"],
                ),
            )
        for venue, markets in payload.get("markets", {}).items():
            for market in markets:
                pct = market["probability_pct"]
                db.execute(
                    "INSERT INTO prediction_books VALUES (?,?,?,?,?,?,?,?)",
                    (
                        run,
                        f"{venue}:{market['id']}",
                        venue,
                        market["title"],
                        None if pct is None else pct / 100,
                        market["volume"],
                        market["volume_unit"],
                        market["closes"],
                    ),
                )
    if "topic" in payload:
        with tempfile.NamedTemporaryFile(
            dir=folder, mode="w", encoding="utf-8", delete=False
        ) as tmp:
            json.dump(payload, tmp, allow_nan=False)
        os.replace(tmp.name, folder / "latest.json")


def parser():
    p = argparse.ArgumentParser(prog="edgeforager sources")
    commands = p.add_subparsers(dest="command", required=True)
    providers = commands.add_parser(
        "providers", help="List providers or inspect one provider's actions"
    )
    providers.add_argument("provider", nargs="?", default="")
    commands.add_parser("topics")
    snap = commands.add_parser("snapshot")
    snap.add_argument("topic")
    snap.add_argument("--timeout", type=float, default=75)
    output = snap.add_mutually_exclusive_group()
    output.add_argument("--json", action="store_true")
    output.add_argument("--prompt", action="store_true")
    snap.add_argument(
        "--save",
        action="store_true",
        help="Add to local history and show on the dashboard",
    )
    signal = commands.add_parser("signal")
    signal.add_argument("provider")
    signal.add_argument("action")
    signal.add_argument("--params", type=json.loads, default={})
    signal.add_argument("--max-items", type=int, default=30)
    search = commands.add_parser("search")
    search.add_argument("query")
    search.add_argument("--limit", type=int, default=5)
    search.add_argument(
        "--save",
        action="store_true",
        help="Save public market readings to local history",
    )
    history = commands.add_parser("history")
    history.add_argument(
        "action",
        choices=["status", "metrics", "series", "books"],
        nargs="?",
        default="status",
    )
    history.add_argument("--metric-id", default="")
    history.add_argument("--market-id", default="")
    history.add_argument("--days", type=float, default=30)
    history.add_argument("--limit", type=int, default=200)
    mcp.add_arguments(commands.add_parser("mcp"))
    return p


def run(folder, argv):
    if argv[0] in ("topics", "smoke"):
        # The upstream smoke suite constructs its own provider instead of using the MCP factory.
        smoke.BisProvider = BisWithBackup
        return cli.main(argv)
    args = parser().parse_args(argv)
    db = folder / "history.sqlite"
    if args.command == "mcp":
        if (
            args.host not in ("127.0.0.1", "::1", "localhost")
            or args.allow_origin
            or args.allow_web_fetch
        ):
            raise ValueError(
                "Use loopback without an origin override or arbitrary web fetch."
            )
        config = mcp.config_from_args(args)
        config.allow_web_fetch = False
        if not config.history_db and db.is_file():
            config.history_db = str(db)
    else:
        config = mcp.ServerConfig(history_db=str(db), allow_web_fetch=True)
    tools = mcp.OracleTools(config)
    tools.provider_factory = lambda entry: (
        BisWithBackup() if entry.id == "bis" else entry.cls()
    )
    if args.command == "mcp":
        server = mcp.OracleMcpServer(config, tools=tools)
        if args.transport == "http":
            return mcp.serve_http(server, args.host, args.port)
        return mcp.serve_stdio(server)
    if args.command == "snapshot":
        from digital_oracle.snapshots import snapshot

        if not 0 < args.timeout <= 600:
            raise ValueError("Choose a timeout between 0 and 600 seconds.")
        result = snapshot(args.topic, timeout_seconds=args.timeout)
        payload = tools._snapshot_payload(result, "full")
        if args.json:
            print(json.dumps(payload, allow_nan=False))
        elif args.prompt:
            print(result.to_prompt())
        else:
            print(result.to_markdown())
            for hint in payload["divergences"]:
                print("-", hint)
        if args.save:
            record(folder, payload)
        return int(not result.all_cards)
    names = {
        "providers": "list_providers",
        "signal": "signal",
        "search": "search_predictions",
        "history": "history",
    }
    params = {k: v for k, v in vars(args).items() if k not in ("command", "save")}
    if args.command == "signal" and not isinstance(args.params, dict):
        raise ValueError("--params must be a JSON object")
    payload, failed = tools.call("oracle_" + names[args.command], params)
    print(json.dumps(payload, indent=2, allow_nan=False))
    if not failed and getattr(args, "save", False):
        record(folder, payload)
    return int(failed)


if __name__ == "__main__":
    try:
        raise SystemExit(run(Path(sys.argv[1]), sys.argv[2:]))
    except (ValueError, OSError, sqlite3.Error) as exc:
        sys.exit(f"edgeforager sources: {exc}")
