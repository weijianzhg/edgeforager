"use strict";

// Only the user's own words or a deliberate shortcut open a draft. Model
// replies, findings and headlines cannot authorize recurring work.
function scheduleRequest(text) {
  const line = text.trim().replace(/\s+/g," ");
  const blocked = /\b(?:do not|don't|don’t|never|stop|cancel|pause|delete|disable|unschedule|without)\b.{0,36}\b(?:schedul|monitor|watch|run|check|every)/i;
  if (blocked.test(line)) return false;
  const command = /^(?:schedule|(?:please )?(?:monitor|track|watch|repeat|keep an eye on|alert me|notify me|remind me))\b/i;
  const request = /\b(?:please|can you|could you|would you|i want (?:you )?to|let's|also) (?:please )?(?:schedule|monitor|track|watch|repeat|keep an eye on|alert me|notify me|remind me)\b/i;
  if (command.test(line) || request.test(line)) return true;
  if (/^(?:how (?:often|do|can)|why|does|do|is|are|when|explain|list)\b/i.test(line)) return false;
  const interval = /\b(?:every|each)\s+(?:(?:\d+|[a-z]+)\s*)?(?:minutes?|mins?|hours?|hrs?|days?|weeks?|seconds?|secs?)\b|\bevery\s+\d+\s*[mhd]\b|\bonce (?:a|an|per) (?:minute|hour|day)\b/i;
  const recurring = /\b(?:check|run|track|watch|send|monitor|repeat|report|update|alert)\b.*\b(?:hourly|daily|weekly|regularly|periodically|automatically|on a recurring basis)\b/i;
  return interval.test(line) || recurring.test(line)
    || /\b(?:schedule (?:it|this|that|these)|on a schedule|keep (?:checking|watching|monitoring))\b/i.test(line)
    || /\b(?:set up|create|start) (?:a |an )?(?:daily|hourly|recurring|schedule|automation|watch|monitor)\b/i.test(line);
}

function scheduleDraftCard(turn, state, alerts, done) {
  const plan = turn.plan;
  const card = $("schedule-card").content.firstElementChild.cloneNode(true);
  const find = selector => card.querySelector(selector);
  const title = card.elements.namedItem("title"), minutes = card.elements.minutes;
  title.value = plan.name;
  title.oninput = () => { plan.name = title.value; };
  minutes.value = plan.minutes;
  minutes.oninput = () => { plan.minutes = minutes.value; };
  find(".plan-task").textContent = plan.question;
  const s = plan.settings;
  const feeds = [marketNames(plan), ...s.rss, ...s.extras.filter(x => x !== "tech-index"),
    ...(s.hacker_news ? ["Hacker News"] : []), ...s.topics].filter(Boolean);
  find(".plan-feeds").textContent = feeds.join(" · ");
  const enabled = roster.filter(m => m.enabled);
  const action = state?.mode === "paused" ? "resume" : state?.mode === "stopped" ? "restart" :
    state?.watching || state?.scheduled ? "add" : "start";
  const window = state?.hours.window || null;
  const zone = state?.hours.host_time.match(/UTC[^)]*/)?.[0].replace("UTC+00:00", "UTC") || "host time";
  find(".plan-time span").textContent = window ? window.start + "–" + window.end + " " + zone : "All day";
  const impact = [alerts === "local" ? "Results stay local." : "Uses your profile’s alert settings."];
  if (state && !state.hours.open) impact.push("Checks can begin at " + window.start + " " + zone + ".");
  if (action !== "add" && enabled.length) impact.push("Also starts " + enabled.map(m => m.built_in ? m.alert_label : m.name).join(", ") + ".");
  find(".plan-impact").textContent = impact.join(" ");
  const submit = find(".primary"), cancel = find("button[type=button]");
  submit.textContent = turn.saving ? "Saving…" : ({
    add:"Schedule", start:"Schedule & start research", resume:"Schedule & resume research", restart:"Schedule & restart research"
  })[action];
  submit.disabled = !state || !!turn.saving;
  cancel.disabled = title.disabled = minutes.disabled = !!turn.saving;
  cancel.onclick = () => { turn.cancelled = true; done(); };
  find(".plan-error").textContent = turn.error || "";
  card.onsubmit = async e => {
    e.preventDefault();
    if (turn.saving || turn.project || turn.cancelled || !state) return;
    const interval = minutes.valueAsNumber * 60;
    turn.saving = true;
    submit.disabled = cancel.disabled = title.disabled = minutes.disabled = true;
    submit.textContent = "Saving…";
    try {
      const result = await request("/api/schedules", {
        action:"create", from:plan.from, revision:plan.revision, model:plan.model, name:title.value.trim(),
        question:plan.question, settings:{...s, interval, news_interval:interval}, confirm:action,
        active:enabled.map(m => m.revision), window, alerts
      }, 30000);
      turn.project = result.project;
      turn.error = result.error;
      turn.answer = result.error || ("Scheduled “" + result.project.name + "” every " + duration(interval) +
        (window ? " during " + window.start + "–" + window.end + " " + zone : "") + ".");
      // The write already succeeded. A refresh failure must not offer a second submit.
      try { showActivity(await update()); } catch { turn.error = "Refresh to see this project."; }
    } catch (e) {
      turn.error = e.message;
    } finally {
      turn.saving = false;
      done();
    }
  };
  return card;
}
