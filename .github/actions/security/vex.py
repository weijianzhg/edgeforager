"""Create and check version-scoped OpenVEX statements. These never disable CI checks."""
import argparse
import datetime
import json
import re
from pathlib import Path

CONTEXT = "https://openvex.dev/ns/v0.2.0"
PROJECT = "https://github.com/weijianzhg/edgeforager"
PRODUCT = "pkg:generic/edgeforager@"
REASONS = (
    "component_not_present",
    "vulnerable_code_not_present",
    "vulnerable_code_not_in_execute_path",
    "vulnerable_code_cannot_be_controlled_by_adversary",
    "inline_mitigations_already_exist",
)


def check(doc):
    if doc["@context"] != CONTEXT or not doc["@id"].startswith(PROJECT + "/"):
        raise ValueError("Wrong VEX context or project")
    if not doc["author"].strip() or type(doc["version"]) is not int or doc["version"] < 1:
        raise ValueError("Missing author or invalid document revision")
    if datetime.datetime.fromisoformat(doc["timestamp"]).tzinfo is None or not doc["statements"]:
        raise ValueError("Require a dated assessment with a time zone and at least one statement")
    for item in doc["statements"]:
        if not item["vulnerability"]["name"].strip() or item["status"] != "not_affected":
            raise ValueError("This register covers assessed non-impact only")
        if item["justification"] not in REASONS or not item["impact_statement"].strip():
            raise ValueError("Explain why the vulnerable component cannot affect this release")
        if not item["status_notes"].startswith("https://"):
            raise ValueError("Provide a public link to supporting evidence")
        product, = item["products"]
        component, = product["subcomponents"]
        if not re.fullmatch(re.escape(PRODUCT) + r"\d+\.\d+\.\d+(-[a-zA-Z0-9.-]+)?", product["@id"]):
            raise ValueError("Specify an exact product version")
        if not re.fullmatch(r"pkg:[a-z0-9]+/[^@\s*]+@[^@\s*]+", component["@id"]):
            raise ValueError("Specify the exact component purl from the SBOM")


def create(version, advisory, component, author, reason, impact, evidence):
    if not re.fullmatch(r"[A-Za-z0-9-]+", advisory):
        raise ValueError("Invalid advisory identifier")
    doc = {
        "@context": CONTEXT, "@id": f"{PROJECT}/security/vex/{version}/{advisory}",
        "author": author, "timestamp": datetime.datetime.now(datetime.UTC).isoformat(),
        "version": 1, "statements": [{
            "vulnerability": {"name": advisory},
            "products": [{"@id": PRODUCT + version, "subcomponents": [{"@id": component}]}],
            "status": "not_affected", "justification": reason,
            "impact_statement": impact, "status_notes": evidence,
        }],
    }
    check(doc)
    return doc


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("fields", nargs="*")
    args = parser.parse_args()
    if args.check:
        for path in sorted(Path("docs/vex").glob("*.json")):
            check(json.loads(path.read_bytes()))
    elif len(args.fields) == 7:
        document = create(*args.fields)
        path = Path("docs/vex") / f"{args.fields[0]}-{args.fields[1]}.json"
        with path.open("x", encoding="utf-8") as output:
            json.dump(document, output, indent=2)
            output.write("\n")
        print(path)
    else:
        parser.error("expected VERSION ADVISORY COMPONENT_PURL AUTHOR REASON IMPACT EVIDENCE_URL")
