const { test } = require("node:test");
const assert = require("node:assert/strict");
const { setTimeout: delay } = require("node:timers/promises");

test("model tools can preview and inspect but cannot choose a destination or activate", async () => {
  const { tools, control } = await import("../integrations/agents/desk.mjs");
  const calls = [];
  const fake = async (cmd) => {
    calls.push(cmd);
    return { draft: cmd.draft, code: "123456abcd", notes: [] };
  };
  const available = tools(fake);
  assert.deepEqual(
    available.map((t) => t.name),
    ["edgeforager_preview", "edgeforager_status"],
  );
  const preview = available[0];
  const input = {
    name: "Gap",
    source: "yahoo",
    stocks: ["NVDA"],
    benchmark: "QQQ",
    trails_bps: 200,
    interval_seconds: 900,
  };
  await preview.execute("test", {
    ...input,
    scope: "alternate",
    action: "start",
    target: "external",
  });
  assert.equal(calls[0].action, "preview");
  assert.equal(calls[0].draft.trails_bps, 200);
  assert.equal(calls[0].draft.interval_seconds, 900);
  assert.equal(calls[0].draft.feeds.benchmark, "QQQ");
  assert.doesNotMatch(JSON.stringify(calls), /alternate|external/);
  await assert.rejects(
    preview.execute("test", { ...input, source: "unavailable" }),
  );
  await assert.rejects(
    preview.execute("test", { ...input, source: "prediction_prices" }),
  );
  await control(fake, "start 123456abcd extra");
  assert.equal(calls.length, 1);
});

test("failed delivery stays pending, failed acknowledgement does not duplicate an alert", async () => {
  const { listen } = await import("../integrations/agents/desk.mjs");
  let attempts = 0,
    acks = 0,
    failures = 0;
  const call = async (cmd) => {
    if (cmd.action === "next")
      return acks === 2
        ? {}
        : { event: { id: "a".repeat(64), time: 1700000000, message: "test" } };
    assert.equal(cmd.action, "ack");
    assert.equal(attempts, 2);
    if (++acks === 1) throw Error("ack unavailable");
  };
  const close = listen(
    call,
    async () => {
      if (++attempts === 1) throw Error("client offline");
    },
    () => failures++,
    5,
  );
  try {
    for (let i = 0; i < 100 && acks < 2; i++) await delay(10);
    assert.deepEqual(
      { attempts, acks, failures },
      { attempts: 2, acks: 2, failures: 2 },
    );
  } finally {
    close();
  }
});

test("a fresh Pi listener acknowledges saved findings and shows new IDs even with identical text", async (t) => {
  const { mkdtempSync, rmSync } = require("node:fs");
  const { join } = require("node:path");
  const { tmpdir } = require("node:os");
  const { setImmediate: flush } = require("node:timers/promises");
  const { registerPi } = await import("../integrations/agents/pi.mjs");
  const profile = mkdtempSync(join(tmpdir(), "edgeforager-pi-"));
  t.after(() => rmSync(profile, { recursive: true, force: true }));
  t.mock.timers.enable({ apis: ["setInterval"] });

  // Even the shortened ID displayed in the message is identical.
  const a = "a".repeat(64);
  const b = "a".repeat(63) + "b";
  const pending = [a, b];
  let reads = 0;
  const acks = [];
  const messages = [];
  const handlers = {};
  const pi = {
    on: (name, handler) => (handlers[name] = handler),
    registerTool() {},
    registerCommand() {},
    sendMessage: (message) => messages.push(message),
  };
  const ctx = {
    sessionManager: {
      getSessionId: () => "resumed",
      getBranch: () => [{ type: "custom_message", details: { eventId: a } }],
    },
    ui: { notify: assert.fail },
  };
  const env = { EDGEFORAGER_HOME: profile, EDGEFORAGER_BIN: join(profile, "ef") };
  registerPi(pi, env, (_binary, home, host, session) => {
    assert.deepEqual([home, host, session], [profile, "pi", "resumed"]);
    return async (cmd) => {
      if (cmd.action === "next") {
        reads++;
        return { event: { id: pending[0], time: 1700000000, message: "test" } };
      }
      assert.deepEqual(cmd, { action: "ack", id: pending[0] });
      acks.push(pending.shift());
    };
  });

  await handlers.session_start({}, ctx);
  try {
    await flush();
    assert.deepEqual(messages, []);
    assert.deepEqual(acks, [a]);

    t.mock.timers.runAll();
    await flush();
    assert.equal(messages.length, 1);
    assert.equal(messages[0].display, true);
    assert.equal(messages[0].details.eventId, b);
    assert.deepEqual(acks, [a, b]);
  } finally {
    await handlers.session_shutdown();
  }
  t.mock.timers.runAll();
  assert.equal(reads, 2);
});

test("an in-flight read cannot post into the next session", async () => {
  const { listen } = await import("../integrations/agents/desk.mjs");
  let deliver = 0,
    finish;
  const stop = listen(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
    () => deliver++,
    assert.fail,
  );
  stop();
  finish({ event: { id: "test", time: 1700000000, message: "test" } });
  await delay(5);
  assert.equal(deliver, 0);
});

test("OpenClaw tools and commands are scoped to the configured private conversation", async () => {
  const { default: plugin } = await import("../integrations/agents/index.mjs");
  const factories = [];
  let command;
  const sessionKey = "agent:main:edgeforager";
  plugin.register({
    pluginConfig: { sessionKey, binary: "/bin/false", profile: "/tmp/unused" },
    registerTool: (t) => factories.push(t),
    registerCommand: (c) => (command = c),
    registerService() {},
  });
  for (const factory of factories) {
    assert.equal(factory({ sessionKey: "agent:main:other" }), null);
    assert.equal(factory({ sessionKey, backgroundRun: {} }), null);
    assert.ok(factory({ sessionKey }));
  }
  for (const ctx of [
    { sessionKey, isAuthorizedSender: false },
    { sessionKey: "agent:main:other", isAuthorizedSender: true },
  ])
    assert.match(
      (await command.handler(ctx)).text,
      /private research conversation/,
    );
});

test("the native plugin tarball includes only the reviewed runtime and assets", () => {
  const { execFileSync } = require("node:child_process");
  const { readFileSync } = require("node:fs");
  const { resolve } = require("node:path");
  const cwd = resolve(__dirname, "../integrations/agents");
  const pkg = require("../integrations/agents/package.json");
  const manifest = require("../integrations/agents/openclaw.plugin.json");
  assert.equal(pkg.name, "@weijianzhg/" + manifest.id);
  assert.ok(pkg.openclaw.compat.pluginApi);
  assert.ok(pkg.openclaw.build.openclawVersion);
  assert.deepEqual(pkg.openclaw.extensions, ["./index.mjs"]);
  assert.deepEqual(pkg.pi.extensions, ["./pi.mjs"]);
  const [archive] = JSON.parse(
    execFileSync(
      "npm",
      ["pack", "--dry-run", "--ignore-scripts", "--offline", "--json"],
      { cwd, encoding: "utf8" },
    ),
  );
  assert.deepEqual(archive.files.map((f) => f.path).sort(), [
    "LICENSE",
    "README.md",
    "assets/icon.png",
    "desk.mjs",
    "index.mjs",
    "openclaw.plugin.json",
    "package.json",
    "pi.mjs",
  ]);
  const icon = readFileSync(resolve(cwd, "assets/icon.png"));
  assert.ok(icon.length <= 512 * 1024);
  assert.equal(icon.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
});
