"""Run with python3 -B -m unittest in this directory."""

import io
import json
import sqlite3
import tempfile
import threading
import unittest
from contextlib import closing, redirect_stdout
from http.client import HTTPConnection
from http.server import HTTPServer
from pathlib import Path
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.request import Request
from zipfile import ZipFile

import bridge
import crypto
import data_core
import economy
import global_data
import local_mcp
import predictions
import research
import securities


class PublicSources(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.folder = Path(work.name)

    def query(self, *args, status=0):
        output = io.StringIO()
        with redirect_stdout(output):
            self.assertEqual(bridge.run(self.folder, list(args)), status)
        return json.loads(output.getvalue())

    def test_parity(self):
        expected = """polymarket kalshi yahoo options deribit treasury cftc coingecko edgar
        bis worldbank fear_greed eastmoney web fred cboe nyfed fiscal_data hyperliquid
        defillama gpu_spot china_macro finra fed_funds openrouter gpu_cloud crypto_oi
        defi_yields btc_mining sge_gold china_futures real_assets zillow forecast_crowd"""
        providers = self.query("providers")["providers"]
        self.assertCountEqual([p["id"] for p in providers], expected.split())
        self.assertEqual(set(research.CHECKS), set(expected.split()))
        self.assertEqual(len(data_core.ACTIONS), 132)
        for item in providers:
            self.assertTrue(item["enabled"])
            self.assertIn(research.CHECKS[item["id"]], item["actions"])
        self.assertEqual(len(research.TOPICS), 9)
        for specs in research.TOPICS.values():
            for spec in specs:
                self.assertIn(spec.split(":")[0], data_core.ACTIONS)
        self.assertFalse(list(self.folder.iterdir()))

    def test_disabled_sources(self):
        with patch(
            "data_core.read", side_effect=AssertionError("Unexpected network access")
        ) as fetch:
            (self.folder / "providers.json").write_text("[]")
            self.assertTrue(
                self.query("snapshot", "gold", "--json", "--save", status=1)["skipped"]
            )
            self.assertFalse((self.folder / "latest.json").exists())
            self.assertEqual(
                len(self.query("search", "recession", status=1)["skipped"]), 3
            )
            self.assertTrue(
                all(r["status"] == "SKIP" for r in self.query("smoke")["providers"])
            )
            (self.folder / "providers.json").write_text('["fed_funds"]')
            self.assertIn(
                "yahoo",
                self.query("signal", "fed_funds", "fed_path_signal", status=1)["error"],
            )
            (self.folder / "providers.json").write_text('["unknown"]')
            with self.assertRaises(ValueError):
                data_core.enabled(self.folder)
            fetch.assert_not_called()

    def test_quotes_and_dates(self):
        with patch.object(
            securities,
            "get",
            return_value={
                "chart": {
                    "result": [
                        {
                            "meta": {"symbol": "SPY", "currency": "USD"},
                            "timestamp": [1000, 2000, 3000],
                            "indicators": {"quote": [{"close": [41, None, 42]}]},
                        }
                    ]
                }
            },
        ):
            self.assertEqual(securities.price()["latest"], 42)
            self.assertTrue(securities.price()["stale"])
        with patch.object(
            economy,
            "rows",
            return_value=[
                {"observation_date": "2026-01-01", "DFF": "."},
                {"observation_date": "2026-01-02", "DFF": "3.8"},
            ],
        ):
            self.assertEqual(economy.fred_signal("DFF")["latest"], 3.8)
        with self.assertRaises(ValueError):
            predictions.fetch("http://localhost/")
        with self.assertRaises(ValueError):
            data_core.token("../files")

    def test_mcp(self):
        def rpc(name, args):
            return local_mcp.dispatch(
                self.folder,
                bridge.history,
                {
                    "id": 1,
                    "method": "tools/call",
                    "params": {"name": "edgeforager_" + name, "arguments": args},
                },
            )["result"]

        self.assertEqual(
            len(
                local_mcp.dispatch(
                    self.folder, bridge.history, {"id": 1, "method": "tools/list"}
                )["result"]["tools"]
            ),
            6,
        )
        self.assertFalse(rpc("list_topics", {})["isError"])
        self.assertTrue(
            rpc("signal", {"provider": "web", "action": "fetch_page"})["isError"]
        )
        (self.folder / "providers.json").write_text("[]")
        self.assertTrue(
            rpc("signal", {"provider": "fred", "action": "get_series"})["isError"]
        )

    def test_errors(self):
        self.assertIn("error", self.query("signal", "fred", "unknown", status=1))
        self.assertIn("error", self.query("history", status=1))
        with self.assertRaises(ValueError):
            bridge.run(self.folder, ["mcp", "--transport", "http", "--host", "0.0.0.0"])

    def test_recording(self):
        item = {
            "id": "a",
            "source": "test",
            "title": "indicator",
            "latest": 12,
            "unit": "USD",
            "as_of": "2000-01-01",
            "stale": True,
        }
        payload = {"topic": "gold", "cards": [item], "derived": []}
        bridge.record(self.folder, payload)
        self.assertEqual(json.loads((self.folder / "latest.json").read_text()), payload)
        self.assertEqual(
            self.query("history", "series", "--metric-id", "a")["last"], 12
        )
        row = {
            "id": "xyz",
            "title": "Question?",
            "probability_pct": 42.5,
            "volume": 150,
            "volume_unit": "contracts",
            "closes": None,
        }
        bridge.record(
            self.folder, {"markets": {"kalshi": [row]}, "query": "not stored"}
        )
        self.assertEqual(
            self.query("history", "books")["markets"][0]["market_id"], "kalshi:xyz"
        )
        with closing(sqlite3.connect(self.folder / "history.sqlite")) as db:
            self.assertEqual(
                db.execute("SELECT probability FROM prediction_books").fetchone()[0],
                0.425,
            )
            self.assertNotIn("not stored", "".join(db.iterdump()))

    def test_price_history_and_venue_selection(self):
        points = [{"timestamp": 1700000000, "price": 0.42}]
        with patch.object(predictions, "get", return_value={"data": points}) as fetch:
            self.assertEqual(predictions.pm_card("123")["latest"], 42)
            self.assertEqual(
                fetch.call_args.args[0],
                "https://data-api.polymarket.com/v2/prices-history",
            )
        (self.folder / "providers.json").write_text('["kalshi"]')
        with (
            patch.object(predictions, "kal_results", return_value=iter([])),
            patch.object(predictions, "get") as fetch,
        ):
            self.assertEqual(
                predictions.search(self.folder, "inflation")["markets"], {"kalshi": []}
            )
            fetch.assert_not_called()

    def test_disabled_sources_preserve_last_snapshot(self):
        (self.folder / "latest.json").write_text('{"topic":"gold"}')
        (self.folder / "providers.json").write_text("[]")
        self.query("snapshot", "fed_rates", "--json", "--save", status=1)
        self.assertEqual(
            json.loads((self.folder / "latest.json").read_bytes()), {"topic": "gold"}
        )
        self.assertFalse((self.folder / "history.sqlite").exists())

    def test_bis_bulk(self):
        buf = io.BytesIO()
        with ZipFile(buf, "w") as z:
            z.writestr(
                "WS_CBPOL_csv_flat.csv",
                "FREQ:Frequency,REF_AREA,OBS_VALUE,TIME_PERIOD\nD,US,4,2026-01-01\nM: Monthly,GB,3,2026-02\nM,US,1,2020-02\nM,US: United States,2,2026-02\n",
            )
        out = economy.bis_bulk(
            buf, "WS_CBPOL", {"FREQ": {"M"}, "REF_AREA": {"US"}}, 2024
        )
        self.assertEqual(
            out.splitlines(), ["REF_AREA,TIME_PERIOD,OBS_VALUE", "US,2026-02,2"]
        )

    def test_setup_and_dependency_skipping(self):
        output = io.StringIO()
        with redirect_stdout(output):
            self.assertEqual(bridge.run(self.folder, ["setup"]), 0)
        self.assertIn("34 of 34 providers enabled", output.getvalue())
        self.assertIn("snapshot recession --save", output.getvalue())

        (self.folder / "providers.json").write_text('["unknown"]')
        self.assertIn("Invalid provider settings", self.query("setup", status=1)["error"])

        # Disabling yahoo should skip fed_funds in both snapshot and smoke
        (self.folder / "providers.json").write_text('["fed_funds"]')
        with patch(
            "data_core.read", side_effect=AssertionError("Unexpected network access")
        ):
            snap = self.query("snapshot", "fed_rates", "--json", status=1)
            self.assertIn("yahoo", snap["skipped"])
            self.assertEqual(snap["unavailable"], {})
            sm = self.query("smoke", "--only", "fed_funds", "--json")
            self.assertEqual(sm["providers"][0]["status"], "SKIP")

        # Unknown topic returns a clear error
        err = self.query("snapshot", "nonexistent_topic", "--json", status=1)["error"]
        self.assertIn("Unknown topic", err)
        self.assertIn("sources topics", err)

    def test_data_core_validation_and_deltas(self):
        # Card 7d and 30d delta computation
        hist = {
            "2026-01-01": 100.0,
            "2026-01-25": 110.0,
            "2026-02-01": 120.0,
        }
        c = data_core.series("k", "Metric", "Test", hist, "USD")
        self.assertEqual(c["latest"], 120.0)
        self.assertEqual(c["delta_7d"], 10.0)
        self.assertEqual(c["baseline_7d"], "2026-01-25")
        self.assertEqual(c["delta_30d"], 20.0)
        self.assertEqual(c["baseline_30d"], "2026-01-01")

        # Parameter validation in call()
        with self.assertRaises(ValueError):
            data_core.call("fred", "get_series", {"series_id": "A" * 513})
        with self.assertRaises(TypeError):
            data_core.call("fred", "get_many", {"series_ids": "UNRATE"})
        with self.assertRaises(ValueError):
            data_core.call("fred", "get_many", {"series_ids": ["X"] * 21})
        with self.assertRaises(ValueError):
            data_core.call("fred", "unknown", {})

        # HTTPS enforcement and cross-host redirect blocking
        with self.assertRaises(ValueError):
            data_core.read("http://example.com/")
        handler = data_core.SameHost()
        req = Request("https://a.example.com/path")
        with self.assertRaises(ValueError):
            handler.redirect_request(
                req, None, 302, "Found", {}, "https://b.example.com/other"
            )

    def test_crypto_connectors(self):
        # crypto_oi falls back across exchanges when one fails
        def fake_venue(symbol, exchange):
            if exchange == "binance":
                raise OSError("geo-blocked")
            return {
                "exchange": exchange,
                "usd": 100.0 if exchange == "okx" else 50.0,
                "funding_rate": 0.0001,
                "as_of": "2026-02-01T00:00:00+00:00",
            }

        with patch.object(crypto, "venue", side_effect=fake_venue):
            res = crypto.oi("BTC")
            self.assertEqual(res["total_usd"], 150.0)
            self.assertEqual(len(res["exchanges"]), 2)
            self.assertIn("binance", res["missing"])
            c = crypto.oi_card("BTC")
            self.assertEqual(c["latest"], 150.0)

        # hyperliquid filters delisted assets
        with patch.object(
            crypto,
            "hyper",
            return_value=[
                {"universe": [{"name": "BTC"}, {"name": "OLD", "isDelisted": True}]},
                [{"funding": "0.0002", "markPx": "90000"}, {"funding": "0", "markPx": "1"}],
            ],
        ):
            self.assertEqual(list(crypto.contexts()), ["BTC"])
            self.assertAlmostEqual(crypto.hourly("BTC")["latest"], 0.02)

    def test_global_data_and_economy_connectors(self):
        # Eastmoney falls back from primary host to push2delay
        calls = []

        def fake_get(url, params=None, **kwargs):
            calls.append(url)
            if "push2his.eastmoney.com" in url:
                raise OSError("connection reset")
            return {"data": {"klines": ["2026-02-01,100"]}}

        with patch.object(global_data, "get", side_effect=fake_get):
            res = global_data.flow("1.600519")
            self.assertEqual(res["feed"], "push2delay")
            self.assertEqual(len(calls), 2)

        with self.assertRaises(ValueError):
            global_data.bars("invalid")

        # SGE gold HTML parsing
        day = next(data_core.business_days())
        html_doc = f"<table><tr><td>{day}</td><td>Au99.99</td><td>1</td><td>2</td><td>3</td><td>612.50</td></tr></table>"
        with patch.object(global_data, "read", return_value=html_doc.encode("utf-8")):
            q = global_data.gold()
            self.assertEqual(q["close"], 612.5)
            self.assertEqual(q["date"], str(day))

        # World Bank error/empty response guard
        with patch.object(economy, "get", return_value=[{"message": [{"id": "120"}]}]):
            with self.assertRaises(ValueError):
                economy.worldbank("BAD", "BAD")

        # Zillow rejects missing nationwide row
        with patch.object(economy, "rows", return_value=[{"RegionName": "New York"}]):
            with self.assertRaises(ValueError):
                economy.housing("rent")

    def test_securities_edgar_xxe_and_render(self):
        # EDGAR rejects DOCTYPE XML declarations
        with (
            patch.object(
                securities,
                "insider",
                return_value=[
                    {"accessionNumber": "0001-23-000001", "primaryDocument": "doc.xml"}
                ],
            ),
            patch.object(
                securities, "read", return_value=b"<!DOCTYPE foo><ownershipDocument/>"
            ),
        ):
            with self.assertRaises(ValueError):
                securities.trades("1045810")

        # recent() retries on 404 and succeeds on prior business day
        attempts = {"n": 0}

        def flaky(d):
            attempts["n"] += 1
            if attempts["n"] == 1:
                raise HTTPError("https://example.com", 404, "Not Found", {}, None)
            return [{"ok": True}]

        _, rows = securities.recent(flaky)
        self.assertEqual(rows, [{"ok": True}])
        self.assertEqual(attempts["n"], 2)

        # research.render formats stale flags, deltas, skipped, unavailable, divergences
        rendered = research.render(
            {
                "topic": "us_equities",
                "generated_at": "2026-02-01T00:00:00+00:00",
                "cards": [
                    {
                        "stale": True,
                        "summary_line": "SPY · 500 USD · Yahoo Finance · 2026-02-01",
                        "delta_7d": 5.5,
                        "delta_30d": -2.0,
                    }
                ],
                "skipped": ["cboe"],
                "unavailable": {"fear_greed.fear_greed_signal": "Timeout"},
                "divergences": ["SPY and QQQ moved in opposite directions over the past week."],
            }
        )
        self.assertIn("# Us Equities", rendered)
        self.assertIn("Older reading · SPY", rendered)
        self.assertIn("7d change +5.5", rendered)
        self.assertIn("30d change -2", rendered)
        self.assertIn("Disabled: cboe", rendered)
        self.assertIn("Unavailable: fear_greed.fear_greed_signal", rendered)
        self.assertIn("opposite directions", rendered)

    def test_mcp_http_and_protocol_guards(self):
        # JSON-RPC initialize, ping, notification, unknown method, invalid args
        init = local_mcp.dispatch(
            self.folder,
            bridge.history,
            {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}},
        )
        self.assertEqual(init["result"]["protocolVersion"], "2025-06-18")
        self.assertEqual(
            local_mcp.dispatch(self.folder, bridge.history, {"id": 2, "method": "ping"})[
                "result"
            ],
            {},
        )
        self.assertIsNone(
            local_mcp.dispatch(
                self.folder, bridge.history, {"method": "notifications/initialized"}
            )
        )
        self.assertEqual(
            local_mcp.dispatch(
                self.folder, bridge.history, {"id": 3, "method": "nope"}
            )["error"]["code"],
            -32601,
        )
        self.assertEqual(
            local_mcp.dispatch(
                self.folder,
                bridge.history,
                {
                    "id": 4,
                    "method": "tools/call",
                    "params": {"name": "edgeforager_list_topics", "arguments": {"bad": 1}},
                },
            )["error"]["code"],
            -32602,
        )

        # Loopback HTTP transport security checks on an ephemeral port
        server_holder = {}
        orig_http = local_mcp.HTTPServer

        class CapturingHTTPServer(orig_http):
            def __init__(self, addr, handler_cls):
                super().__init__(addr, handler_cls)
                server_holder["server"] = self

        with patch.object(local_mcp, "HTTPServer", CapturingHTTPServer):
            t = threading.Thread(
                target=local_mcp.serve,
                args=(self.folder, bridge.history, "http", "127.0.0.1", 0),
                daemon=True,
            )
            t.start()
            while "server" not in server_holder:
                pass
            srv = server_holder["server"]
            port = srv.server_port
            try:
                conn = HTTPConnection("127.0.0.1", port, timeout=3)
                body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "ping"}).encode()
                conn.request(
                    "POST",
                    "/mcp",
                    body=body,
                    headers={"Content-Type": "application/json", "Host": f"127.0.0.1:{port}"},
                )
                resp = conn.getresponse()
                self.assertEqual(resp.status, 200)
                self.assertEqual(json.loads(resp.read())["result"], {})

                # Reject GET (405)
                conn.request("GET", "/mcp", headers={"Host": f"127.0.0.1:{port}"})
                self.assertEqual(conn.getresponse().status, 405)
                conn.close()

                # Reject Origin header (403)
                conn = HTTPConnection("127.0.0.1", port, timeout=3)
                conn.request(
                    "POST",
                    "/mcp",
                    body=body,
                    headers={
                        "Content-Type": "application/json",
                        "Host": f"127.0.0.1:{port}",
                        "Origin": "https://evil.example",
                    },
                )
                self.assertEqual(conn.getresponse().status, 403)
                conn.close()

                # Reject wrong Content-Type (400)
                conn = HTTPConnection("127.0.0.1", port, timeout=3)
                conn.request(
                    "POST",
                    "/mcp",
                    body=body,
                    headers={"Content-Type": "text/plain", "Host": f"127.0.0.1:{port}"},
                )
                self.assertEqual(conn.getresponse().status, 400)
                conn.close()
            finally:
                srv.shutdown()
                t.join(timeout=3)


if __name__ == "__main__":
    unittest.main()
