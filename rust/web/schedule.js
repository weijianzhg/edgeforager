"use strict";

function scheduleNews(s) {
  return s.extras?.includes("event-moves")
    ? {list:"extras", key:"event-news", label:"Related news"}
    : {list:"rss", key:"markets", label:"Market headlines"};
}

// Carry the editable card into a follow-up. Never forward provider
// configuration, internal IDs, credentials, or a second project's state.
function pendingChanges(plan) {
  const s = plan.settings;
  const news = scheduleNews(s);
  return {
    name:plan.name, instructions:plan.question,
    stocks:s.markets.includes("stocks") ? s.stocks : [],
    commodities:s.markets.includes("commodities") ? s.commodities : [],
    news:s[news.list].includes(news.key), crypto:s.markets.includes("crypto"),
    events:s.markets.includes("prediction-markets"), briefing:!!s.briefing,
    ...(s.calendar ? {calendar:s.calendar} : s.interval % 60 === 0 ? {minutes:s.interval/60} : {})
  };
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

function scheduleValues(saved, fields, calendar) {
  // Clock schedules hide the interval fields. Keep their saved values on
  // load, reset and time edits, even for calendars created outside this form.
  const retention_days = fields.retention_days.valueAsNumber;
  if (calendar) {
    const {interval, news_interval} = saved.calendar ? saved : {interval:86400, news_interval:86400};
    return {interval, news_interval, retention_days, calendar};
  }
  return {interval:fields.interval.valueAsNumber, news_interval:fields.news_interval.valueAsNumber, retention_days, calendar};
}

function projectScheduleLabel({enabled, settings}) {
  if (!enabled) return "Paused";
  if (!settings.calendar) return scheduleLabel(settings);
  const {days, times} = settings.calendar;
  const label = dayLabel(days);
  const when = label.length > 10 ? days.length + " days/week" : label;
  return when + (times.length === 1 ? " at " + times[0] : " · " + times.length + " times");
}
function scheduleHours(hours) {
  const zone = hours?.host_time.match(/UTC[^)]*/)?.[0].replace("UTC+00:00", "UTC") || "host time";
  const w = hours?.window;
  return (w ? w.start + "–" + w.end : "All day") + " " + zone;
}

// Compare the live draft with the saved project, even after several chat turns.
function proposalChanges(plan) {
  const saved = plan.existing, before = pendingChanges(saved), after = pendingChanges(plan);
  const rows = [];
  const previous = scheduleLabel(saved.settings), proposed = scheduleLabel(plan.settings);
  if (plan.activate || previous !== proposed)
    rows.push(["Schedule", plan.activate ? "Paused" : previous, proposed]);
  if (before.name !== after.name.trim()) rows.push(["Name", before.name, after.name.trim()]);
  if (before.instructions !== after.instructions.trim())
    rows.push(["Instructions", before.instructions, after.instructions.trim() || "Clear instructions"]);
  for (const [key,label] of [["stocks","Stocks and ETFs"], ["commodities","Futures"]]) {
    const from = before[key].join(", "), to = after[key].join(", ");
    if (from !== to) rows.push([label, from, to || "None"]);
  }
  for (const [key,label] of [["news",scheduleNews(plan.settings).label], ["crypto","Base WETH/USDC"], ["events","Polymarket"]]) {
    if (before[key] !== after[key]) rows.push([label, before[key] ? "On" : "Off", after[key] ? "On" : "Off"]);
  }
  if (before.briefing !== after.briefing)
    rows.push(["Output", before.briefing ? "Market briefing" : "Research", after.briefing ? "Market briefing" : "Research"]);
  return rows;
}

function renderProposal(summary, rows) {
  summary.replaceChildren();
  for (const [label, from, to] of rows) {
    const term = document.createElement("dt"), value = document.createElement("dd");
    term.textContent = label;
    if (from && label === "Instructions") {
      const previous = document.createElement("details"), title = document.createElement("summary");
      title.textContent = "Previous instructions";
      previous.append(title, from);
      value.append(to, previous);
    } else {
      if (from) {
        const old = document.createElement("span");
        old.textContent = from + " → ";
        value.append(old);
      }
      value.append(to);
    }
    summary.append(term,value);
  }
}

// The write already succeeded. A refresh failure must not offer a second submit.
async function refreshApprovedProject(turn) {
  try {
    showActivity(await update());
    if (!turn.error && turn.plan.toggle !== false)
      turn.answer += " " + savedScheduleSummary(roster.find(m => m.id === turn.project.id) || turn.project);
  } catch { turn.error ||= "Refresh to see the saved change."; }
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

function scheduleToggleCard(turn, state, done) {
  const {existing, toggle} = turn.plan;
  const card = $("schedule-card").content.firstElementChild.cloneNode(true);
  const header = card.querySelector("header"), impact = card.querySelector(".plan-impact");
  const error = card.querySelector(".plan-error"), footer = card.querySelector("footer");
  const hours = card.querySelector(".plan-hours");
  card.replaceChildren(header, hours, impact, error, footer);
  const action = toggle ? "Enable schedule" : "Pause schedule";
  header.querySelector("strong").textContent = action + " · " + existing.name;
  hours.textContent = scheduleLabel(existing.settings) + " · " + scheduleHours(state?.hours);
  impact.textContent = toggle ? "Use the saved feeds when research is running during working hours. " + marketNames(existing) :
    "Only this project will pause. A running check may finish.";
  error.textContent = turn.error || "";
  const save = footer.querySelector(".primary"), cancel = footer.querySelector("[type=button]");
  save.textContent = turn.saving ? "Saving…" : action;
  save.disabled = cancel.disabled = !!turn.saving;
  cancel.onclick = () => { turn.cancelled = true; done(); };
  card.onsubmit = async event => {
    event.preventDefault();
    if (turn.saving || turn.project || turn.cancelled) return;
    turn.saving = save.disabled = cancel.disabled = true;
    try {
      turn.project = await request("/api/mandates", {action:"enable", id:existing.id, revision:existing.revision, enabled:toggle});
      turn.answer = existing.name + (toggle ? " is enabled." : " is paused.");
      turn.error = "";
      await refreshApprovedProject(turn);
    } catch (e) { turn.error = e.message; }
    finally { turn.saving = false; done(); }
  };
  return card;
}

function scheduleDraftCard(turn, state, alerts, done) {
  if (typeof turn.plan.toggle === "boolean") return scheduleToggleCard(turn, state, done);
  const plan = turn.plan;
  const card = $("schedule-card").content.firstElementChild.cloneNode(true);
  const find = selector => card.querySelector(selector);
  const title = card.elements.namedItem("title"), minutes = card.elements.minutes;
  title.value = plan.name;
  minutes.value = plan.minutes;
  const s = plan.settings, existing = plan.existing, activate = !!plan.activate;
  const {task, symbols, futures, news, crypto, events, briefing} = card.elements;
  find("header strong").textContent = (activate ? "Schedule" : "Review changes") + " · " + existing.name;
  const moves = s.extras.includes("event-moves"), insights = s.extras.includes("market-insights");
  const headlines = scheduleNews(s);
  if (moves || insights) {
    // An existing specialist monitor keeps its workflow. Only offer its
    // supported inputs, even when the user edits the proposed card by hand.
    for (const input of [events,crypto,briefing,...(moves ? [symbols,futures] : [news])])
      input.closest("label").hidden = true;
    if (moves) news.closest("label").querySelector("span").textContent = "Include related news";
  }
  // Legacy projects can have a custom interval in seconds.
  if (!s.calendar && s.interval % 60) { minutes.min = "0"; minutes.step = "any"; }
  task.value = plan.question;
  symbols.value = s.markets.includes("stocks") ? s.stocks.join(", ") : "";
  futures.value = s.markets.includes("commodities") ? s.commodities.join(", ") : "";
  news.checked = s[headlines.list].includes(headlines.key);
  crypto.checked = s.markets.includes("crypto");
  events.checked = s.markets.includes("prediction-markets");
  briefing.checked = !!s.briefing;
  if (!activate && !existing.enabled) task.required = false;
  const enabled = roster.filter(m => m.enabled);
  const action = !activate ? "update" : state?.mode === "paused" ? "resume" : state?.mode === "stopped" ? "restart" :
    state?.watching || state?.scheduled ? "add" : "start";
  const window = state?.hours.window || null;
  const submit = find(".primary"), cancel = find("footer button[type=button]");
  const edit = find(".plan-editor");
  const editor = repeatEditor(card, s.calendar, () => state?.hours, calendar => {
    s.calendar = calendar;
    if (!calendar) s.interval = Math.round(minutes.valueAsNumber * 60);
    updateCard();
  });
  function updateCard(event) {
    plan.name = title.value;
    plan.question = task.value;
    if (event?.target === minutes) {
      plan.minutes = minutes.value;
      s.interval = Math.round(minutes.valueAsNumber * 60);
    }
    for (const [input, key] of [[symbols,"stocks"],[futures,"commodities"]]) {
      if (event?.target !== input) continue;
      s[key] = [...new Set(input.value.toUpperCase().split(/[\s,]+/).filter(Boolean))];
      if (!s[key].length) s.markets = s.markets.filter(k => k !== key);
      else if (!s.markets.includes(key)) s.markets.push(key);
    }
    for (const [input, list, key] of [[news, headlines.list, headlines.key], [events, "markets", "prediction-markets"], [crypto, "markets", "crypto"]]) {
      if (event?.target !== input) continue;
      if (!input.checked) s[list] = s[list].filter(k => k !== key);
      else if (!s[list].includes(key)) s[list].push(key);
    }
    if (event?.target === briefing) s.briefing = briefing.checked;
    const feeds = [marketNames(plan), ...s.rss.map(id => feedName(id) || id),
      ...s.extras.filter(x => !["tech-index","market-insights","event-moves","event-news"].includes(x)).map(id => feedName(id) || id),
      ...(s.hacker_news ? ["Hacker News"] : []), ...s.topics].filter(Boolean);
    find(".plan-feeds").textContent = feeds.join(" · ") || "No feeds";
    const changes = proposalChanges(plan);
    renderProposal(find(".plan-changes"), changes);
    const hours = find(".plan-hours");
    hours.hidden = !changes.some(([label]) => label === "Schedule") && !edit.open;
    hours.textContent = "Working hours · " + scheduleHours(state?.hours);
    const impact = [s.briefing ? "Public feeds only. Briefings skip private files and alerts." :
      alerts === "local" ? "Results stay local." : "Uses your profile’s alert settings."];
    if (activate) impact.push("Enables this project.");
    else if (!existing.enabled) impact.push("This project will stay paused.");
    else if (state?.mode === "paused" || state?.mode === "stopped") impact.push("Research will stay " + state.mode + ".");
    if (moves && (edit.open || task.value.trim() !== existing.question))
      impact.push("Instructions describe the monitor. Price and liquidity thresholds stay fixed.");
    if (activate && !s.calendar && window && !state.hours.open) impact.push("Checks resume at " + window.start + ".");
    if (activate && action !== "add" && enabled.length) impact.push("Also starts " + enabled.map(m => m.built_in ? m.alert_label : m.name).join(", ") + ".");
    find(".plan-impact").textContent = impact.join(" ");
    const needsMarket = s.rss.length || s.extras.length || s.hacker_news || ((activate || existing.enabled) && !s.plugins?.length);
    const hasFeeds = s.markets.length || !needsMarket;
    const textChange = ([label]) => label === "Name" || label === "Instructions";
    const splitSave = existing.id === "default" && changes.some(textChange) && !changes.every(textChange);
    const validSchedule = editor.validate();
    if (!validSchedule || !hasFeeds || !title.validity.valid || !task.validity.valid || !minutes.validity.valid) edit.open = true;
    if (!hasFeeds) find(".plan-inputs").open = true;
    submit.disabled = !state || !!turn.saving || !validSchedule || !hasFeeds || !changes.length || splitSave;
    find(".plan-error").textContent = !hasFeeds ? "Choose at least one market." :
      splitSave ? "Save the main project’s name and instructions separately from its feeds and schedule." :
      turn.error || (changes.length ? "" : "No changes to save.");
  }
  for (const el of [title,task,minutes,symbols,futures,news,crypto,events,briefing]) el.oninput = updateCard;
  edit.ontoggle = () => updateCard();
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
    const operation = {action:activate ? "activate" : "update", id:existing.id, revision:existing.revision};
    if (activate) operation.active = enabled.map(m => m.revision);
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
      turn.answer = result.error || ((activate ? "Scheduled “" : "Updated “") + result.project.name +
        (result.project.enabled ? "” · " + scheduleLabel(result.project.settings) + " · " + scheduleHours(state.hours) + "." :
          "”."));
      await refreshApprovedProject(turn);
    } catch (e) {
      turn.error = e.message;
    } finally {
      turn.saving = false;
      done();
    }
  };
  return card;
}
