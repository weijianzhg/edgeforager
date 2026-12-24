"""Run with uv run --frozen --extra options python -B -m unittest in this directory."""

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
from digital_oracle import catalog, snapshots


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
        expected = """polymarket kalshi yahoo yfinance deribit treasury cftc coingecko edgar
        bis worldbank fear_greed eastmoney web fred cboe nyfed fiscal_data hyperliquid
        defillama gpu_spot china_macro finra fed_funds openrouter gpu_cloud crypto_oi
        defi_yields btc_mining sge_gold china_futures real_assets zillow forecast_crowd"""
        providers = self.query("providers")["providers"]
        self.assertCountEqual([p["id"] for p in providers], expected.split())
        for item in providers:
            self.assertTrue(item["status"].startswith("ready"), item)
            entry = catalog.resolve_provider(item["id"])
            self.assertCountEqual(item["actions"], catalog.list_actions(entry))
            self.assertTrue(self.query("providers", item["id"])["actions"])
        self.assertEqual(len(snapshots.list_topics()), 9)
        self.assertFalse(list(self.folder.iterdir()))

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
        with patch.object(bridge.mcp, "serve_stdio") as serve:
            bridge.run(self.folder, ["mcp"])
            tools = serve.call_args.args[0].tools
            self.assertEqual(len(tools.definitions()), 6)
            self.assertFalse(tools.config.allow_web_fetch)
            self.assertFalse(tools.call("oracle_history", {"action": "status"})[1])

    def test_bis_backup(self):
        buf = io.BytesIO()
        with ZipFile(buf, "w") as z:
            z.writestr(
                "WS_CBPOL_csv_flat.csv",
                "FREQ:Frequency,REF_AREA,OBS_VALUE,TIME_PERIOD\nD,US,4,2026-01-01\nM: Monthly,GB,3,2026-02\nM,US,1,2020-02\nM,US: United States,2,2026-02\n",
            )
        out = bridge.bis_bulk(
            buf, "WS_CBPOL", {"FREQ": {"M"}, "REF_AREA": {"US"}}, 2024
        )
        self.assertEqual(
            out.splitlines(), ["REF_AREA,TIME_PERIOD,OBS_VALUE", "US,2026-02,2"]
        )


if __name__ == "__main__":
    unittest.main()
