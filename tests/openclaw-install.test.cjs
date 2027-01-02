const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { spawnSync } = require("node:child_process");

// Exercise only the OpenClaw block. No host commands or network access.
const script = fs.readFileSync(require.resolve("../deploy/ec2/prepare-ubuntu.sh"), "utf8");
const block = script.match(/^openclaw_version=.+?\n(?=if ! command -v openshell )/ms)[0];
const target = "OpenClaw 2026.12.27";
function prepare(current, { preview = false, installed = target } = {}) {
  const mocks = `
    node() { :; }
    version() { [[ "$1" == --version ]] && echo "$current"; }
    if [[ -n "$current" ]]; then openclaw() { version "$@"; }; fi
    npm() {
      echo "$@"
      current=$installed
      openclaw() { version "$@"; }
    }
  `;
  return spawnSync("/bin/bash", ["-euc", mocks + block], {
    encoding: "utf8",
    env: { PATH: "/nonexistent", HOME: "/fixture", current, installed, preview: Number(preview) },
  });
}

test("full EC2 setup installs or upgrades to the exact release", () => {
  for (const current of ["", "OpenClaw 2026.12.22", "OpenClaw 2026.12.26", target + "-beta.1"]) {
    const result = prepare(current);
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /^install --prefix \/fixture\/\.local -g openclaw@2026\.12\.27 /);
  }
});

test("EC2 preview and matching installations skip npm", () => {
  for (const result of [prepare("", { preview: true }), prepare(target), prepare(target + " (abcdef1)")]) {
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout, "");
  }
});

test("EC2 setup fails if the installed CLI still reports the wrong version", () => {
  const result = prepare("", { installed: "OpenClaw 2026.12.22" });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Expected OpenClaw/);
});
