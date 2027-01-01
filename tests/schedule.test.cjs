const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const scope = {};
const file = require.resolve("../rust/web/schedule.js");
vm.runInNewContext(fs.readFileSync(file, "utf8"), scope, {filename:file});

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
