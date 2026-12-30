import json
import tempfile
import unittest
from pathlib import Path

from gate import evaluate, malware
from inventory import build, inventory, purl


class PolicyTest(unittest.TestCase):
    def test_incomplete_scan_fails(self):
        with self.assertRaises(ValueError):
            evaluate({"Results": []}, [Path("uv.lock")])

    def test_policy_thresholds(self):
        lock = Path("Cargo.lock")
        result = {"Target": str(lock), "Packages": [{"Name": "example"}]}
        report = {"Results": [result]}
        for level in ("MEDIUM", "HIGH", "CRITICAL"):
            result["Vulnerabilities"] = [{"Severity": level, "PkgName": "fixture",
                                          "VulnerabilityID": "TEST-1"}]
            if level == "MEDIUM":
                evaluate(report, [lock])
            else:
                with self.assertRaisesRegex(ValueError, "TEST-1"):
                    evaluate(report, [lock])
        result["Vulnerabilities"] = []
        result["Licenses"] = [{"Name": "prohibited", "Severity": "CRITICAL"}]
        with self.assertRaisesRegex(ValueError, "prohibited"):
            evaluate(report, [lock])

    def test_malware_pagination_and_incomplete_response(self):
        rows = [("npm", "fixture", "1.0")]
        with self.assertRaises(ValueError):
            malware(rows, lambda batch: [])
        pages = iter([[{"next_page_token": "second"}], [{"vulns": [{"id": "MAL-test"}]}]])
        with self.assertRaisesRegex(ValueError, "MAL-test"):
            malware(rows, lambda batch: next(pages))

    def test_inventory_and_asset_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            lock = Path(tmp) / "package-lock.json"
            lock.write_text(json.dumps({"packages": {"": {}, "node_modules/@org/lib": {"version": "1.2"}}}))
            rows = inventory([lock])
            asset = Path(tmp) / "test.bin"
            with self.assertRaises(FileNotFoundError):
                build("demo", "1", rows, [asset])
            asset.write_bytes(b"abc")
            bom = build("demo", "1", rows, [asset])
            self.assertEqual(bom["components"][0]["purl"], "pkg:npm/%40org/lib@1.2")
            self.assertEqual(bom["components"][1]["hashes"][0]["content"],
                             "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
            self.assertEqual(purl("pypi", "Test_Lib", "1+cpu"), "pkg:pypi/test-lib@1%2Bcpu")


if __name__ == "__main__":
    unittest.main()
