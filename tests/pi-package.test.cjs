const { test } = require("node:test");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, readFileSync, rmSync } = require("node:fs");
const { join, resolve } = require("node:path");
const { tmpdir } = require("node:os");

test("Pi package exposes only the two reviewed runtime files and metadata", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "pi-package-test-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const root = resolve(__dirname, "..", "integrations");
  const [out] = JSON.parse(execFileSync(process.execPath, [join(root, "pi/pack.mjs")], { cwd }));
  const member = (name) => execFileSync("tar", ["-xOf", out.filename, "package/" + name], { cwd });
  assert.deepEqual(out.files.map((f) => f.path).sort(), [
    "LICENSE", "README.md", "desk.mjs", "package.json", "pi.mjs",
  ]);
  const pkg = JSON.parse(member("package.json"));
  assert.ok(pkg.keywords.includes("pi-package"));
  assert.deepEqual(pkg.pi.extensions, ["./pi.mjs"]);
  assert.equal(pkg.scripts, undefined);
  assert.equal(pkg.dependencies, undefined);
  for (const file of ["pi.mjs", "desk.mjs", "LICENSE"])
    assert.deepEqual(member(file), readFileSync(join(root, "agents", file)));
});
