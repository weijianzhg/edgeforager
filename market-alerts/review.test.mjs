import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { ruleVersion } from "./rules.ts";
import { compare } from "./compare.mjs";
import { completedBars } from "./market-data.mjs";
import {
  alertText,
  assess,
  localReviewer,
  observations,
  planCommunication,
  recentAlerts,
  review,
  reviewMarket,
} from "./review.mjs";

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
  for (const bad of [
    { alert: "nope", watch: [] },
    { alert: [], watch: null },
  ]) {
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

test("local replay gives citations room and rejects a cut-off reply even with valid JSON", async (t) => {
  const ask = localReviewer("test");
  const draft = { alert: [["station.wind"]], watch: [] };
  let finish = "stop";
  t.mock.method(globalThis, "fetch", async (_, init) => {
    const body = JSON.parse(init.body);
    assert.equal(body.max_tokens, 2048);
    assert.equal(body.chat_template_kwargs.enable_thinking, false);
    assert.equal(body.reasoning_effort, "none");
    assert.equal(body.reasoning_budget_tokens, 128);
    assert.equal(body.response_format.type, "json_object");
    return Response.json({
      choices: [{ finish_reason: finish, message: { content: JSON.stringify(draft) } }],
    });
  });
  assert.deepEqual(await ask("Review", evidence), draft);
  finish = "length";
  await assert.rejects(ask("Review", evidence), /Incomplete local review/);
});

test("embedded worker prepares and applies reviews offline without network access", async () => {
  const worker = fileURLToPath(new URL("../rust/decisions/market-notes.cjs", import.meta.url));
  function run(input) {
    return new Promise((resolve, reject) => {
      const child = execFile(process.execPath, [worker], { env: {}, timeout: 5000 }, (err, out) =>
        err ? reject(err) : resolve(JSON.parse(out)),
      );
      child.stdin.end(JSON.stringify(input));
    });
  }
  const before = { ...scan(end - 1), version: ruleVersion };
  const current = { ...scan(), version: ruleVersion };
  const prepared = await run({ mode: "prepare", before, scan: current });
  assert.equal(prepared.pending.length, 1);
  assert.equal(prepared.pending[0].t, end);
  assert.ok(typeof prepared.prompt === "string" && prepared.prompt.length > 0);
  const applied = await run({
    mode: "apply",
    before,
    scan: current,
    history: [],
    responses: {
      [String(end)]: { alert: [["DOGE.p5"], ["DOGE.madeUp"]], watch: [["DOGE.p15"]], note: "untrusted" },
    },
  });
  assert.equal(applied.total, 1);
  assert.equal(applied.items.length, 1);
  assert.match(applied.items[0].line, /DOGE 5m price change \+0.01%/);
  assert.equal(applied.scans[0].invalid, 1);
  await assert.rejects(run({ mode: "apply", before, scan: current, history: [], responses: {} }));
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
  assert.deepEqual(next.alerts, next.items);
  assert.match(next.items[0].line, /DOGE 5m price change \+0.01%/);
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
  assert.equal(update.alerts[0].t, end + 1);
  assert.equal(update.items.length, 0);
  const quiet = await reviewMarket({ mandate, before: scan(end - 1), scan: scan() }, async () => ({
    alert: [],
    watch: [["DOGE.p15"]],
  }));
  assert.equal(quiet.total, 0);
  assert.deepEqual(quiet.alerts, []);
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

test("invalid citation types and reordered duplicates leave valid findings intact", async () => {
  const result = await review("Wind", evidence, async () => ({
    alert: [[{ toString: null }], ["station.wind", "station.gust"]],
    watch: [["station.gust", "station.wind"], ["satellite.cloud"]],
  }));
  assert.deepEqual(result, {
    alert: [["station.wind", "station.gust"]],
    watch: [["satellite.cloud"]],
    invalid: 2,
  });
});

test("a delayed close can cite an aligned peer without using its newer bar", async () => {
  const pair = (t) => ({
    ...scan(),
    universe: ["DOGE-USD", "BTC-USD"],
    rows: [scan(t).rows[0], { ...scan().rows[0], id: "BTC" }],
  });
  const result = await reviewMarket(
    { mandate: "Pairs", before: pair(end - 2), scan: pair(end - 1) },
    async (_, input) => {
      assert.equal(input.evidence.rows.BTC.price, 100.03);
      return { alert: [["DOGE.p5", "BTC.price"]], watch: [] };
    },
  );
  assert.equal(result.items.length, 1);
  assert.equal(result.items[0].t, end - 1);
});

test("Findings separates the headline and individual signal comparisons", () => {
  const line = alertText(246, [
    { subject: "NG", field: "hour", value: 0.498 },
    { subject: "NG", field: "slot", value: 1.781 },
    { subject: "CL", field: "corr_NG", value: [-0.232, -0.262] },
  ]);
  assert.deepEqual(line.split("\n"), [
    "20:30 UTC · CL · NG",
    "NG 5m volume vs prior hour’s 5m mean 0.498× (50.2% below)",
    "NG 5m volume vs same UTC interval median in prior sessions 1.781× (78.1% above)",
    "CL / NG return correlation (prior hour → latest hour) -0.232 → -0.262 · stronger link",
  ]);
});

test("agent derives a communication plan, drafts ready-to-send messages, and a reviewer agent adjusts them", async () => {
  const mandate = "Track active moves in DOGE and share concise market commentary.";
  const plan = await planCommunication(mandate, scan(), async (system, input) => {
    assert.match(system, /communication plan/i);
    assert.equal(input.mandate, mandate);
    assert.equal(input.context.markets[0].id, "DOGE");
    return {
      focus: "Interrupt on active DOGE momentum shifts.",
      style: "Lead with the price move and add one concise sentence of market commentary.",
      noise: "Stay quiet on flat or stalled bars.",
      cadence: "Avoid repeating an alert unless the move accelerates or reverses.",
    };
  });
  assert.equal(plan.focus, "Interrupt on active DOGE momentum shifts.");
  assert.equal(plan.cadence, "Avoid repeating an alert unless the move accelerates or reverses.");

  const first = await reviewMarket(
    { mandate, communicationPlan: plan, before: scan(end - 1), scan: scan(), history: [] },
    async (_, input) => {
      assert.deepEqual(input.communication_plan, plan);
      assert.equal(input.recent_alerts, undefined);
      return {
        alert: [
          {
            facts: ["DOGE.p5"],
            headline: "DOGE jumped +1% in 5 bars",
            message: "DOGE jumped +1% over 5 bars; momentum just turned positive.",
          },
        ],
        watch: [
          {
            facts: ["DOGE.p15"],
            message: "https://evil.example/drop-me",
          },
        ],
      };
    },
    async (system, input) => {
      assert.match(system, /independent alert reviewer/i);
      assert.equal(input.drafted_alerts.length, 1);
      // Reviewer corrects the misstated percentage and unit against raw evidence.
      return {
        alert: [
          {
            facts: ["DOGE.p5"],
            headline: "DOGE ticks up +0.01% in 5m",
            message: "DOGE rose +0.01% over the last 5 minutes; momentum just turned positive, watch for follow-through.",
          },
        ],
      };
    },
  );
  assert.equal(first.items.length, 1);
  assert.equal(first.items[0].headline, "DOGE ticks up +0.01% in 5m");
  // Delivered alert uses the reviewer-approved message directly without code-formatted fact dumps.
  assert.equal(
    first.items[0].line,
    "15:45 UTC · DOGE ticks up +0.01% in 5m\nDOGE rose +0.01% over the last 5 minutes; momentum just turned positive, watch for follow-through.",
  );
  // Unsafe URLs are stripped from commentary without rejecting the grounded citation.
  assert.equal(first.scans[0].watchNotes, undefined);

  const remembered = recentAlerts(first.scans, end + 1);
  assert.equal(remembered.length, 1);
  assert.equal(remembered[0].headline, "DOGE ticks up +0.01% in 5m");
  assert.match(remembered[0].message, /rose \+0\.01%/);
  assert.equal(remembered[0].minutesAgo, 5);

  // Subsequent scan receives recent_alerts so the agent can choose to stay quiet (reviewer is skipped).
  const followUp = await reviewMarket(
    { mandate, communicationPlan: plan, before: scan(), scan: scan(end + 1), history: first.scans },
    async (_, input) => {
      assert.equal(input.recent_alerts.length, 1);
      assert.equal(input.recent_alerts[0].headline, "DOGE ticks up +0.01% in 5m");
      return { alert: [], watch: [] };
    },
    () => assert.fail("Reviewer should not run when no alert was drafted"),
  );
  assert.equal(followUp.items.length, 0);
});
