"""Run with python3 -B -m unittest in this directory."""

import io
import json
import sqlite3
import tempfile
import unittest
from contextlib import closing, redirect_stdout
from pathlib import Path
from unittest.mock import patch
from zipfile import ZipFile

import bridge
import data_core
import economy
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


if __name__ == "__main__":
    unittest.main()
