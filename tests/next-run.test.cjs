const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const file = require.resolve("../rust/web/projects.js");
const state = {mode:"enabled", configured:true, watching:true};
const scope = {projects:{research:state}};
vm.runInNewContext(fs.readFileSync(file, "utf8"), scope, {filename:file});

const project = {enabled:true, next_run:"2099-01-05T00:05:00+13:00",
  settings:{calendar:{days:[1], times:["00:05"]}, markets:["stocks"], briefing:true}};

test("show the date and offset of the scheduled occurrence in the host zone", () => {
  const {nextRunText, savedScheduleSummary} = scope;
  assert.equal(nextRunText(project, state), "Next run Mon, Jan 5 at 00:05 UTC+13:00");
  assert.equal(savedScheduleSummary(project), "Next run Mon, Jan 5 at 00:05 UTC+13:00 · Briefing in Findings.");
  const interval = {...project, next_run:"2099-01-05T00:05:25+00:00", settings:{interval:30}};
  assert.equal(nextRunText(interval, state), "Next run Mon, Jan 5 around 00:05:25 UTC");
  const due = Date.parse(interval.next_run);
  assert.equal(nextRunText(interval, state, due), "Due now");
  assert.equal(nextRunText(interval, {...state, scheduled:true}, due), "Due on next timer check");
});

test("a paused project or inactive scheduler never shows a stale deadline", () => {
  const {nextRunText} = scope;
  assert.equal(nextRunText({...project, enabled:false}, state), "Project paused");
  for (const mode of ["paused", "stopped"]) {
    assert.equal(nextRunText(project, {...state, mode}), "Research " + mode);
  }
  assert.equal(nextRunText(project, {...state, watching:false}), "Research idle");
  assert.equal(nextRunText({...project, next_run:null}, state), "Check working hours");
  assert.equal(nextRunText(project, null), "Checking schedule…");
});

test("expected output follows the saved project and feeds", () => {
  const output = settings => scope.projectOutput({settings:{markets:["stocks"],...settings}});
  assert.equal(output({extras:["market-insights"]}), "Market report");
  assert.equal(output({extras:["event-moves"]}), "Contract price changes");
  assert.equal(output({markets:[], plugins:["source"]}), "Provider readings");
  assert.equal(output({}), "Research findings");
  assert.equal(output({markets:[]}), "");
});
