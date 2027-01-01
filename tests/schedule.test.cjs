const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const scope = {};
const file = require.resolve("../rust/web/schedule.js");
vm.runInNewContext(fs.readFileSync(file, "utf8"), scope, {filename:file});

test("loading a saved calendar leaves no unsaved interval changes", () => {
  const calendar = {days:[1,3,5], times:["09:00"]};
  const saved = {interval:900, news_interval:3600, retention_days:7, calendar};
  const fields = {interval:{valueAsNumber:900}, news_interval:{valueAsNumber:3600}, retention_days:{valueAsNumber:7}};
  const draft = (settings, clock) => JSON.parse(JSON.stringify(scope.scheduleValues(settings, fields, clock)));
  assert.deepEqual(draft(saved, calendar), saved);
  const moved = {...calendar, times:["10:00"]};
  fields.interval.valueAsNumber = 600;
  assert.deepEqual(draft(saved, moved), {...saved, calendar:moved});
  assert.deepEqual(draft(saved, undefined), {interval:600, news_interval:3600, retention_days:7});
  assert.deepEqual(draft({}, calendar), {...saved, interval:86400, news_interval:86400});
});

test("project overview shows one short schedule without losing editor detail", () => {
  const label = scope.projectScheduleLabel;
  const settings = {markets:["stocks"], interval:300};
  scope.duration = seconds => seconds / 60 + " minutes";
  assert.equal(label({enabled:false, settings:{markets:[], interval:900}}), "Paused");
  assert.equal(label({enabled:false, settings}), "Paused");
  assert.equal(label({enabled:true, settings}), "Every 5 minutes");
  settings.calendar = {days:[1,2,3,4,5], times:["08:00"]};
  assert.equal(label({enabled:true, settings}), "Weekdays at 08:00");
  settings.calendar.times.push("14:30");
  assert.equal(label({enabled:true, settings}), "Weekdays · 2 times");
  assert.equal(scope.scheduleLabel(settings), "Weekdays at 08:00, 14:30");
  settings.calendar.days = [1,3,5];
  assert.equal(label({enabled:true, settings}), "3 days/week · 2 times");
});

test("calendar labels and working hours include the open and exclude the close", () => {
  const calendar = {days:[1,2,3,4,5], times:["08:00","16:30"]};
  assert.equal(scope.scheduleLabel({calendar}), "Weekdays at 08:00, 16:30");
  assert.equal(scope.dayLabel([6,7]), "Weekends");
  assert.equal(scope.dayLabel([1,3,5]), "Mon, Wed, Fri");
  const day = {start:"08:00", end:"21:00"};
  assert.equal(scope.calendarError(calendar, day), "");
  for (const times of [["07:59"],["21:00"],[""],["08:00","08:00"]])
    assert.ok(scope.calendarError({...calendar,times},day));
  assert.ok(scope.calendarError({...calendar,days:[]},day));
  assert.equal(scope.calendarError({...calendar,times:["00:00","22:00"]},{start:"21:00",end:"08:00"}), "");
});

test("draft follow-ups include edited fields without project IDs or provider configuration", () => {
  const s = {interval:600, stocks:["AMD"], commodities:["CL=F"], markets:["stocks"], rss:["markets"], plugins:["private"]};
  const plan = {name:"Comparison", question:"Compare", settings:s, existing:{id:"secret"}};
  assert.deepEqual(JSON.parse(JSON.stringify(scope.pendingChanges(plan))), {
    name:"Comparison", instructions:"Compare", stocks:["AMD"], commodities:[], news:true, events:false, crypto:false, briefing:false, minutes:10
  });
  s.calendar = {days:[3], times:["08:00"]};
  assert.equal(scope.pendingChanges(plan).minutes, undefined);
  assert.equal(scope.pendingChanges(plan).calendar, s.calendar);
});

function editFixture() {
  const saved = {
    name:"Morning watch", question:"Compare quotes", enabled:true,
    settings:{interval:600, calendar:{days:[1,2,3,4,5], times:["08:00"]},
      markets:["stocks"], stocks:["AMD"], commodities:["CL=F"], rss:["markets"]}
  };
  return {...structuredClone(saved), existing:saved};
}

function changes(plan) {
  return JSON.parse(JSON.stringify(scope.proposalChanges(plan)));
}

test("a clock edit shows only the saved and proposed times, even after a second edit", () => {
  const plan = editFixture();
  assert.deepEqual(changes(plan), []);
  plan.settings.calendar.times = ["09:00"];
  assert.deepEqual(changes(plan), [["Schedule","Weekdays at 08:00","Weekdays at 09:00"]]);
  plan.settings.calendar.times = ["09:30"];
  assert.deepEqual(changes(plan), [["Schedule","Weekdays at 08:00","Weekdays at 09:30"]]);
  plan.existing.enabled = false;
  plan.activate = true;
  plan.settings.calendar.times = ["08:00"];
  assert.deepEqual(changes(plan), [["Schedule","Paused","Weekdays at 08:00"]]);
});

test("approval compares all agent-editable settings using active feeds and trimmed text", () => {
  const plan = editFixture();
  plan.name = "New name ";
  plan.question = "  Compare oil and tech.";
  Object.assign(plan.settings, {markets:["commodities","crypto","prediction-markets"], rss:[], briefing:true});
  assert.deepEqual(changes(plan), [
    ["Name","Morning watch","New name"],
    ["Instructions","Compare quotes","Compare oil and tech."],
    ["Stocks and ETFs","AMD","None"],
    ["Futures","","CL=F"],
    ["Market headlines","On","Off"],
    ["Base WETH/USDC","Off","On"],
    ["Polymarket","Off","On"],
    ["Output","Research","Market briefing"]
  ]);
});

test("price monitors propose related news separately from the general headlines feed", () => {
  const plan = editFixture();
  for (const project of [plan,plan.existing]) {
    project.built_in = true;
    Object.assign(project.settings, {markets:["prediction-markets"], rss:[], extras:["event-moves","event-news"]});
  }
  assert.equal(scope.pendingChanges(plan).news, true);
  assert.deepEqual(changes(plan), []);
  plan.settings.extras.pop();
  assert.equal(scope.pendingChanges(plan).news, false);
  assert.deepEqual(changes(plan), [["Related news","On","Off"]]);
});

test("paused text edits omit inherited intervals, and timing edits use the proposed interval", () => {
  scope.duration = seconds => seconds / 60 + " minutes";
  const plan = editFixture();
  plan.existing.enabled = false;
  plan.existing.settings.calendar = plan.settings.calendar = undefined;
  plan.question = "Watch AMD";
  assert.deepEqual(changes(plan), [["Instructions","Compare quotes","Watch AMD"]]);
  plan.settings.interval = 900;
  assert.deepEqual(changes(plan)[0], ["Schedule","Every 10 minutes","Every 15 minutes"]);
  assert.equal(scope.pendingChanges(plan).minutes, 15);
});

test("approved schedules use fresh status, and refresh failures preserve saved changes", async () => {
  const turn = {plan:{activate:true}, project:{id:"selected"}, answer:"Saved."};
  scope.roster = [{id:"other"}, {id:"selected", next:"09:00"}];
  scope.update = async () => ({});
  scope.showActivity = () => {};
  scope.savedScheduleSummary = project => "Next run at " + project.next + ".";
  await scope.refreshApprovedProject(turn);
  assert.equal(turn.answer,"Saved. Next run at 09:00.");
  const paused = {...turn, plan:{toggle:false}, answer:"Paused."};
  await scope.refreshApprovedProject(paused);
  assert.equal(paused.answer,"Paused.");
  scope.update = async () => { throw Error("offline"); };
  await scope.refreshApprovedProject(turn);
  assert.equal(turn.project.id,"selected");
  assert.match(turn.error,/Refresh/);
  turn.error = "Saved paused.";
  await scope.refreshApprovedProject(turn);
  assert.equal(turn.error,"Saved paused.");
});
