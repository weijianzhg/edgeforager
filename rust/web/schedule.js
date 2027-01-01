"use strict";

// The edit path is local and read-only until the user confirms a specific
// revision. Never interpret a negated command as a new schedule.
function scheduleEditRequest(text) {
  const line = text.trim().replace(/\s+/g," ");
  const command = /^(?:(?:can|could|would|will) you |please |i(?:'d| would) like to |i want to )*(move|reschedule|re-schedule|change|edit|modify|adjust|shift|update|switch|set|push|make)\b(?! up\b)/i.exec(line);
  if (!command || /\b(?:another|create|copy|new (?:schedule|project|watch|briefing))\b/i.test(line)) return false;
  if (/^(?:set|make|update)$/i.test(command[1]) && /^\s+(?:me|a|an)\b/i.test(line.slice(command[0].length))) return false;
  if (/^(?:reschedule|re-schedule)$/i.test(command[1])) return true;
  const rest = line.slice(command[0].length);
  return /\b(?:schedule|briefing|digest|watch|reminder|frequency|interval|automation|recurring check)\b/i.test(rest) ||
    /\b(?:to|for|at|every|each|on|instead)\b/i.test(rest) &&
      /\b(?:\d{1,2}(?::\d\d|\s*[ap]\.?m\.?)|noon|midnight|minutes?|mins?|hours?|hourly|daily|weekdays?|weekends?|mondays?|tuesdays?|wednesdays?|thursdays?|fridays?|saturdays?|sundays?|\d+\s*[hm])\b/i.test(rest);
}

function scheduleEditContext(question, last) {
  if (last?.choices?.length) {
    const answer = question.toLowerCase().trim();
    const ordinal = /^(?:the )?(first|second|third|fourth|fifth|\d+)(?: one)?[.!]?$/.exec(answer);
    const position = ordinal && (/^\d+$/.test(ordinal[1]) ? Number(ordinal[1]) - 1 :
      ["first","second","third","fourth","fifth"].indexOf(ordinal[1]));
    const match = last.choices.find(m => m.name.toLowerCase() === answer) ||
      (ordinal && last.choices[position]);
    if (match) return {id:match.id,revision:match.revision,request:last.question};
  }
  const follow = /^(?:actually[, ]+)?(?:make it|move it|change it|use|instead|at|only on|every|weekdays|weekends|\d{1,2}(?::\d\d|\s*[ap]m))\b/i.test(question);
  if (last?.plan && !last.project && !last.cancelled && follow && !last.plan.existing) return null;
  if (last?.plan?.existing && !last.project && !last.cancelled && follow) {
    const m = last.plan.existing;
    return {id:m.id, revision:m.revision, follow:true, calendar:last.plan.settings.calendar};
  }
  if (last?.project && follow && !/^use\b/i.test(question)) return {id:last.project.id, revision:last.project.revision, follow:true};
  if (!scheduleEditRequest(question)) return null;
  return {context:last?.project?.id};
}

// Only the user's own words or a deliberate shortcut open a draft. Model
// replies, findings and headlines cannot authorize recurring work.
function scheduleRequest(text) {
  const line = text.trim().replace(/\s+/g," ");
  const blocked = /\b(?:do not|don't|don’t|never|stop|cancel|pause|delete|disable|unschedule|without)\b.{0,36}\b(?:move|reschedule|change|edit|update|schedul|monitor|watch|run|check|every)/i;
  if (blocked.test(line)) return false;
  if (scheduleEditRequest(line)) return true;
  const command = /^(?:schedule|(?:please )?(?:monitor|track|watch|repeat|keep an eye on|alert me|notify me|remind me))\b/i;
  const request = /\b(?:please|can you|could you|would you|i want (?:you )?to|let's|also) (?:please )?(?:schedule|monitor|track|watch|repeat|keep an eye on|alert me|notify me|remind me)\b/i;
  if (command.test(line) || request.test(line)) return true;
  if (/^(?:how (?:often|do|can)|why|does|do|is|are|when|explain|list)\b/i.test(line)) return false;
  if (/^(?:what|who|where|which|how|did|has|was|were)\b/i.test(line) && !/\b(?:every|each|daily|weekly)\b/i.test(line)) return false;
  const calendar = /\b(?:every|each|on)\s+(?:weekdays?|weekends?|mornings?|evenings?|nights?|mon(?:day)?s?|tue(?:sday)?s?|wed(?:nesday)?s?|thu(?:rsday)?s?|fri(?:day)?s?|sat(?:urday)?s?|sun(?:day)?s?)\b|\b(?:weekdays|weekends|mondays|tuesdays|wednesdays|thursdays|fridays|saturdays|sundays|daily|weekly)\b.*\b(?:at|noon|midnight|\d{1,2}(?::\d\d|\s*[ap]m))\b/i;
  const interval = /\b(?:every|each)\s+(?:(?:\d+|[a-z]+)\s*)?(?:minutes?|mins?|hours?|hrs?|days?|weeks?|seconds?|secs?)\b|\bevery\s+\d+\s*[mhd]\b|\bonce (?:a|an|per) (?:minute|hour|day)\b/i;
  const recurring = /\b(?:check|run|track|watch|send|monitor|repeat|report|update|alert)\b.*\b(?:hourly|daily|weekly|regularly|periodically|automatically|on a recurring basis)\b/i;
  const atTime = /\b(?:at\s+)?(?:\d{1,2}(?::\d\d)?\s*[ap]\.?m\.?|\d{1,2}:\d\d|noon|midnight)\b/i;
  return calendar.test(line) || (atTime.test(line) && /\b(?:briefing|digest|reminder|send|give me|check|report|summary|weekdays?|weekends?|mon|tue|wed|thu|fri|sat|sun)\b/i.test(line)) || interval.test(line) || recurring.test(line)
    || /\b(?:schedule (?:it|this|that|these)|on a schedule|keep (?:checking|watching|monitoring))\b/i.test(line)
    || /\b(?:set up|create|start) (?:a |an )?(?:daily|hourly|recurring|schedule|automation|watch|monitor)\b/i.test(line);
}

function dayLabel(days) {
  const names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
  if (days.length === 7) return "Daily";
  if (days.join() === "1,2,3,4,5") return "Weekdays";
  if (days.join() === "6,7") return "Weekends";
  return days.map(d => names[d-1]).join(", ");
}
function scheduleLabel(s) {
  return s.calendar ? dayLabel(s.calendar.days) + " at " + s.calendar.times.join(", ") :
    "Every " + duration(s.interval);
}
function scheduleHours(hours) {
  const zone = hours?.host_time.match(/UTC[^)]*/)?.[0].replace("UTC+00:00", "UTC") || "host time";
  const w = hours?.window;
  return (w ? w.start + "–" + w.end : "All day") + " " + zone;
}
function calendarError(calendar, window) {
  if (!calendar) return "";
  if (!calendar.days.length) return "Choose at least one day.";
  if (calendar.times.some(t => !t)) return "Choose a time.";
  if (new Set(calendar.times).size !== calendar.times.length) return "Choose distinct times.";
  if (window) {
    const {start, end} = window;
    for (const t of calendar.times) {
      const ok = start < end ? t >= start && t < end : t >= start || t < end;
      if (!ok) return t + " falls outside working hours. Choose a time from " + start + " to before " + end + ".";
    }
  }
  return "";
}

// Share the same controls between an unsaved proposal and an existing project.
function repeatEditor(form, initial, hours, changed) {
  const host = form.querySelector(".repeat-editor");
  host.replaceChildren($("repeat-picker").content.cloneNode(true));
  const find = s => host.querySelector(s);
  const mode = find("select"), week = find(".week"), times = find(".times");
  const fields = form.querySelector(".plan-time, #interval-options");
  const days = new Set(initial?.days || [1,2,3,4,5]);
  const values = initial?.times.slice() || [hours()?.window?.start || "08:00"];
  mode.value = initial ? "clock" : "interval";
  function button(parent, text, label, action) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = text;
    b.ariaLabel = label;
    b.onclick = action;
    parent.append(b);
    return b;
  }
  function value() {
    return mode.value === "clock" ? {days:[...days].sort(),times:values.slice().sort()} : undefined;
  }
  function validate() {
    const c = value();
    const error = calendarError(c, hours()?.window);
    mode.setCustomValidity(error);
    find(".clock-error").textContent = error;
    find(".repeat-summary").textContent = c ? dayLabel(c.days) : "";
    return !error;
  }
  function refresh(notify = true) {
    const clock = mode.value === "clock";
    fields.hidden = clock;
    for (const el of fields.querySelectorAll("input")) el.disabled = clock;
    find(".clock-options").hidden = !clock;
    for (const input of times.querySelectorAll("input")) input.disabled = !clock;
    for (const [i,b] of Array.from(week.children).entries()) b.setAttribute("aria-pressed", String(days.has(i+1)));
    validate();
    if (notify) changed(value());
  }
  function drawTimes() {
    times.replaceChildren();
    values.forEach((time,i) => {
      const box = document.createElement("div"), input = document.createElement("input");
      input.type = "time";
      input.ariaLabel = "Run time " + (i+1);
      input.required = true;
      input.value = time;
      input.oninput = () => { values[i] = input.value; refresh(); };
      box.append(input);
      if (values.length > 1) button(box, "×", "Remove time " + (i+1), () => {
        values.splice(i, 1); drawTimes(); refresh();
      });
      times.append(box);
    });
    if (values.length < 12) button(times, "+ Time", "Add time", () => {
      values.push(""); drawTimes(); refresh(); times.querySelector("div:last-of-type input").focus();
    });
  }
  ["Monday","Tuesday","Wednesday","Thursday","Friday","Saturday","Sunday"].forEach((name,i) => {
    button(week, name.slice(0,3), name, () => {
      if (!days.delete(i+1)) days.add(i+1);
      refresh();
    });
  });
  mode.oninput = () => refresh();
  drawTimes();
  refresh(false);
  return {value, validate};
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
  const s = plan.settings, existing = plan.existing;
  if (existing) {
    find("header strong").textContent = "Edit schedule";
    find(".plan-current").hidden = false;
    find(".plan-current").textContent = "Currently · " + scheduleLabel(existing.settings) +
      (existing.enabled ? "" : " · Paused");
    if (existing.id === "default") {
      title.readOnly = true;
      find(".plan-task").readOnly = true;
    }
    // Legacy projects can have a custom interval in seconds.
    if (!s.calendar && s.interval % 60) { minutes.min = "0"; minutes.step = "any"; }
  }
  const {task, symbols, futures, news, briefing} = card.elements;
  task.value = plan.question;
  task.oninput = () => {plan.question = task.value;};
  symbols.value = s.markets.includes("stocks") ? s.stocks.join(", ") : "";
  futures.value = s.markets.includes("commodities") ? s.commodities.join(", ") : "";
  news.checked = s.rss.includes("markets");
  briefing.checked = !!s.briefing;
  if (existing && !existing.enabled) task.required = false;
  const enabled = roster.filter(m => m.enabled);
  const action = existing ? "update" : state?.mode === "paused" ? "resume" : state?.mode === "stopped" ? "restart" :
    state?.watching || state?.scheduled ? "add" : "start";
  const window = state?.hours.window || null;
  const submit = find(".primary"), cancel = find("footer button[type=button]");
  const editor = repeatEditor(card, s.calendar, () => state?.hours, calendar => {
    s.calendar = calendar;
    updateCard();
  });
  function updateCard(event) {
    for (const [input, key] of [[symbols,"stocks"],[futures,"commodities"]]) {
      if (event?.target !== input) continue;
      s[key] = [...new Set(input.value.toUpperCase().split(/[\s,]+/).filter(Boolean))];
      if (!s[key].length) s.markets = s.markets.filter(k => k !== key);
      else if (!s.markets.includes(key)) s.markets.push(key);
    }
    if (!news.checked) s.rss = s.rss.filter(k => k !== "markets");
    else if (!s.rss.includes("markets")) s.rss.push("markets");
    if (event?.target === briefing) s.briefing = briefing.checked;
    const feeds = [marketNames(plan), ...s.rss.map(id => feedName(id) || id),
      ...s.extras.filter(x => x !== "tech-index").map(id => feedName(id) || id),
      ...(s.hacker_news ? ["Hacker News"] : []), ...s.topics].filter(Boolean);
    find(".plan-feeds").textContent = feeds.join(" · ") || "No feeds";
    find(".plan-hours").textContent = "Working hours · " + scheduleHours(state?.hours);
    const impact = [s.briefing ? "Findings keeps the latest briefing. No alerts are sent." :
      alerts === "local" ? "Results stay local." : "Uses your profile’s alert settings."];
    if (existing) {
      if (!existing.enabled) impact.push("This project will stay paused.");
      else if (state?.mode === "paused" || state?.mode === "stopped") impact.push("Research will stay " + state.mode + ".");
      if (existing.id === "default") impact.push("Edit the main project’s name and task in Instructions.");
    }
    if (!existing && !s.calendar && window && !state.hours.open) impact.push("Checks resume at " + window.start + ".");
    if (!existing && action !== "add" && enabled.length) impact.push("Also starts " + enabled.map(m => m.built_in ? m.alert_label : m.name).join(", ") + ".");
    find(".plan-impact").textContent = impact.join(" ");
    const hasFeeds = s.markets.length || existing && s.plugins?.length;
    submit.disabled = !state || !!turn.saving || !editor.validate() || !hasFeeds;
    find(".plan-error").textContent = hasFeeds ? turn.error || "" : "Add a symbol or a futures contract.";
  }
  for (const el of [symbols,futures,news,briefing]) el.oninput = updateCard;
  updateCard();
  submit.textContent = turn.saving ? "Saving…" : ({
    update:"Save changes", add:"Schedule", start:"Schedule & start research", resume:"Schedule & resume research", restart:"Schedule & restart research"
  })[action];
  if (turn.saving) for (const el of card.elements) el.disabled = true;
  cancel.onclick = () => { turn.cancelled = true; done(); };
  card.onsubmit = async e => {
    e.preventDefault();
    if (turn.saving || turn.project || turn.cancelled || !state) return;
    if (submit.disabled || !editor.validate()) return;
    const interval = s.calendar ? (existing?.settings.calendar ? existing.settings.interval : 86400) :
      Math.round(minutes.valueAsNumber * 60);
    const news_interval = existing && existing.settings.news_interval !== existing.settings.interval ?
      existing.settings.news_interval : interval;
    const operation = existing ? {action:"update", id:existing.id, revision:existing.revision} :
      {action:"create", from:plan.from, revision:plan.revision, active:enabled.map(m => m.revision)};
    turn.saving = true;
    for (const el of card.elements) el.disabled = true;
    submit.textContent = "Saving…";
    try {
      const result = await request("/api/schedules", {
        ...operation, model:plan.model, name:title.value.trim(), question:task.value.trim(),
        settings:{...s, interval, news_interval}, confirm:action, window, alerts
      }, 30000);
      turn.project = result.project;
      turn.error = result.error;
      turn.answer = result.error || ((existing ? "Updated “" : "Scheduled “") + result.project.name +
        "” · " + scheduleLabel(result.project.settings) + " · " + scheduleHours(state.hours) +
        (result.project.enabled ? "." : ". This project is still paused."));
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
