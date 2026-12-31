// Stage only the released Pi runtime. Never publish from this script.
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";

const source = new URL("../agents/", import.meta.url);
const { version, license, repository, pi } = JSON.parse(
  readFileSync(new URL("package.json", source), "utf8"),
);
const readme = readFileSync(new URL("README.md", import.meta.url), "utf8");
if (!readme.includes("npm:edgeforager@" + version) || !readme.includes("releases/tag/v" + version))
  throw Error("Update the Pi instructions for this release first.");
const staging = mkdtempSync(join(tmpdir(), "edgeforager-pi-"));
try {
  const files = ["pi.mjs", "desk.mjs"];
  for (const f of [...files, "LICENSE"])
    copyFileSync(new URL(f, source), join(staging, f));
  writeFileSync(join(staging, "README.md"), readme);
  writeFileSync(join(staging, "package.json"), JSON.stringify({
    name: "edgeforager", version, license, type: "module",
    description: "Ask Pi to monitor market data on a schedule and receive research alerts in the same private session. Requires the EdgeForager CLI.",
    keywords: ["pi-package", "pi-extension", "market-data", "finance", "research", "price-alerts"],
    repository, homepage: "https://github.com/weijianzhg/edgeforager/blob/main/docs/agent-workflows.md",
    files, pi,
  }, null, 2) + "\n");
  execFileSync("npm", ["pack", "--ignore-scripts", "--json", "--pack-destination", process.cwd()],
    { cwd: staging, stdio: "inherit" });
} finally {
  rmSync(staging, { recursive: true, force: true });
}
