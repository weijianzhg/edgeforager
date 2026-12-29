import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createServer } from "node:http";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { assess, localReviewer, review } from "../attention/review.mjs";
import { ruleVersion } from "./rules.ts";
import { compare } from "./compare.mjs";
import { completedBars } from "./market-data.mjs";
import { observations, reviewMarket } from "./review.mjs";

const evidence = {
  rows: {
    station: { wind: 11, rain: 0, gust: 22 },
    satellite: { cloud: true, ice: false, fog: false },
  },
};
test("a mandate can select non-market evidence, with only cited values surviving", async () => {
  const ask = async (_, input) => {
    assert.deepEqual(input.evidence, evidence);
    return {
      alert:
        input.mandate === "Wind"
          ? [
              ["station.wind", "station.wind"],
              ["station.wind", "station.gust", "satellite.cloud", "satellite.ice", "satellite.fog"],
              ["station.madeUp"],
            ]
          : [],
      watch: [["station.wind"], ["station.wind", "satellite.cloud"]],
      text: "untrusted prose",
    };
  };
  const result = await assess("Wind", evidence, ask);
  assert.deepEqual(result, {
    alert: [
      [{ subject: "station", field: "wind", value: 11 }],
      [
        { subject: "station", field: "wind", value: 11 },
        { subject: "station", field: "gust", value: 22 },
        { subject: "satellite", field: "cloud", value: true },
        { subject: "satellite", field: "ice", value: false },
        { subject: "satellite", field: "fog", value: false },
      ],
    ],
    watch: [
      [
        { subject: "station", field: "wind", value: 11 },
        { subject: "satellite", field: "cloud", value: true },
      ],
    ],
    invalid: 2,
    reviewed: 2,
  });
  assert.equal((await assess("Rain", evidence, ask)).alert.length, 0);
});

test("invalid replies cannot invent a finding or use non-loopback endpoints", async () => {
  for (const bad of [{ alert: "nope", watch: [] }, { alert: [], watch: null }]) {
    await assert.rejects(
      review("Wind", evidence, async () => bad),
      /Invalid findings/,
    );
  }
  for (const url of [
    "https://example.com",
    "http://127.0.0.1.example.com",
    "http://key@localhost",
    "http://localhost/?token=bad",
    "http://localhost/#fragment",
  ])
    assert.throws(() => localReviewer("x", url), /loopback/);
});

test("worker input cannot enable, redirect or configure a model request", async (t) => {
  const requests = [];
  const server = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    requests.push([req.url, JSON.parse(body)]);
    res.end(
      JSON.stringify({
        choices: [{ finish_reason: "stop", message: { content: '{"alert":[],"watch":[]}' } }],
      }),
    );
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());
  const base = "http://127.0.0.1:" + server.address().port;
  const reviewer = { model: "injected", url: base + "/injected" };
  const worker = fileURLToPath(new URL("../rust/decisions/market-notes.cjs", import.meta.url));
  function run(input, env = {}) {
    return new Promise((resolve, reject) => {
      const child = execFile(process.execPath, [worker], { env, timeout: 5000 }, (err, out) =>
        err ? reject(err) : resolve(out),
      );
      child.stdin.end(JSON.stringify(input));
    });
  }
  const snapshot = { ...scan(), version: ruleVersion };
  await run({ reviewer, before: snapshot, scan: snapshot });
  assert.equal(requests.length, 0);
  const env = { EDGEFORAGER_REVIEW_MODEL: "trusted", EDGEFORAGER_REVIEW_URL: base + "/trusted" };
  await run({ reviewer, mandate: "Wind", evidence: { ...evidence, extra: "private" } }, env);
  assert.equal(requests.length, 1);
  const [[path, body]] = requests;
  assert.equal(path, "/trusted");
  assert.equal(body.model, "trusted");
  assert.deepEqual(JSON.parse(body.messages[1].content), { mandate: "Wind", evidence });
  await assert.rejects(run({ mandate: { private: "extra" }, evidence }, env));
  await assert.rejects(run({ mandate: "é".repeat(2049), evidence }, env));
  assert.equal(requests.length, 1);
});

const end = Date.parse("2026-12-29T15:45Z") / 300000;
const scan = (t = end) => ({
  end: t,
  universe: ["DOGE-USD"],
  rows: [{ id: "DOGE", bars: Array.from({ length: 5 }, (_, i) => ({ t: t - 4 + i, p: 100 + i / 100 })) }],
});
const select = async () => ({ alert: [["DOGE.p5"]], watch: [["DOGE.p15"]] });

test("review includes small moves, no future observations, no bridging gaps", () => {
  const s = scan();
  assert.equal(observations(s, end - 1).rows.DOGE.price, 100.03);
  s.rows[0].bars.splice(3, 1);
  const { DOGE } = observations(s).rows;
  assert.equal(DOGE.p5, undefined);
  assert.equal(DOGE.p15, undefined);
  assert.equal(observations(s, end - 1).rows.DOGE, undefined);
});

test("same-time context uses earlier dates only and adds no extra retained bars", () => {
  const m = { group: "Stocks", id: "ABC" };
  const key = (t) => new Date((t - 1) * 300000).toISOString();
  const volumes = {
    [key(end + 288)]: 9999,
    [key(end)]: 500,
    [key(end - 288)]: 100,
    [key(end - 4 * 288)]: 200,
  };
  const prices = Object.fromEntries(Object.keys(volumes).map((k) => [k, 12]));
  const data = { symbol: "ABC", market_time: end * 300, volumes, prices };
  const bars = completedBars(m, data, end, true);
  assert.equal(bars.length, 1);
  assert.deepEqual(bars[0].slot, { median: 150, count: 2 });
  assert.equal(completedBars(m, data, end)[0].slot, undefined);
  const { ABC } = observations({ end, universe: ["ABC"], rows: [{ id: "ABC", bars }] }).rows;
  assert.equal(ABC.slot, 3.333);
  assert.equal(ABC.hour, undefined);
});

test("first review and restarts are quiet, fresh confirmed items send once, updates evolve", async () => {
  const mandate = "Track small moves";
  const first = await reviewMarket({ mandate, scan: scan(end - 1) }, async () => ({ alert: [], watch: [] }));
  assert.deepEqual(first.items, []);
  const next = await reviewMarket(
    { mandate, before: scan(end - 1), scan: scan(), history: first.scans },
    select,
  );
  assert.equal(next.items.length, 1);
  assert.match(next.items[0].line, /DOGE 5m \+0.01%/);
  assert.doesNotMatch(next.items[0].line, /15m/);
  const repeat = await reviewMarket(
    { mandate, before: scan(), scan: scan(), history: next.scans },
    assert.fail,
  );
  assert.equal(repeat.items.length, 0);
  const update = await reviewMarket(
    { mandate, before: scan(), scan: scan(end + 1), history: next.scans },
    select,
  );
  assert.equal(update.total, 1);
  assert.equal(update.items.length, 0);
  const quiet = await reviewMarket({ mandate, before: scan(end - 1), scan: scan() }, async () => ({
    alert: [],
    watch: [["DOGE.p15"]],
  }));
  assert.equal(quiet.total, 0);
  assert.deepEqual((await reviewMarket({ mandate, scan: scan() }, select)).items, []);
});

test("replay compares consolidated cards on the same instrument and close", () => {
  const s = scan();
  s.rows[0].bars.at(-1).p = 105;
  const decisions = Array.from({ length: 288 }, (_, i) => ({
    end: end - 287 + i,
    alert: i >= 286 ? [["DOGE.p5"]] : [],
    watch: [],
  }));
  const { summary } = compare(s, decisions);
  assert.equal(summary.confirmed, 2);
  assert.equal(summary.aiAlerts, 1);
  assert.equal(summary.aiMatched, 1);
  assert.equal(summary.aiCloses, 2);
  assert.equal(summary.ruleCloses, 1);
  assert.equal(summary.ruleCardsWithAiGrouping, 1);
  assert.equal(summary.ruleCardsMatched, 1);
  decisions.pop();
  assert.throws(() => compare(s, decisions), /Incomplete/);
});
