const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const scope = {};
const file = require.resolve("../rust/web/schedule.js");
vm.runInNewContext(fs.readFileSync(file, "utf8"), scope, {filename:file});

test("direct requests and natural follow-ups open schedule drafts", () => {
  for (const q of [
    "Can you schedule it for me?", "Schedule this", "Check NVDA every ten minutes",
    "What is happening with NVIDIA? Can you schedule this for me?",
    "Check again every 5m", "Every 2 hours instead", "Monitor AMD for me",
    "Keep an eye on Tesla", "I want to schedule a daily report", "Check NVDA hourly",
    "Repeat once an hour", "Set up a recurring check for gold",
  ]) assert.equal(scope.scheduleRequest(q), true, q);
});

test("ordinary questions, cancellations and questions about schedules stay in chat", () => {
  for (const q of [
    "Check NVIDIA for me", "What's happening with NVIDIA right now?",
    "What is my schedule?", "How often do you check NVDA?", "What's the earnings schedule for Apple?",
    "Show me the schedule", "Do not schedule this", "Don't schedule that every minute",
    "Cancel my scheduled checks", "Is this checked every 10 minutes?", "Explain the schedule",
    "Show the last 10 minutes of prices",
  ]) assert.equal(scope.scheduleRequest(q), false, q);
});

test("recognizes calendar requests without intercepting historical questions", () => {
  for (const q of [
    "Give me a market briefing every weekday at 8 am",
    "Send a daily digest at noon", "Brief me every Friday at 14:00",
    "Check SPY on Mondays and Wednesdays at 10 am and 2 pm",
    "Weekends at 9:30 am", "Give me a market briefing Mon-Fri at 8am",
  ]) assert.equal(scope.scheduleRequest(q), true, q);
  for (const q of ["What happened on Monday at 8 am?", "Was SPY up on Tuesday?",
    "Don't schedule this on Fridays", "When does the market open on Monday?"])
    assert.equal(scope.scheduleRequest(q), false, q);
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
