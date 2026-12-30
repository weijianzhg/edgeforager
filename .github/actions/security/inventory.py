"""Build a CycloneDX 1.5 release inventory from pinned inputs, without installing them."""
import argparse
import hashlib
import json
import re
import tomllib
from pathlib import Path
from urllib.parse import quote


def purl(kind, name, version):
    if kind == "pypi":
        name = re.sub(r"[-_.]+", "-", name).lower()
    if not name or not version:
        raise ValueError("Missing package name or version")
    return f"pkg:{kind}/{quote(name, safe='/')}@{quote(version, safe='')}"


def packages(path):
    if path.name == "package-lock.json":
        for key, pkg in json.loads(path.read_bytes())["packages"].items():
            if key and not pkg.get("link"):
                yield "npm", pkg.get("name", key.split("node_modules/")[-1]), pkg["version"]
    else:
        for pkg in tomllib.loads(path.read_text(encoding="utf-8"))["package"]:
            source = pkg.get("source")
            if source and not (isinstance(source, dict) and "virtual" in source):
                kind = "cargo" if path.name == "Cargo.lock" else "pypi"
                yield kind, pkg["name"], pkg["version"]


def inventory(locks):
    result = {}
    for path in locks:
        rows = list(packages(path))
        if not rows:
            raise ValueError(f"No dependencies in {path}")
        for row in rows:
            result.setdefault(row, set()).add(path.as_posix())
    return result


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def build(name, version, rows, files):
    """Include the whole lock resolution, including alternate platform dependencies."""
    components = []
    for (kind, package, release), sources in sorted(rows.items()):
        components.append({
            "type": "library", "name": package, "version": release,
            "purl": purl(kind, package, release),
            "properties": [{"name": "inventory:source", "value": key} for key in sorted(sources)],
        })
    for path in sorted(files):
        if not path.stat().st_size:
            raise ValueError(f"Empty release file {path}")
        components.append({"type": "file", "name": path.name, "version": version,
                           "hashes": [{"alg": "SHA-256", "content": sha256(path)}]})
    return {
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {"component": {"type": "application", "name": name, "version": version}},
        "components": components,
    }


def write_bom(output, bom):
    output.write_text(json.dumps(bom, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"{output}: {len(bom['components'])} components")


def release(directory):
    package = tomllib.loads(Path("Cargo.toml").read_text())["package"]
    version = package["version"]
    assets = [directory / f"edgeforager-{target}" for target in
              ("linux-x64", "linux-arm64", "macos-arm64")]
    assets += [directory / f"edgeforager_{version}_{arch}.deb" for arch in ("amd64", "arm64")]
    rows = inventory([Path("Cargo.lock"), Path("market-alerts/ui/package-lock.json")])
    write_bom(directory / f"edgeforager-{version}.cdx.json",
              build(package["name"], version, rows, assets))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("dist", type=Path)
    release(parser.parse_args().dist)
