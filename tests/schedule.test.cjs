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
