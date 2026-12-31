"use strict";

// Threads and drafts live only in this tab. Never persist private questions in
// browser storage, URLs, collection settings or scheduled jobs.
function projectWorkspace() {
  const input = $("question"), form = $("composer"), log = $("conversation");
  const threads = [], current = new Map();
  let thread, model, research;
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
    $("project-schedule").hidden = name !== "projects";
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
  $("schedule-question").onclick = () => {
    $("mandate-new").click();
    if (!$("new-mandate").open) return;
    const create = $("mandate-create");
    create.elements.question.value = input.value.trim();
    create.dataset.next = "schedule";
    $("new-feeds").open = true;
  };

  function status(state) {
    research = state;
    if (!selected) return;
    const start = $("schedule-start"), controls = $("research-toggle");
    const active = state?.watching || state?.scheduled;
    const frequency = "Every " + duration(selected.settings.interval);
    const label = !state ? "Checking status…" : !hasProfile ? "Setup needed" :
      !selected.enabled ? "Paused" : state.mode === "paused" ? "Research paused" :
      state.mode === "stopped" ? "Research stopped" : !active ? "Research idle" :
      !state.hours.open ? "Outside working hours" : "Scheduled";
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

  function chatPayload(question) {
    const payload = {id:thread.id, revision:selected.revision, model:currentModel, question, history:[]};
    // Keep complete exchanges, newest first when allocating the body budget.
    for (const turn of thread.turns.slice(-6).reverse()) {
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
    input.placeholder = thread?.turns.length ? "Ask a follow-up…" : "Ask anything…";
    $("chat-model").textContent = model?.name || "No chat model";
    $("chat-aws").hidden = !hosted;
    $("chat-region").required = hosted;
    $("chat-hint").hidden = !unavailable;
    $("chat-hint").textContent = unavailable ? "Run " + document.body.dataset.cli +
      " setup to choose an available chat model." : "";
    $("send").disabled = unavailable || !input.value.trim() || !!thread?.pending;
    $("schedule-question").hidden = !hasProfile || !input.value.trim();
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
    for (const {question, answer, sources} of thread.turns) {
      row(log, "You", question, "div");
      row(log, "Mo", answer, "div");
      if (!sources?.length) continue;
      let container = log.lastElementChild;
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
    if (thread.pending) {
      row(log, "You", thread.pending, "div");
      row(log, "Mo", "Checking the project snapshot and preparing your answer…", "div");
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
    $("project-result").textContent = activityResult(runHealth[m.id], lastChecks[m.id]).label;
    status(research);
    recent();
  }

  form.onsubmit = async e => {
    e.preventDefault();
    if ($("send").disabled || !thread || thread.key !== key(selected.id)) return;
    const chat = thread, question = input.value.trim();
    const payload = chatPayload(question);
    if (model.backend === "bedrock") {
      payload.region = $("chat-region").value.trim();
      if (!confirm("Send this question, recent messages, project instructions, run status and the public snapshot to Amazon Bedrock in " +
        payload.region + "? AWS charges may apply. Cross-region models can process data in other regions.")) return;
    }
    chat.pending = question;
    chat.draft = chat.error = "";
    if (threads.includes(chat)) threads.splice(threads.indexOf(chat), 1);
    threads.unshift(chat);
    render();
    recent();
    try {
      const {answer, sources} = await request("/api/chat", payload, 600000);
      chat.turns.push({question, answer, sources});
    } catch (err) {
      chat.error = err.message;
      if (!chat.draft) chat.draft = question;
    } finally {
      chat.pending = "";
      if (chat === thread) render();
      recent();
    }
  };
  return {item, page, open, refresh, status, model(value) { model = value; }};
}
