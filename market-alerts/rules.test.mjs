import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { evaluate, detect, verify, ruleVersion } from "./rules.ts";
import { acceptedText, explainer } from "./explain.mjs";

const row = (id, prices) => ({ id, bars: prices.map((p, i) => ({ t: 5995100 + i, p })) });

test("a standalone price move requires 1.5%, paired moves can qualify at 1%", () => {
  const a = row("BTC", [100, 101.2]),
    b = row("ETH", [100, 101.1]);
  assert.equal(evaluate([a]).alerts.length, 0);
  assert.equal(evaluate([row("BTC", [100, 101.5])]).alerts.length, 1);
  assert.equal(evaluate([row("BTC", [100, 101.499999])]).alerts.length, 0);
  const [c] = detect([a, b]);
  assert.equal(c.kind, "Joint move");
  assert.ok(verify(c, [a, b]));
  assert.equal(evaluate([a, b]).alerts.length, 1);
  assert.equal(verify({ ...c, otherMove: 2 }, [a, b]), false);
  assert.equal(verify({ ...c, move: null }, [a, b]), false);
  b.bars.at(-1).p = 100;
  assert.equal(verify(c, [a, b]), false);
});

test("overlap keeps all qualifying windows, gaps never count as returns", () => {
  const a = row("BTC", [100, 100, 100, 102]);
  const r = evaluate([a]);
  assert.equal(r.alerts.length, 1);
  assert.equal(r.alerts[0].windows.length, 2);
  const c = r.candidates.find((v) => v.minutes === 15);
  assert.ok(verify(c, [a]));
  a.bars.splice(1, 1);
  assert.equal(verify(c, [a]), false);
  assert.equal(evaluate([a]).alerts[0].minutes, 5);
});

test("verify volume and spread ratios against the preceding hour", () => {
  for (const field of ["volume", "spread"]) {
    const a = row("AAPL", Array(13).fill(100));
    a.bars.forEach((b, i) => {
      b[field] = i === 12 ? 30 : 10;
    });
    const [c] = detect([a]);
    assert.equal(c[field], 3);
    assert.ok(verify(c, [a]));
    assert.equal(verify({ ...c, [field]: 4 }, [a]), false);
    a.bars.at(-1)[field] = 10;
    assert.equal(verify(c, [a]), false);
    a.bars.at(-1)[field] = 30;
    a.bars[1][field] = 0;
    assert.equal(verify(c, [a]), false);
  }
});

test("a changed second series invalidates the claimed correlation", () => {
  const a = row(
    "BTC",
    Array.from({ length: 25 }, (_, i) => 100 + (i % 2) * 0.2),
  );
  const b = row(
    "ETH",
    a.bars.map(({ p }, i) => (i <= 12 ? p : 200 - p)),
  );
  const [c] = detect([a, b]);
  assert.equal(c.transition, "reversal");
  assert.ok(verify(c, [a, b]));
  b.bars = structuredClone(a.bars);
  assert.equal(verify(c, [a, b]), false);
});

test("reject numeric commentary, unsupported causes and remote model hosts", () => {
  assert.equal(acceptedText("Volume exceeded the prior hour by 10 times.", { kind: "Volume" }), false);
  assert.equal(acceptedText("The price rose due to news of an acquisition.", { kind: "Price" }), false);
  assert.equal(
    acceptedText("Related markets fell together with rising volume.", { kind: "Joint move" }),
    false,
  );
  assert.throws(() => explainer("https://example.org", "test"));
});

test("replay ignores previous decisions, keeps ranking on a model outage and rejects invalid bars", (t) => {
  const dir = mkdtempSync(tmpdir() + "/market-alerts-");
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const input = dir + "/day.json";
  const snap = {
    version: ruleVersion,
    universe: ["BTC-USD"],
    intervalSeconds: 600,
    end: 5995101,
    rows: [row("BTC", [100, 102])],
  };
  const run = (...options) =>
    JSON.parse(
      execFileSync(
        process.execPath,
        [fileURLToPath(new URL("run.mjs", import.meta.url)), "--replay", input, ...options],
        { stdio: ["ignore", "pipe", "pipe"] },
      ),
    );
  writeFileSync(input, JSON.stringify(snap));
  const original = run();
  assert.equal(original.alerts.length, 1);
  writeFileSync(
    input,
    JSON.stringify({ ...original, alerts: [], reviews: [], explanations: {}, alertHash: "wrong" }),
  );
  const replay = run("--model", "test", "--url", "http://127.0.0.1:1/");
  assert.deepEqual(original, replay);
  snap.rows[0].bars[0].p = null;
  writeFileSync(input, JSON.stringify(snap));
  assert.throws(() => run());
});

test("a smaller hour move carries the verified volume that qualified it", () => {
  const a = row(
    "NG",
    Array.from({ length: 13 }, (_, i) => 100 + i / 10),
  );
  a.bars.forEach((bar, i) => {
    bar.volume = i === 12 ? 40 : 10;
  });
  const alert = evaluate([a]).alerts.find((s) => s.kind === "Price");
  assert.equal(alert.minutes, 60);
  assert.equal(alert.volume, 4);
  assert.ok(verify(alert, [a]));
  a.bars[12].volume = 11;
  assert.equal(evaluate([a]).alerts.length, 0);
});

test("an installed mandate respects its own pause and frequency in a shared profile", (t) => {
  const dir = mkdtempSync(tmpdir() + "/market-profile-");
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(
    dir + "/mandates.json",
    JSON.stringify([
      { name: "other", enabled: true, settings: { stocks: ["IBM"], interval: 300 } },
      { name: "selected", enabled: false, settings: { stocks: ["MSFT"], interval: 900 } },
    ]),
  );
  const result = JSON.parse(
    execFileSync(
      process.execPath,
      [fileURLToPath(new URL("run.mjs", import.meta.url)), "--installed", "selected"],
      {
        env: { ...process.env, EDGEFORAGER_HOME: dir, EDGEFORAGER_BIN: "must-not-run" },
        stdio: ["ignore", "pipe", "pipe"],
      },
    ),
  );
  assert.equal(result.status, "paused");
  assert.equal(result.intervalSeconds, 900);
  assert.deepEqual(result.universe, ["MSFT"]);
  assert.deepEqual(result.alerts, []);
});

test("only qualitative observations reach the model and rejected text gets one retry", async (t) => {
  const card = evaluate([row("BTC", [100, 102])]).alerts[0];
  const generate = explainer("http://localhost:18291/v1/chat/completions", "test");
  const prompts = [];
  t.mock.method(globalThis, "fetch", async (url, init) => {
    const { messages } = JSON.parse(init.body);
    assert.equal(messages.length, 2);
    assert.doesNotMatch(messages[1].content, /BTC|\d/);
    prompts.push(messages[0].content);
    const content =
      prompts.length === 2
        ? "The sharp price increase needs corroboration before assuming a trend."
        : "The price rose 99% after news.";
    return Response.json({ choices: [{ finish_reason: "stop", message: { content } }] });
  });
  const note = await generate(card, []);
  assert.equal(note.model, "test");
  assert.notEqual(prompts[0], prompts[1]);
  assert.equal(await generate(card, []), null);
  assert.equal(prompts.length, 4);
});
