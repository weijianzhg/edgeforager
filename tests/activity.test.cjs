const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const context = {};
const filename = require.resolve("../rust/web/activity.js");
vm.runInNewContext(fs.readFileSync(filename, "utf8"), context, { filename });
const result = context.activityResult;
const check = { id: "card-1", reason: "not-validated", stage: "costs", verdict: "REJECT" };

test("project findings links keep the project ID separate from the global list", () => {
  assert.equal(context.findingsPath(""), "#/findings");
  assert.equal(context.findingsPath("default"), "#/findings/default");
  assert.equal(context.findingsPath("watch/a #1"), "#/findings/watch%2Fa%20%231");
});

test("describe a rejection only when the alert record matches the decision", () => {
  const run = { status: "Completed", card_id: "card-1", verdict: "REJECT" };
  assert.match(result(run, check).detail, /didn’t cover costs/);
  assert.equal(result(run, check).report, "card-1");
  const newer = { ...run, card_id: "card-2", verdict: "REVIEW" };
  assert.equal(result(newer, check).detail, "");
  assert.equal(result(newer, check).label, "For review");
  assert.equal(result({ status: "Completed" }, check).report, undefined);
  assert.equal(result(null, check).report, "card-1");
  assert.equal(result(null, null).label, "No checks yet");
});

test("alert sent, digest queued and failed delivery remain distinct", () => {
  const run = { status: "Completed", card_id: "card-1", verdict: "REVIEW" };
  assert.equal(result(run, { ...check, sent: true }).detail, "Alert sent.");
  assert.match(result(run, { ...check, reason: "digest-queued" }).detail, /Queued/);
  assert.match(result(run, { ...check, reason: "failed" }).detail, /delivery failed/);
});

test("market closure and failures show the previous fresh decision separately", () => {
  const run = { status: "Waiting for market", stale: ["ORCL", "QQQ"], last_fresh_card: "card-old" };
  const waiting = result(run, check);
  assert.equal(waiting.report, "card-old");
  assert.ok(waiting.previous);
  assert.match(waiting.detail, /ORCL, QQQ/);
  assert.equal(waiting.tone, "");
  const missing = result({ ...run, status: "Missing prices", missing: ["AMD"], failures: 3 }, check);
  assert.equal(missing.tone, "neutral");
  assert.match(missing.detail, /AMD.*ORCL.*3 consecutive/);
  const deferred = result({ status: "Deferred", deferred: { reason: "Memory pressure", retry_at: 1796000000 } });
  assert.match(deferred.detail, /Memory pressure.*Retry after/);
  assert.doesNotMatch(deferred.detail, /Invalid Date/);
});

test("gateway failures point to OpenShell, even for a provider-only watch", () => {
  const run = { status: "Collection failed", category: "OpenShell gateway unavailable" };
  for (const sample of [run, { ...run, provider_check: { received: 0, requested: 1 } }]) {
    const row = result(sample);
    assert.equal(row.gateway, true);
    assert.match(row.detail, /openshell status -o json/);
    assert.doesNotMatch(row.detail, /feeds/i);
  }
  assert.equal(result({ status: "Collection failed" }).gateway, undefined);
});

test("a price check without a decision reports its own counts", () => {
  const event_moves = { compared: 42, triggered: 0, thin: 3, sent: 0 };
  const row = result({ status: "Completed", event_moves }, check);
  assert.match(row.detail, /42 prices compared.*3 lacked sufficient liquidity/);
  assert.equal(row.report, undefined);
  assert.equal(row.label, "No alerts sent");
});

test("a price check uses singular wording for one price or one missing order book", () => {
  const one = result({ status: "Completed", event_moves: { compared: 1, triggered: 0, sent: 0, depth_unavailable: 1 } }, check);
  assert.match(one.detail, /^1 price compared · 0 qualified · 1 missing order book$/);
  const many = result({ status: "Completed", event_moves: { compared: 2, triggered: 0, sent: 0, depth_unavailable: 3 } }, check);
  assert.match(many.detail, /^2 prices compared · 0 qualified · 3 missing order books$/);
  const none = result({ status: "Completed", event_moves: { compared: 0, triggered: 0, sent: 0, depth_unavailable: 0 } }, check);
  assert.equal(none.detail, "0 prices compared · 0 qualified");
});

test("skipped Kalshi trades are distinct from unavailable books", () => {
  const event_moves = { compared: 42, triggered: 0, unverified_trades: 2, depth_unavailable: 1 };
  const row = result({ status: "Completed", event_moves }, check);
  assert.match(row.detail, /2 skipped for stale or unverified Kalshi trades · 1 missing order book/);
});

test("news gaps remain visible alongside price and delivery results", () => {
  const moves = { compared: 10, triggered: 1, sent: 1 };
  const run = { status: "Completed", event_moves: moves };
  assert.doesNotMatch(result(run).detail, /news/);
  moves.news_coverage = { items: 69, topics: 5, missing: 4 };
  assert.equal(result(run).label, "1 alert sent");
  assert.match(result(run).detail, /69 headlines · 1 of 5 news topics available/);
  run.status = "Alert delivery incomplete";
  moves.partial_prices = true;
  moves.unverified_trades = 2;
  moves.trade_gaps = { missing_history: 1, stale: 0, price_mismatch: 1 };
  assert.equal(result(run).label, run.status);
  assert.match(result(run).detail, /1 missing Kalshi trade history · 1 unmatched Kalshi prices · Missing prices/);
  assert.match(result(run).detail, /1 of 5 news topics available/);
});
test("provider-only runs show received counts without a verdict or a previous alert", () => {
  const run = {status:"Partial provider data", provider_check:{received:1, requested:2}};
  assert.equal(result(run,check).label, "Partial provider data");
  assert.match(result(run,check).detail, /1 of 2/);
  assert.equal(result(run,check).report, undefined);
  run.status = "Completed";
  run.provider_check.received = 2;
  assert.equal(result(run,check).label, "Readings saved");
});

test("closed instruments are visible alongside the open-market decision", () => {
  const run = { status: "Completed", card_id: "card-1", verdict: "REJECT", closed: ["NVDA", "MSFT"] };
  assert.match(result(run, check).detail, /NVDA, MSFT.*didn’t cover costs/);
  assert.match(result({ ...run, status: "Waiting for market" }).detail, /NVDA, MSFT/);
});

test("the log retains repeated runs and paused projects and ignores late pages", async () => {
  const requests = [], elements = {}, opened = [];
  const element = () => ({
    children: [], setAttribute() {}, append(...nodes) { this.children.push(...nodes); },
    replaceChildren(...nodes) { this.children = nodes; },
  });
  Object.assign(context, {
    $: id => elements[id] ??= element(),
    document: { createElement: element },
    request: path => new Promise(resolve => requests.push({path, resolve})),
    roster: [{ id: "paused", name: "Earlier project", enabled: false }],
    projects: { showRun: (run, owner) => opened.push([run.time, owner?.name]) },
  });
  const stale = context.loadWorkflowRuns(1);
  const next = context.loadWorkflowRuns(2);
  assert.equal(requests[1].path, "/api/workflow-runs?page=2");
  const runs = ["paused", "old", "paused"].map((mandate_id, i) =>
    ({ mandate_id, status: "Completed", time: 100 - i }));
  requests[1].resolve({page:2, pages:2, runs});
  await next;
  requests[0].resolve({page:1, pages:2, runs:[]});
  await stale;
  assert.equal(elements["run-page"].textContent, "Page 2 of 2");
  assert.ok(elements["run-next"].disabled);
  for (const row of elements["activity-runs"].children) row.onclick();
  assert.deepEqual(opened, [[100, "Earlier project"], [99, undefined], [98, "Earlier project"]]);
});
