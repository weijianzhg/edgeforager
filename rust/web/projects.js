"use strict";

function projectOutput(m) {
  const s = m?.settings;
  if (!s?.markets?.length && !s?.plugins?.length) return "";
  if (m.agent?.trails_bps != null) return "Benchmark comparison";
  if (s.extras?.includes("market-insights")) return "Market report";
  if (s.extras?.includes("event-moves")) return "Contract price changes";
  if (!s.markets?.length) return "Provider readings";
  return s.briefing ? "Briefing in Findings" : "Research findings";
}

function nextRunText(m, state, now = Date.now()) {
  if (!m?.enabled) return "Project paused";
  if (!state) return "Checking schedule…";
  if (!state.configured) return "Setup needed";
  if (state.mode !== "enabled") return state.mode === "paused" ? "Research paused" : "Research stopped";
  if (!state.watching && !state.scheduled) return "Research idle";
  if (!m.next_run) return m.settings?.calendar ? "Check working hours" : "Waiting for next check";
  if (Date.parse(m.next_run) <= now) return state.scheduled ? "Due on next timer check" : "Due now";
  // Dates and times belong to the research host, even on a traveling user's phone.
  const day = new Date(m.next_run.slice(0, 10)).toLocaleDateString("en-US",
    {timeZone:"UTC", weekday:"short", month:"short", day:"numeric"});
  const zone = m.next_run.slice(19).replace(/^\+00:00$/, "");
  const time = m.next_run.slice(11, m.settings?.interval < 60 && !m.settings?.calendar ? 19 : 16);
  const precision = state.scheduled || !m.settings?.calendar ? " around " : " at ";
  return "Next run " + day + precision + time + " UTC" + zone;
}

function savedScheduleSummary(m) {
  const next = nextRunText(m, projects.research);
  if (!m?.enabled || !m.next_run) return next.endsWith("…") ? next : next + ".";
  return [next, projectOutput(m)].filter(Boolean).join(" · ") + ".";
}

async function readChatStream(body, progress) {
  const reader = body.pipeThrough(new TextDecoderStream()).getReader();
  let pending = "";
  try {
    for (;;) {
      const {value, done} = await reader.read();
      if (done) throw Error("Connection lost before the answer arrived. Try again.");
      const lines = (pending + value).split("\n");
      pending = lines.pop();
      for (const line of lines) {
        const event = JSON.parse(line);
        if (event.error) throw Error(event.error);
        if (event.result) return event.result;
        progress(event);
      }
    }
  } finally {
    reader.releaseLock();
  }
}

function chatProgress(chat, event) {
  const phases = {
    refreshing: "Refreshing project data…",
    snapshot: "Checking the latest snapshot…",
    context: "Reading project instructions…",
    unavailable: "Snapshot unavailable. Checking the project…",
    inference: "Working on your answer…",
    generated: "Checking the response…",
    retry: "Rechecking the response format…",
  };
  if (event.phase === "draft") chat.partial = event.draft;
  if (["retry","inference"].includes(event.phase)) chat.partial = "";
  if (event.phase === "snapshot") chat.preview = event.sources;
  if (phases[event.phase]) chat.phase = phases[event.phase];
}

// Threads and drafts live only in this tab. Never persist private questions in
// browser storage or URLs. Only approved project changes are saved.
function projectWorkspace() {
  const input = $("question"), form = $("composer"), log = $("conversation");
  const workflow = projectWorkflow();
  const threads = [], current = new Map();
  let thread, model, research, alerts;
  const mobile = matchMedia("(max-width: 860px)");

  function menu(open) {
    $("sidebar").inert = mobile.matches && !open;
    $("workspace").inert = open;
    $("menu-shade").hidden = !open;
    $("menu-open").setAttribute("aria-expanded", String(open));
    if (open) $("sidebar").querySelector("nav button").focus();
  }
  $("menu-open").onclick = () => menu(true);
  $("menu-shade").onclick = () => menu(false);
  $("sidebar").addEventListener("click", e => {
    if (e.target.closest("button, a")) menu(false);
  });
  document.addEventListener("keydown", e => {
    if (e.key === "Escape" && !$("menu-shade").hidden) {
      menu(false);
      $("menu-open").focus();
    }
  });
  mobile.addEventListener("change", () => menu(false));
  menu(false);

  function item(icon, title) {
    const button = document.createElement("button"), label = document.createElement("span");
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    const use = document.createElementNS(svg.namespaceURI, "use");
    svg.setAttribute("class", "icon");
    svg.setAttribute("aria-hidden", "true");
    use.setAttribute("href", "#i-" + icon);
    svg.append(use);
    label.textContent = title;
    button.append(svg, label);
    return button;
  }

  function page(name) {
    const titles = {team:"Team", projects:"Projects", findings: "Findings", reports: "Saved reports", reviews: "For review",
      system: "Activity", defaults: "Default projects", hours: "Working hours", alerts: "Alerts", schedule: "Schedule",
      collection: "Data feeds", private: "Instructions", files: "Private files"};
    $("page-title").textContent = titles[name] || selected?.name || "Projects";
    $("all-projects").hidden = name !== "project";
    $("project-delete").hidden = name !== "project" || !hasProfile || !selected;
    recent();
    workflow.page(name);
    menu(false);
  }

  // Switching model routes must never forward an earlier local conversation.
  const key = id => JSON.stringify([id, model?.id, model?.backend]);
  function open(project, chat) {
    if (savingMandate) return;
    if (project.id !== selected?.id && draftChanged() && !confirm("Discard unsaved changes and switch projects?")) return;
    // Opening a project always lands on its overview. Only a deliberate
    // click on a project conversation should reopen the transcript.
    const previous = current.get(key(project.id));
    if (chat) current.set(key(project.id), chat);
    else if (previous?.turns.length || previous?.pending) current.delete(key(project.id));
    if (project.id !== selected?.id) chooseMandate(project);
    else refresh();
    location.hash = "/project";
    menu(false);
    requestAnimationFrame(() => {
      if (chat) input.focus();
      else window.scrollTo(0, 0);
    });
  }
  $("project-overview").onclick = () => open(selected);
  function library() {
    const list = $("project-list");
    const focus = list.contains(document.activeElement) && document.activeElement.dataset.id;
    list.replaceChildren();
    for (const m of roster) {
      const button = item("folder", m.name);
      button.dataset.id = m.id;
      const label = button.querySelector("span");
      const summary = document.createElement("small");
      summary.textContent = m.question || "Add instructions to guide your research";
      label.append(summary);
      const output = projectOutput(m);
      if (m.enabled && output) {
        const expected = document.createElement("small");
        expected.textContent = output;
        label.append(expected);
      }
      const meta = document.createElement("div"), timing = document.createElement("strong");
      timing.textContent = m.enabled ? scheduleLabel(m.settings) : "Paused";
      if (m.enabled) timing.className = "enabled";
      const result = document.createElement("small");
      result.textContent = activityResult(runHealth[m.id], lastChecks[m.id]).label;
      const next = document.createElement("small");
      next.className = "library-next";
      next.hidden = !m.enabled;
      meta.append(timing, next, result);
      button.append(meta);
      button.onclick = () => open(m);
      list.append(button);
      if (focus === m.id) button.focus({preventScroll:true});
    }
  }
  $("project-findings").onclick = () => { if (selected) findingMandate.value = selected.id; };
  $("schedule-question").onclick = () => submit(input.value.trim(), true);
  function status(state, jobs) {
    research = state;
    if (!selected) return;
    const buttons = $("project-list").children;
    roster.forEach((m, i) => {
      if (m.enabled) buttons[i].querySelector(".library-next").textContent = nextRunText(m, state);
    });
    // The saved revision can stay the same across many scheduled checks.
    const saved = roster.find(m => m.id === selected.id && m.revision === selected.revision) || selected;
    const nextRun = saved.enabled ? nextRunText(saved, state) : "";
    const output = projectOutput(saved);
    const start = $("schedule-start"), controls = $("research-toggle");
    const active = state?.watching || state?.scheduled;
    const frequency = scheduleLabel(selected.settings);
    const label = !state ? "Checking status…" : !hasProfile ? "Setup needed" :
      !selected.enabled ? "Paused" : state.mode === "paused" ? "Research paused" :
      state.mode === "stopped" ? "Research stopped" : !active ? "Research idle" :
      !state.hours.open ? "Outside working hours" : "Scheduled";
    workflow.status(label, jobs);
    $("project-frequency").textContent = !selected.settings.markets.length && !selected.settings.plugins?.length ?
      "Not scheduled" : frequency + " · " + label;
    const summary = [nextRun === label ? "" : nextRun, output].filter(Boolean).join(" · ");
    $("project-next").textContent = $("schedule-next").textContent = summary;
    $("schedule-status").textContent = label + " · " + frequency;
    start.hidden = !state || !selected.enabled || controls.hidden || controls.value === "pause";
    start.disabled = controls.disabled;
    start.textContent = controls.textContent;
    $("schedule-help").textContent = !state ? "Waiting for dashboard status." :
      !hasProfile ? "Run " + document.body.dataset.cli + " setup to create a profile." :
      !selected.question.trim() ? "Add instructions for Mo to run on this schedule." :
      !selected.enabled ? "Review the public feeds, then enable the schedule for this project." :
      !start.hidden && !start.disabled ? "Starting research runs all enabled projects during working hours." :
      $("activity").textContent;
  }
  $("schedule-start").onclick = () => {
    if (draftChanged()) return message("Save or reset your edits before starting research.", true);
    $("research-toggle").click();
  };

  function chatPayload(question, schedule, previous) {
    const payload = {id:thread.id, revision:selected.revision, model:currentModel, question, history:[], schedule};
    const last = previous.at(-1);
    if (last?.plan?.settings && !last.project && !last.cancelled && last.plan.existing.revision === selected.revision) {
      payload.draft = pendingChanges(last.plan);
    }
    // Keep complete exchanges, newest first when allocating the body budget.
    for (const turn of previous.filter(t => !t.cancelled).slice(-6).reverse()) {
      payload.history.unshift({question:turn.question, answer:turn.answer});
      if (new TextEncoder().encode(JSON.stringify(payload)).length > 30000) {
        payload.history.shift();
        break;
      }
    }
    return payload;
  }

  function compose() {
    const hosted = model?.backend === "bedrock";
    const unavailable = !hasProfile || !model || (model.backend === "llama-server" && !model.installed);
    input.disabled = !hasProfile;
    input.placeholder = thread?.turns.length ? "Ask a follow-up…" : selected?.agent ?
      "Ask a question or test a rule…" : "Ask, test an idea or suggest a change…";
    $("chat-model").textContent = model ? "OpenClaw · " + model.name : "No chat model";
    $("chat-aws").hidden = !hosted;
    $("chat-region").required = hosted;
    $("chat-hint").hidden = !unavailable;
    $("chat-hint").textContent = unavailable ? "Run " + document.body.dataset.cli +
      " setup to choose an available chat model." : "";
    $("send").disabled = unavailable || !input.value.trim() || !!thread?.pending;
    $("schedule-question").hidden = !!selected?.agent || !hasProfile || !input.value.trim();
    $("schedule-question").disabled = $("send").disabled;
    $("chat-error").hidden = !thread?.error;
    $("chat-error").textContent = thread?.error || "";
  }
  let preparedAt = -Infinity;
  input.oninput = () => {
    thread.draft = input.value;
    compose();
    if (!thread.pending && input.value.trim() && model?.backend === "llama-server"
        && performance.now() - preparedAt > 45000) {
      preparedAt = performance.now();
      request("/api/chat/prepare", {model:currentModel}).catch(() => {});
    }
  };
  input.onkeydown = e => {
    if (e.key !== "Enter" || e.isComposing || e.shiftKey) return;
    e.preventDefault();
    if (!$("send").disabled) form.requestSubmit();
  };

  function render() {
    const started = thread.turns.length || thread.pending;
    $("project-overview").hidden = !started;
    $("chat-heading").hidden = $("chat-intro").hidden = !!started;
    $("project").classList.toggle("started", !!started);
    log.replaceChildren();
    const chat = thread;
    for (const [i, turn] of chat.turns.entries()) {
      const {question, answer, sources} = turn;
      row(log, "You", question, "div");
      row(log, turn.trial ? "Mo · One-time test" : "Mo", turn.cancelled ? "Draft discarded. Nothing changed." : answer, "div");
      const reply = log.lastElementChild;
      if (turn.warning || turn.tools?.length || turn.trial) {
        const detail = document.createElement("small");
        detail.textContent = turn.warning || "OpenClaw · " + (turn.tools?.includes("exec") ? "Used the sandbox" : "Read project context") + (turn.trial ? " · No changes saved" : "");
        reply.append(detail);
      }
      if (sources?.length) {
        let container = reply;
        if (sources.length > 3) {
          const details = document.createElement("details"), title = document.createElement("summary");
          title.textContent = "View sources and observation times";
          details.append(title);
          container.append(details);
          container = details;
        }
        for (const line of sources) {
          const source = document.createElement("small");
          source.textContent = line;
          container.append(source);
        }
      }
      if (turn.project) {
        const button = item("clock", "View schedule");
        button.className = "chat-schedule";
        button.onclick = () => {
          const saved = roster.find(m => m.id === turn.project.id);
          if (!saved) return message("Project unavailable. Refresh the dashboard.", true);
          chooseMandate(saved);
          location.hash = "/schedule";
        };
        reply.append(button);
        if (turn.error && turn.answer !== turn.error) reply.append(document.createTextNode(turn.error));
      } else if (turn.plan && !turn.cancelled) {
        if (turn.saving || i === chat.turns.length-1 && !chat.pending) {
          reply.append(scheduleDraftCard(turn, research, alerts, () => { if (thread === chat) render(); }));
        } else {
          reply.querySelector("p").textContent = "Previous draft · " + turn.plan.name;
        }
      } else if (!turn.cancelled && !selected.agent) {
        const button = item("clock", "Schedule this");
        button.className = "chat-schedule";
        button.disabled = !!chat.pending;
        button.onclick = () => submit("Schedule this for me", true, chat.turns.slice(0,i+1), true);
        reply.append(button);
      }
    }
    if (thread.pending) {
      row(log, "You", thread.pending, "div");
      row(log, "Mo", chat.phase, "div");
      const preview = document.createElement("div");
      preview.className = "source-preview";
      log.lastElementChild.append(preview);
      showProgress(chat);
      const elapsed = document.createElement("small");
      elapsed.className = "elapsed";
      elapsed.setAttribute("aria-hidden", "true");
      log.lastElementChild.append(elapsed);
      showElapsed(chat);
    }
    input.value = thread.draft;
    compose();
    if (started && !$("project").hidden) log.lastElementChild.scrollIntoView({block: "nearest"});
    if (!started && !$("project").hidden) window.scrollTo(0, 0);
  }

  function showProgress(chat) {
    if (chat !== thread || !chat.pending) return;
    const preview = log.querySelector(".source-preview");
    if (!preview) return;
    preview.previousElementSibling.textContent = chat.partial || chat.phase;
    preview.parentElement.querySelector("b").textContent = chat.partial ? "Mo · Draft" : "Mo";
    if (!chat.preview?.length || preview.childElementCount) return;
    for (const label of chat.preview) {
      const line = document.createElement("small");
      line.textContent = label;
      preview.append(line);
    }
    if (!$("project").hidden) preview.parentElement.scrollIntoView({block:"nearest"});
  }

  function showElapsed(chat) {
    if (chat !== thread || !chat.pending) return;
    const elapsed = log.querySelector(".elapsed");
    if (elapsed) elapsed.textContent = Math.floor((performance.now() - chat.since)/1000) + "s elapsed";
  }

  function recent() {
    const list = $("chat-list");
    list.replaceChildren();
    for (const t of threads) {
      const project = roster.find(m => m.id === t.id);
      const title = t.turns[0]?.question || t.pending;
      if (!project || project.id !== selected?.id || !title || t.key !== key(t.id)) continue;
      const button = item("chat", title);
      button.title = project.name + " · " + title;
      button.onclick = () => open(project, t);
      button.setAttribute("aria-pressed", String(thread === t));
      list.append(button);
    }
    $("recents").hidden = document.body.dataset.page !== "project" || !list.childElementCount;
  }

  function forget(id) {
    for (const [scope, chat] of current) if (chat.id === id) current.delete(scope);
    for (let i = threads.length - 1; i >= 0; --i) if (threads[i].id === id) threads.splice(i, 1);
  }

  function refresh() {
    const m = selected;
    library();
    $("no-projects").hidden = !!roster.length || !hasProfile;
    $("project-delete").hidden = document.body.dataset.page !== "project" || !hasProfile || !m;
    if (!m) {
      thread = null;
      log.replaceChildren();
      input.value = "";
      workflow.refresh(null);
      recent();
      return;
    }
    const scope = key(m.id);
    if (!current.has(scope)) current.set(scope, {id:m.id, turns:[], draft:""});
    if (thread !== current.get(scope)) {
      thread = current.get(scope);
      thread.key = scope;
      render();
    } else compose();
    if (document.body.dataset.page === "project") $("page-title").textContent = m.name;
    const empty = !m.settings.markets.length && !m.settings.plugins?.length;
    $("project").classList.toggle("empty-project", empty);
    $("project").classList.toggle("needs-instructions", !m.question);
    $("project-name").textContent = m.name;
    $("project-question").textContent = m.question || "Add instructions";
    $("project-feeds").textContent = marketNames(m) || "Add data feeds";
    $("project-result").textContent = m.settings.briefing && runHealth[m.id]?.status === "Completed" ?
      "Read latest briefing" : activityResult(runHealth[m.id], lastChecks[m.id]).label;
    workflow.refresh(m);
    status(research);
    recent();
  }

  form.onsubmit = async e => {
    e.preventDefault();
    return submit(input.value.trim(), false);
  };
  async function submit(question, schedule, previous = thread.turns, keepDraft = false) {
    if (!question || !thread || thread.pending || thread.key !== key(selected.id) || !hasProfile || !model) return;
    const chat = thread;
    const payload = chatPayload(question, schedule, previous);
    if (model.backend === "bedrock") {
      if (!$("chat-region").reportValidity()) return;
      payload.region = $("chat-region").value.trim();
      if (!confirm("Send this question, recent messages, pending changes, project instructions, run status and public snapshot to Amazon Bedrock in " +
        payload.region + "? AWS charges may apply. Cross-region models can process data in other regions.")) return;
    }
    chat.pending = question;
    chat.partial = "";
    chat.phase = "Checking this project…";
    chat.preview = [];
    chat.since = performance.now();
    const timer = setInterval(() => showElapsed(chat), 1000);
    chat.error = "";
    if (!keepDraft) chat.draft = "";
    if (threads.includes(chat)) threads.splice(threads.indexOf(chat), 1);
    threads.unshift(chat);
    render();
    recent();
    try {
      const response = await request("/api/chat", payload, 600000, event => {
        chatProgress(chat, event);
        showProgress(chat);
      });
      const turn = {question, answer:response.answer, tools:response.tools, trial:response.trial,
        warning:response.warning, sources:response.sources};
      if (response.existing) {
        if (response.existing.id !== payload.id || response.existing.revision !== payload.revision) throw Error("Project changed. Ask again.");
        turn.plan = {...response, model:payload.model};
        if (response.settings) turn.plan.minutes = response.settings.calendar ? 15 : response.settings.interval/60;
      }
      chat.turns.push(turn);
    } catch (err) {
      chat.error = err.message === "Invalid local request"
        ? "Your dashboard session expired. Copy your question, refresh this page and try again."
        : err.name === "TypeError" ? "Lost the dashboard connection. Try sending again." : err.message;
      if (!keepDraft && !chat.draft) chat.draft = question;
    } finally {
      clearInterval(timer);
      chat.pending = "";
      chat.partial = "";
      chat.preview = [];
      if (chat === thread) render();
      recent();
    }
  };
  return {item, page, open, refresh, forget, status, get research() { return research; },
    model(value, delivery) { model = value; alerts = delivery; }};
}
