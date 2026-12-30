"""Fail closed on incomplete scans. Only public package coordinates go to OSV."""
import json
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

from inventory import inventory

ECOSYSTEM = {"npm": "npm", "cargo": "crates.io", "pypi": "PyPI"}


def query(batch):
    request = urllib.request.Request(
        "https://api.osv.dev/v1/querybatch", json.dumps({"queries": batch}).encode(),
        {"Content-Type": "application/json", "User-Agent": "release-inventory/1"},
    )
    for attempt in range(3):
        try:
            with urllib.request.urlopen(request, timeout=45) as response:
                return json.load(response)["results"]
        except (urllib.error.URLError, TimeoutError):
            if attempt == 2:
                raise
            time.sleep(2 ** attempt)


def malware(rows, lookup=query):
    queries = [{"package": {"name": name, "ecosystem": ECOSYSTEM[kind]}, "version": version}
               for kind, name, version in sorted(rows) if kind in ECOSYSTEM]
    for start in range(0, len(queries), 200):
        batch = queries[start:start + 200]
        while batch:
            more = []
            for item, result in zip(batch, lookup(batch), strict=True):
                for alert in result.get("vulns", []):
                    if alert["id"].startswith("MAL-"):
                        raise ValueError(f"Malicious package: {item['package']} {alert['id']}")
                if token := result.get("next_page_token"):
                    if token == item.get("page_token"):
                        raise ValueError("OSV pagination stalled")
                    more.append(dict(item, page_token=token))
            batch = more
    print(f"Checked {len(queries)} public package versions for OSV malware records")


def evaluate(report, locks):
    blocked = []
    scanned = set()
    for result in report["Results"]:
        if result.get("Packages"):
            scanned.add(Path(result["Target"]))
        for finding in result.get("Vulnerabilities", []):
            severity = finding["Severity"]
            advisory = finding["VulnerabilityID"]
            print(result["Target"], finding["PkgName"], advisory, severity)
            if severity in ("HIGH", "CRITICAL") or advisory.startswith("MAL-"):
                blocked.append(advisory)
        for licence in result.get("Licenses", []):
            severity = licence["Severity"]
            if severity in ("UNKNOWN", "HIGH", "CRITICAL"):
                print(result["Target"], licence.get("PkgName"), licence["Name"], severity)
            if severity == "CRITICAL":
                blocked.append(licence["Name"])
    if missing := set(locks) - scanned:
        raise ValueError(f"Missing dependency scan: {missing}")
    if blocked:
        raise ValueError(f"Policy violations: {sorted(set(blocked))}")


def main(report):
    tracked = subprocess.check_output(
        ["git", "ls-files", "-z", "*Cargo.lock", "*uv.lock", "*package-lock.json"]
    ).decode().split("\0")
    locks = [Path(p) for p in tracked if p]
    if not locks:
        raise ValueError("No tracked lockfiles")
    rows = inventory(locks)
    malware(rows)
    evaluate(json.loads(report.read_bytes()), locks)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
