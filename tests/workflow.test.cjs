const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const scope = {};
for (const name of ["activity", "workflow"]) {
  const filename = require.resolve("../rust/web/" + name + ".js");
  vm.runInNewContext(fs.readFileSync(filename, "utf8"), scope, { filename });
}
const project = { id: "a", revision: "1", question: "Compare AMD and QQQ", settings: { markets: ["stocks"], extras: [] } };

test("only research plans describe independent research and verification", () => {
  assert.equal(scope.workflowPlan(project).team, true);
  for (const [settings, type] of [
    [{ extras: ["event-moves"] }, "Price monitor"],
    [{ extras: ["market-insights"] }, "Market Insights"],
    [{ briefing: true }, "Scheduled briefing"],
    [{ markets: [], plugins: [{provider:"fred"}] }, "Data collection"],
  ]) {
    const plan = scope.workflowPlan({ ...project, settings });
    assert.equal(plan.type, type);
    assert.ok(!plan.team);
  }
  const rule = scope.workflowPlan({ ...project, agent: { trails_bps: 125 } });
  assert.match(rule.steps[1][1], /125 basis points/);
  assert.ok(!rule.team);
});

test("live progress belongs to the selected project even with concurrent scans", () => {
  const jobs = [
    { kind: "scan", mandate: "b", phase: "analyst" },
    { kind: "collect", mandate: "a", phase: "prices" },
    { kind: "scan", phase: "planning" },
  ];
  assert.equal(scope.workflowPhase(jobs, "a"), "");
  jobs.push({ kind: "scan", mandate: "a", phase: "reviewing", agent: 2, agents: 3 });
  assert.equal(scope.workflowPhase(jobs, "a"), "Reviewer 2 of 3");
  assert.equal(scope.workflowPhase(jobs, "b"), "Researching");
});

const card = { card_id: "card-1", mandate_id: "a", mandate_revision: "1", snapshot_id: "snap", verdict: "REJECT" };
const run = { mandate_id: project.id, revision: project.revision, status: "Completed", card_id: card.card_id, snapshot_id: card.snapshot_id };

test("a report must match all known run and project identifiers", () => {
  assert.ok(scope.workflowMatches(card, project, card.card_id, run));
  assert.ok(scope.workflowMatches(card, project, card.card_id, null));
  for (const key of ["card_id", "mandate_id", "mandate_revision", "snapshot_id"]) {
    assert.ok(!scope.workflowMatches({ ...card, [key]: "old" }, project, card.card_id, run), key);
  }
});

// A deferred response lets us switch views between the request and the
// render. The fake DOM intentionally has no HTML parser.
function drawer() {
  const elements = new Map(), reads = [];
  const node = () => ({
    children: [], append(child) { this.children.push(child); },
    replaceChildren() { this.children = []; }, setAttribute() {},
    close() { this.open = false; }, showModal() { this.open = true; },
  });
  const $ = id => {
    if (!elements.has(id)) elements.set(id, node());
    return elements.get(id);
  };
  Object.assign(scope, {
    $, document: { createElement: node, body: { dataset: { page: "project" } } },
    marketNames: () => "AMD", scheduleLabel: () => "Hourly", runHealth: { a: run }, lastChecks: {},
    request(path) {
      if (path === "/api/workflow") return Promise.resolve({ needs: { stocks: [], commodities: [], checks: [] } });
      assert.equal(path, "/api/reports/card-1");
      return new Promise(resolve => reads.push(resolve));
    },
  });
  const ui = scope.projectWorkflow();
  ui.refresh(project);
  ui.showRun(run, project);
  return { $, ui, reads, contents: () => JSON.stringify($("workflow-body")) };
}
const response = {
  card: { ...card, analyst_summary: "Result A", runtime: {model_id: "research-model"}, verification: {
    planner: { questions: ["Does it hold?"], runtime: {model_id:"planner-model"} },
    agents: [{ questions: ["Does it hold?"], status: "SUPPORTED", reason: "Verified A",
      focus: "Quantitative checks", runtime: {model_id:"review-model"} }],
  } },
  evidence: { card_id: card.card_id, trace: { task: "Research A", review_assignments: ["Review A"] } },
};
const settle = () => new Promise(resolve => setImmediate(resolve));

test("a late research file count cannot overwrite a monitor's own attachments", async () => {
  const { $, ui } = drawer();
  let finish;
  scope.request = path => {
    assert.equal(path, "/api/files");
    return new Promise(resolve => { finish = resolve; });
  };
  ui.refresh({ ...project, revision: "2", accepts_files: true, uses_private_files: true });
  const pending = finish;
  ui.refresh({ ...project, id: "b", built_in: true, accepts_files: true, uses_private_files: false });
  assert.notEqual(finish, pending);
  finish({ files: [{ name: "monitor.txt" }] });
  pending({ files: [{ name: "example.csv" }, { name: "portfolio.xlsx" }] });
  await settle();
  assert.equal($("project-file-count").textContent, 1);
  ui.refresh({ ...project, revision: "2", accepts_files: true });
  finish({ files: [] });
  await settle();
  assert.equal($("project-file-count").textContent, 0);
});

test("recorded assignments stay with the report and late responses cannot overwrite a plan", async () => {
  const { $, reads, contents } = drawer();
  $("workflow-plan").onclick();
  reads.shift()(response);
  await settle();
  assert.doesNotMatch(contents(), /Result A/);
  $("workflow-run").onclick();
  reads.shift()(response);
  await settle();
  for (const text of ["Research A", "Result A", "Review A", "Verified A"]) assert.ok(contents().includes(text));
  for (const model of ["research-model", "planner-model", "review-model"]) assert.ok(contents().includes("Model · " + model));
  assert.match(contents(), /Reviewer 1 · Quantitative checks · supported/);
});

test("a newer run or project edit does not change an open run", async () => {
  const { $, ui, reads, contents } = drawer();
  scope.runHealth.a = { ...run, status: "Missing prices", card_id: null, last_fresh_card: card.card_id };
  ui.refresh({ ...project, revision: "2" });
  reads.shift()(response);
  await settle();
  assert.equal($("workflow").open, true);
  assert.match(contents(), /Result A/);
  ui.showRun(scope.runHealth.a, project);
  assert.equal(reads.length, 0);
  assert.match(contents(), /Missing prices/);
  assert.doesNotMatch(contents(), /Result A/);
  ui.page("project");
  assert.equal($("workflow").open, false);
});

test("a validation failure opens only its own saved report and keeps the failure visible", async () => {
  const { ui, reads, contents } = drawer();
  ui.showRun({ ...run, status: "Validation failed", last_fresh_card: "old" }, project);
  reads.pop()({ ...response, brief: { verdict: "Insufficient evidence" } });
  await settle();
  assert.match(contents(), /Validation failed · Insufficient evidence.*View full report.*Research A/);
  assert.doesNotMatch(contents(), /No new decision|reports\/old/);
});

test("historical reports use their saved revision and never borrow later instructions", async () => {
  const { ui, reads, contents } = drawer();
  ui.showRun(run, { ...project, revision: "2", question: "New question" });
  reads.pop()(response);
  await settle();
  assert.match(contents(), /Result A/);
  assert.doesNotMatch(contents(), /New question|Saved instructions/);
});

test("archived runs retain their recorded steps without an unrelated current plan", async () => {
  const { $, ui, reads, contents } = drawer();
  ui.showRun({mandate_id:"old", status:"Completed", event_moves:{
    kalshi:12, polymarket:34, compared:21, triggered:1, thin:3, sent:1, delivery:["sent"]
  }}, project);
  reads.shift()(response);
  await settle();
  assert.equal($("workflow-tabs").hidden, true);
  assert.match($("workflow-title").textContent, /Archived project/);
  assert.match(contents(), /1 alert sent.*34 Polymarket.*12 Kalshi.*21 compared.*3 below minimum liquidity.*Alert sent/);
  assert.doesNotMatch(contents(), /Result A|Saved instructions/);
});

test("a blocked recommendation shows the final verdict, evidence age and objection before assignments", async () => {
  const { $, reads, contents } = drawer();
  reads.shift()({
    ...response,
    card: {...response.card, model_verdict: "REVIEW", next_check: "Confirm the units"},
    brief: {verdict: "Rejected", timing: "Archive replay · Quote age at decision · 25s",
      objections: ["Reviewer 2 found conflicting evidence · <img> Wrong units", "Failed check"]},
  });
  await settle();
  const [summary, history] = $("workflow-body").children;
  assert.equal(summary.children[0].textContent, "Rejected");
  assert.match(JSON.stringify(summary), /Archive replay.*25s.*Wrong units.*Researcher proposed review.*Result A.*Confirm the units/);
  assert.doesNotMatch(JSON.stringify(summary), /Review A|Research A|Saved instructions/);
  assert.equal(history.children[0].textContent, "Team assignments and evidence");
  assert.ok(!history.open);
  assert.match(contents(), /View full report.*Saved instructions.*Research A.*Review A/);
});

test("a reviewable conclusion keeps the caution visible and omits assignments from a mismatched trace", async () => {
  const { $, reads, contents } = drawer();
  reads.shift()({
    ...response,
    card: {...response.card, verdict: "REVIEW", strongest_objection: "Only one sample"},
    evidence: {...response.evidence, card_id: "other"},
    brief: {verdict: "For review", timing: "Observation time unavailable", objections: []},
  });
  await settle();
  const [summary] = $("workflow-body").children;
  assert.match(JSON.stringify(summary), /For review.*Observation time unavailable.*Result A.*Only one sample/);
  assert.doesNotMatch(contents(), /decision-issue|Review A|Research A/);
});
