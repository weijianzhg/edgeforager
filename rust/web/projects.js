"use strict";

// Threads and drafts live only in this tab. Never persist private questions in
// browser storage or URLs. Only an approved recurring task is saved.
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
    if (open) $("new-chat").focus();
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
    const titles = {findings: "Findings", reports: "Saved reports", reviews: "For review",
      system: "Activity", hours: "Working hours", alerts: "Alerts", schedule: "Schedule",
      collection: "Data feeds", private: "Instructions", files: "Private files"};
    $("page-title").textContent = titles[name] || selected?.name || "Projects";
    $("project-schedule").hidden = $("workflow-open").hidden = name !== "projects";
    workflow.page(name);
    menu(false);
  }

  // Switching model routes must never forward an earlier local conversation.
  const key = id => JSON.stringify([id, model?.id, model?.backend]);
  function open(project, chat = current.get(key(project.id))) {
    if (savingMandate) return;
    if (project.id !== selected.id && draftChanged() && !confirm("Discard unsaved changes and switch projects?")) return;
    if (chat) current.set(key(project.id), chat);
    if (project.id !== selected.id) chooseMandate(project);
    else refresh();
    location.hash = "/projects";
    menu(false);
    requestAnimationFrame(() => input.focus());
  }
  $("new-chat").onclick = () => {
    if (selected) open(selected, {id: selected.id, turns: [], draft: ""});
  };
  $("project-findings").onclick = () => { if (selected) findingMandate.value = selected.id; };
  $("schedule-question").onclick = () => submit(input.value.trim(), true);
  function status(state, jobs) {
    research = state;
    if (!selected) return;
    const start = $("schedule-start"), controls = $("research-toggle");
    const active = state?.watching || state?.scheduled;
    const frequency = scheduleLabel(selected.settings);
    const label = !state ? "Checking status…" : !hasProfile ? "Setup needed" :
      !selected.enabled ? "Paused" : state.mode === "paused" ? "Research paused" :
      state.mode === "stopped" ? "Research stopped" : !active ? "Research idle" :
      !state.hours.open ? "Outside working hours" : "Scheduled";
    workflow.status(label, jobs);
    $("project-frequency").textContent = frequency + " · " + label;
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
    // Keep complete exchanges, newest first when allocating the body budget.
    for (const turn of previous.filter(t => !t.edit).slice(-6).reverse()) {
      payload.history.unshift({question:turn.question, answer:schedule ? "" : turn.answer});
      if (new TextEncoder().encode(JSON.stringify(payload)).length > 30000) {
        payload.history.shift();
        break;
      }
    }
    return payload;
  }

  function compose() {
    const hosted = model?.backend === "bedrock";
    const editing = !!scheduleEditContext(input.value.trim(), thread?.turns.at(-1));
    const unavailable = !hasProfile || !editing && (!model || (model.backend === "llama-server" && !model.installed));
    input.disabled = !hasProfile;
    input.placeholder = thread?.turns.length ? "Ask a follow-up or say “Schedule this every 10 minutes”…" : "Ask a question or describe a recurring check…";
    $("chat-model").textContent = model?.name || "No chat model";
    $("chat-aws").hidden = !hosted || editing;
    $("chat-region").required = hosted && !editing;
    $("chat-hint").hidden = !unavailable;
    $("chat-hint").textContent = unavailable ? "Run " + document.body.dataset.cli +
      " setup to choose an available chat model." : "";
    $("send").disabled = unavailable || !input.value.trim() || !!thread?.pending;
    $("schedule-question").hidden = !hasProfile || editing || !input.value.trim() || scheduleRequest(input.value.trim());
    $("schedule-question").disabled = $("send").disabled;
    $("chat-error").hidden = !thread?.error;
    $("chat-error").textContent = thread?.error || "";
  }
  input.oninput = () => {
    thread.draft = input.value;
    compose();
  };
  input.onkeydown = e => {
    if (e.key !== "Enter" || e.isComposing || e.shiftKey) return;
    e.preventDefault();
    if (!$("send").disabled) form.requestSubmit();
  };

  function render() {
    const started = thread.turns.length || thread.pending;
    $("chat-intro").hidden = $("project-info").hidden = !!started;
    $("projects").classList.toggle("started", !!started);
    log.replaceChildren();
    const chat = thread;
    for (const [i, turn] of chat.turns.entries()) {
      const {question, answer, sources} = turn;
      row(log, "You", question, "div");
      row(log, "Mo", turn.cancelled ? (turn.edit ? "Changes discarded. The saved schedule is unchanged." : "Schedule cancelled. Nothing changed.") : answer, "div");
      const reply = log.lastElementChild;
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
      if (turn.choices?.length && i === chat.turns.length-1 && !chat.pending) {
        for (const m of turn.choices) {
          const choice = document.createElement("button");
          choice.className = "schedule-choice";
          choice.textContent = m.name;
          const label = document.createElement("small");
          label.textContent = scheduleLabel(m.settings) + (m.enabled ? "" : " · Paused");
          choice.append(label);
          choice.onclick = () => submit(m.name, true, chat.turns, true,
            {id:m.id, revision:m.revision, request:question});
          reply.append(choice);
        }
      } else if (turn.project) {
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
      } else if (!turn.schedule) {
        const button = item("clock", "Schedule this");
        button.className = "chat-schedule";
        button.disabled = !!chat.pending;
        button.onclick = () => submit("Schedule this for me", true, chat.turns.slice(0,i+1), true);
        reply.append(button);
      }
    }
    if (thread.pending) {
      row(log, "You", thread.pending, "div");
      row(log, "Mo", thread.editing ? "Looking up your saved schedule…" : thread.planning ? "Writing the task and choosing feeds and a frequency…" : "Checking the project snapshot and preparing your answer…", "div");
    }
    input.value = thread.draft;
    compose();
    if (started && !$("projects").hidden) log.lastElementChild.scrollIntoView({block: "nearest"});
    if (!started && !$("projects").hidden) window.scrollTo(0, 0);
  }

  function recent() {
    const list = $("chat-list");
    list.replaceChildren();
    for (const t of threads) {
      const project = roster.find(m => m.id === t.id);
      const title = t.turns[0]?.question || t.pending;
      if (!project || !title || t.key !== key(t.id)) continue;
      const button = item("chat", title);
      button.title = project.name + " · " + title;
      button.onclick = () => open(project, t);
      button.setAttribute("aria-pressed", String(thread === t));
      list.append(button);
    }
    $("recents").hidden = !list.childElementCount;
  }

  function refresh() {
    const m = selected;
    const scope = key(m.id);
    if (!current.has(scope)) current.set(scope, {id:m.id, turns:[], draft:""});
    if (thread !== current.get(scope)) {
      thread = current.get(scope);
      thread.key = scope;
      render();
    } else compose();
    if (document.body.dataset.page === "projects") $("page-title").textContent = m.name;
    $("project-name").textContent = m.name;
    $("project-question").textContent = m.question || "Set instructions";
    $("project-feeds").textContent = marketNames(m) || "Choose feeds";
    $("project-result").textContent = m.settings.briefing && runHealth[m.id]?.status === "Completed" ?
      "Read latest briefing" : activityResult(runHealth[m.id], lastChecks[m.id]).label;
    workflow.refresh(m);
    status(research);
    recent();
  }

  form.onsubmit = async e => {
    e.preventDefault();
    const question = input.value.trim();
    const last = thread?.turns.at(-1);
    const followUp = last?.schedule && !last.cancelled && !last.project &&
      (last.clarification || /^(?:instead|change|make it|use|actually|try|switch|add|at|only on)\b/i.test(question));
    return submit(question, scheduleRequest(question) || !!followUp);
  };
  async function submit(question, schedule, previous = thread.turns, keepDraft = false, choice = null) {
    if (!question || !thread || thread.pending || thread.key !== key(selected.id) || !hasProfile) return;
    const chat = thread, last = previous.at(-1);
    const edit = choice || scheduleEditContext(question, last);
    if (!edit && !model) return;
    if (!edit && model.backend === "bedrock" && !$("chat-region").reportValidity()) return;
    if (edit) schedule = true;
    // Resolve saved schedules locally, without sending any history to a model.
    const payload = edit ? {id:thread.id, question:edit.request || question, schedule, edit} :
      chatPayload(question, schedule, previous);
    if (!edit && schedule && previous.some(t => !t.edit) && !payload.history.length) {
      chat.error = "Please restate the question and frequency in a shorter message.";
      compose();
      return;
    }
    if (!edit && model.backend === "bedrock") {
      payload.region = $("chat-region").value.trim();
      const scope = schedule ? "this scheduling request and recent user questions" :
        "this question, recent messages, project instructions, run status and the public snapshot";
      if (!confirm("Send " + scope + " to Amazon Bedrock in " +
        payload.region + "? AWS charges may apply. Cross-region models can process data in other regions.")) return;
    }
    chat.pending = question;
    chat.planning = schedule;
    chat.editing = !!edit;
    chat.error = "";
    if (!keepDraft) chat.draft = "";
    if (threads.includes(chat)) threads.splice(threads.indexOf(chat), 1);
    threads.unshift(chat);
    render();
    recent();
    try {
      const response = await request("/api/chat", payload, 600000);
      if (response.existing) {
        const plan = {...response, minutes:response.settings.calendar ? 15 : response.settings.interval/60};
        if (edit?.follow && last.plan && !last.project) {
          const {calendar, interval, news_interval} = plan.settings;
          plan.settings = {...last.plan.settings, calendar, interval, news_interval};
          plan.question = last.plan.question;
          plan.name = last.plan.name;
        }
        chat.turns.push({question, schedule:true, edit:true, plan, answer:response.answer});
      } else if (edit) {
        chat.turns.push({question, schedule:true, edit:true, answer:response.answer, choices:response.choices});
      } else if (schedule && response.settings) {
        let name = response.name;
        for (let i = 2; roster.some(m => m.name.toLowerCase() === name.toLowerCase()); i++) {
          name = response.name.slice(0, 72) + " (" + i + ")";
        }
        const plan = {...response, name, minutes:response.settings.calendar ? 15 : response.settings.interval/60,
          from:payload.id, revision:payload.revision, model:payload.model};
        chat.turns.push({question, schedule, plan, answer:"Here’s the schedule I suggest."});
      } else {
        chat.turns.push({question, schedule, answer:response.clarification || response.answer,
          clarification:response.clarification, sources:response.sources});
      }
    } catch (err) {
      chat.error = err.message;
      if (!keepDraft && !chat.draft) chat.draft = question;
    } finally {
      chat.pending = "";
      if (chat === thread) render();
      recent();
    }
  };
  return {item, page, open, refresh, status, model(value, delivery) { model = value; alerts = delivery; }};
}
