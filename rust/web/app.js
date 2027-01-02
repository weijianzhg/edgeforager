"use strict";
const $ = (id) => document.getElementById(id);
const form = $("public-form"),
  privateForm = $("private-form");
const mo = $("mo"),
  animate = moMotion(mo);
let original,
  instructions,
  revision,
  lead,
  previewVersion = 0;
let previewTimer, celebration;
async function request(path, payload, timeout = 10000, progress) {
  const options = payload
    ? {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-EdgeForager": document.querySelector("meta[name=session]").content,
        },
        body: JSON.stringify(payload),
      }
    : {};
  if (progress) options.headers.Accept = "application/x-ndjson";
  options.signal = AbortSignal.timeout(timeout);
  const response = await fetch(path, options);
  if (progress && response.ok && response.headers.get("content-type")?.startsWith("application/x-ndjson"))
    return readChatStream(response.body, progress);
  let data = await response.json();
  if (response.ok) return data;
  // A local restart rotates the session. Retry files once, only on an
  // explicit pre-dispatch rejection. Keep the original project and revision.
  if (path !== "/api/files" || response.status !== 400 || !data.expired_session)
    throw Error(data.error || "Request failed");
  const page = await fetch("/", {mode:"same-origin", redirect:"error", cache:"no-store", signal:options.signal});
  const fresh = page.ok && new DOMParser().parseFromString(await page.text(), "text/html")
    .querySelector("meta[name=session]")?.content;
  if (!fresh || fresh === options.headers["X-EdgeForager"]) throw Error(data.error);
  document.querySelector("meta[name=session]").content = options.headers["X-EdgeForager"] = fresh;
  const retry = await fetch(path, options);
  data = await retry.json();
  if (!retry.ok) throw Error(data.error || "Request failed");
  return data;
}
function message(text, error = false, savedEditor = "") {
  const el = $("message");
  el.dataset.savedEditor = savedEditor;
  el.textContent = text;
  el.className = error ? "error" : "";
  el.hidden = !text;
  if (text) el.scrollIntoView({ block: "nearest" });
}
function showDirty(id, dirty) {
  $(id).textContent = dirty ? "Unsaved changes" : "";
  if (dirty && $("message").dataset.savedEditor === id) message("");
}
function alertPanel() {
  const form = $("a-form");
  const modes = [...$("a-mode").querySelectorAll("button")];
  const descriptions = {
    instant: "Send one alert per market, then wait for its cooldown before sending another.",
    daily: "Summarise qualifying markets on the first scan after 08:00 UTC. Skip empty days.",
    muted: "Keep research on this device. Automatic Telegram alerts are paused.",
  };
  let saved, mode, refresh, titles = new Map();
  const picker = $("a-watch"), title = $("a-title"), market = $("a-market");
  const currentWatch = () => roster.find(m => m.id === picker.value);
  function selectTitle() {
    const m = currentWatch();
    $("a-custom-title").hidden = !m || !!m.built_in;
    title.value = titles.get(m?.id) || "";
    title.placeholder = m?.alert_label || "";
    preview();
  }
  function syncWatches() {
    if (!saved?.authorized || $("alerts").hidden) return;
    const watches = roster.filter(m => m.settings.markets.length);
    const signature = JSON.stringify(watches.map(m=>[m.id,m.name,m.alert_label,m.enabled,m.settings.extras]));
    if (picker.dataset.watches === signature) return;
    picker.dataset.watches = signature;
    const previous = picker.value;
    picker.replaceChildren(...watches.map(m => new Option(m.name + (m.enabled ? "" : " (paused)"), m.id)));
    const chosen = watches.find(m=>m.id === previous) || watches.find(m=>m.enabled) || watches[0];
    if (chosen) picker.value = chosen.id;
    selectTitle();
  }
  picker.onchange = selectTitle;
  title.oninput = () => {
    const label = title.value.trim().replace(/ +/g," ");
    if (label) titles.set(picker.value,label);
    else titles.delete(picker.value);
    preview();
  };
  market.onchange = preview;
  $("alerts").addEventListener("rosterchange", syncWatches);
  function preview() {
    const quiet = mode === "muted", daily = mode === "daily", privateOnly = $("a-private").checked;
    for (const b of modes) b.setAttribute("aria-pressed", String(b.dataset.mode === mode));
    $("a-description").textContent = descriptions[mode];
    $("a-minutes").disabled = mode !== "instant";
    $("a-private").disabled = $("a-score").disabled = quiet;
    const bubble = $("a-text");
    bubble.replaceChildren();
    const key = privateOnly ? (daily ? "private_daily" : "private") : mode;
    const m = currentWatch();
    const insights = m?.settings.extras?.includes("market-insights");
    const events = m?.settings.extras?.includes("event-moves");
    $("a-title-options").hidden = !m || daily || quiet;
    $("a-market-option").hidden = daily || quiet || !roster.some(w=>w.settings.extras?.includes("market-insights"));
    let lines = quiet ? [[true, "No automatic messages"]] : saved.examples[key];
    if (m && !daily && !quiet) {
      const label = titles.get(m.id) || m.alert_label;
      const body = privateOnly ? [[false,"Private reminder · Check your local dashboard."]] :
        insights ? [[false,"Yahoo Finance · Quotes may lag"],[false,""],[false,"14:20 UTC · Gold volume surges"],[false,"Volume reached 3.8× the prior hour’s average."]] :
        events ? [[false,"Price moves over 15% · Both YES prices from 10¢ to under 90¢ · Cause unverified"],[false,""],[false,"Kalshi · Example contract"],[false,"YES 40¢ → 47¢"],[true,"📅 Expected resolution · 10 Jun 2027 12:30 UTC"]] :
        lines.slice(1);
      lines = [[true,label + " · EdgeForager"],...body];
    }
    for (const [bold, line] of lines) {
      if (bubble.childNodes.length) bubble.append("\n");
      const part = document.createElement(bold ? "strong" : "span");
      part.textContent = line;
      bubble.append(part);
    }
    $("a-disclosure").textContent = quiet ? "You can still send a manual test." :
      daily ? "One combined daily digest. Market Insights is available in Immediate mode." :
      insights && !market.checked ? "Preview only. Enable Market Insights alerts to receive these messages." :
      !m?.enabled ? "Preview only. This project is paused." :
      privateOnly ? "Telegram sees the title and timing. Details and counts stay local." :
      "Example only. Telegram receives the title, public market facts and the time.";
  }
  function receipt(data) {
    $("a-receipt").textContent = data.test ?
      (data.test.sent ? "Telegram accepted a test on " : "Unconfirmed test on ") +
      new Date(data.test.at).toUTCString().replace("GMT", "UTC") + "." :
      data.authorized ? "No test recorded for this chat yet." : "The sender needs a verified owner.";
    $("a-receipt").className = data.test?.sent ? "good" : "";
  }
  function render(data) {
    saved = data;
    $("a-pair").hidden = Boolean(data.needs_profile);
    if (data.needs_profile) {
      $("a-state").textContent = "Optional";
      $("a-route").textContent = "Open Findings → Add research and phone alerts to create a profile first.";
      $("a-receipt").textContent = "Public quotes work without Telegram.";
      form.hidden = $("a-card").hidden = $("a-test").hidden = true;
      return;
    }
    telegramState = data;
    marketTelegram = !!data.market_insights;
    mode = data.delivery;
    $("a-state").className = data.authorized ? "tag good" : "tag neutral";
    $("a-state").textContent = data.authorized ? "Owner only · Private chat" : data.configured ? "Delivery blocked" : "Setup needed";
    $("a-route").textContent = !data.authorized ? "Pair a private Telegram chat from your local terminal to enable alerts." :
      data.dedicated ? "Dedicated bot · EdgeForager sends alerts and ignores replies." :
      "Your existing OpenClaw bot sends alerts to the owner’s private chat. This bot can also receive commands.";
    $("a-pair").open = !data.authorized;
    receipt(data);
    form.hidden = $("a-card").hidden = $("a-test").hidden = !data.authorized;
    if (!data.authorized) { renderAlertMandates(); return; }
    titles = new Map(Object.entries(data.titles || {}));
    market.checked = !!data.market_insights;
    $("a-score").value = data.min_score;
    $("a-minutes").value = data.cooldown_seconds / 60;
    $("a-private").checked = data.private;
    renderAlertMandates();
    syncWatches();
    selectTitle();
  }
  for (const b of modes) b.onclick = () => { mode = b.dataset.mode; preview(); };
  $("a-private").onchange = preview;
  form.onsubmit = async (event) => {
    event.preventDefault();
    $("a-save").disabled = true;
    const result = $("a-result");
    result.textContent = "";
    try {
      const payload = {
        revision: saved.revision, code: $("a-code").value.trim(), delivery: mode,
        min_score: $("a-score").valueAsNumber, private: $("a-private").checked,
        titles: Object.fromEntries([...titles].filter(([id])=> roster.some(m=>m.id===id && !m.built_in))),
        market_insights: market.checked,
        cooldown_seconds: Math.round($("a-minutes").valueAsNumber * 60),
      };
      $("a-code").value = "";
      render(await request("/api/alerts", payload));
      result.className = "good";
      result.textContent = "Alert settings saved.";
    } catch (error) {
      result.className = "error";
      result.textContent = error.message;
    } finally {
      $("a-save").disabled = false;
    }
  };
  return async (visible) => {
    clearInterval(refresh);
    $("a-code").value = "";
    if (!visible) return;
    // Update after terminal pairing or a test without discarding a draft.
    refresh = setInterval(async () => {
      if (document.hidden || $("alerts").hidden) return;
      try {
        const data = await request("/api/alerts");
        if ($("alerts").hidden) return;
        if (!saved || saved.needs_profile !== data.needs_profile || saved.authorized !== data.authorized || $("a-state").textContent === "Unavailable") render(data);
        else if (data.revision === saved.revision) receipt(data);
      } catch { /* Keep the last receipt while disconnected. */ }
    }, 4000);
    $("a-result").textContent = "";
    try { render(await request("/api/alerts")); }
    catch (error) {
      $("a-state").textContent = "Unavailable";
      $("a-route").textContent = error.message;
      form.hidden = $("a-card").hidden = $("a-test").hidden = true;
      $("a-pair").open = true;
    }
  };
}
let runHealth = {}, roster = [], lastChecks = {}, selected, currentModel, researchModel, hasProfile, needsModel, telegramState, savingMandate = false;
const showAlerts = alertPanel();
document.addEventListener("click", async (event) => {
  const copy = event.target.closest(".copy-command");
  if (!copy) return;
  const code = copy.querySelector("code");
  try {
    await navigator.clipboard.writeText(code.textContent);
    message("Command copied.");
  } catch {
    window.getSelection().selectAllChildren(code);
    message("Command selected. Use your keyboard to copy it.");
  }
});
function commandButton(label, command) {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "copy-command";
  btn.title = "Copy command";
  const code = document.createElement("code");
  code.textContent = document.body.dataset.cli + " " + command;
  btn.append("Copy · " + label, code);
  return btn;
}
function hostedCommands() {
  const out = $("aws-commands");
  out.replaceChildren();
  const region = $("aws-region").value.trim();
  if (!hosted || !/^[a-z0-9-]+$/.test(researchModel)) return;
  if (!/^(?!cn-)[a-z]{2}-[a-z]+-[1-9][0-9]?$/.test(region)) {
    out.textContent = "Enter your AWS region to see the probe and scan commands.";
    return;
  }
  const scan = roster.some(m => m.enabled && m.settings.extras.includes("market-insights"))
    ? "watch --cycles 1" : "run --live --model " + researchModel;
  out.append(commandButton("Test model", "models probe " + researchModel + " --bedrock-region " + region),
    commandButton("Run one scan", scan + " --bedrock-region " + region));
}
$("aws-region").oninput = hostedCommands;
const refreshQuotes = $("refresh-quotes");
refreshQuotes.onclick = async () => {
  refreshQuotes.disabled = true;
  try {
    message("");
    showActivity(await request("/api/refresh-quotes", {}));
    await update();
  } catch (err) {
    refreshQuotes.disabled = false;
    message(err.message, true);
  }
};
function starterModels(models) {
  const select = $("starter-model"), previous = select.value;
  const choices = models.filter(m => m.role === "chat" && /^[a-z0-9.-]+$/.test(m.id) &&
    (m.backend === "bedrock" || m.installed || m.backend === "external-openai"));
  select.replaceChildren(...choices.map(m => new Option(m.name, m.id)));
  select.value = choices.some(m => m.id === previous) ? previous :
    (choices.find(m => m.installed)?.id || choices[0]?.id || "");
  select.onchange = () => {
    const model = choices.find(m => m.id === select.value);
    if (!model) return;
    $("starter-hint").textContent = model.backend === "bedrock"
      ? "Scans require an authorized Bedrock role or profile and may incur charges." +
        (model.id === "bedrock-ergo" ? " Ergo requests can be processed worldwide." : "")
      : "Use your local model server for analysis. No AWS permissions required.";
    $("starter-command").replaceChildren(commandButton("Create profile",
      "setup --non-interactive --model " + model.id + " --no-decision-model"));
  };
  select.onchange();
}
function firstRun(data) {
  const quotes = data.quotes || [];
  const strip = $("quote-strip");
  strip.replaceChildren();
  for (const q of quotes) {
    const cell = document.createElement("div");
    const symbol = document.createElement("small"), price = document.createElement("b"), time = document.createElement("small");
    symbol.textContent = q.symbol;
    price.textContent = q.price.toLocaleString(undefined, {maximumFractionDigits: 6}) + (q.currency ? " " + q.currency : "");
    time.textContent = new Date(q.time).toLocaleString();
    cell.append(symbol, price, time);
    strip.append(cell);
  }
  if (movesOnly(data)) {
    strip.replaceChildren();
    $("welcome-title").textContent = "Your research mandates";
    const names = data.mandates.filter((m) => m.enabled).map((m) => m.name);
    $("welcome-note").textContent = "Watching " + names.join(", ") +
      (data.mandates.some(m => m.enabled && m.settings.plugins?.length)
        ? " when research is running. Provider readings appear here after each scan."
        : " when research is running. The first scan records prices. Open Profile settings → Alerts for qualifying moves or Projects to manage your watches.");
    for (const id of ["quote-tools", "profile-options", "command-note", "aws-guide"]) $(id).hidden = true;
    $("welcome-phone").hidden = !hasProfile;
    $("first-commands").replaceChildren(commandButton("Check once", "watch --cycles 1"));
    return;
  }
  const preview = data.activity.preview;
  const busy = preview === "collecting";
  $("welcome-title").textContent = busy ? "Fetching public quotes…" :
    quotes.length ? "Latest public snapshot" : "Start with a public snapshot";
  $("welcome-note").textContent = preview === "failed"
    ? "Couldn’t refresh quotes. Check OpenShell and the host terminal, then retry. Any quotes shown are from an earlier collection."
    : (preview ? "Refresh uses your saved public feeds. Providers can see symbols and search terms." :
      "Collect public quotes without an AI model. Providers can see requested symbols and topics.") +
      (data.last?.errors?.length ? " Some feeds failed. Check Activity." : "");
  $("quote-tools").hidden = !preview;
  refreshQuotes.disabled = busy;
  refreshQuotes.textContent = busy ? "Refreshing…" : preview === "failed" ? "Retry collection" : "Refresh quotes";
  $("welcome-phone").hidden = !hasProfile;
  $("profile-options").hidden = hasProfile;
  if (!hasProfile) starterModels(data.models);
  const cmds = $("first-commands");
  cmds.replaceChildren();
  if (!preview) cmds.append(commandButton(quotes.length ? "Refresh quotes" : "Get quotes", "collect"));
  if (needsModel) cmds.append(commandButton("Choose model", "setup"));
  if (researchModel && !hosted) cmds.append(commandButton("Run one scan", "run --live"));
  $("command-note").hidden = Boolean(preview && !researchModel);
  $("aws-guide").hidden = !hosted;
  $("aws-model").textContent = data.models.find(m => m.id === researchModel)?.name || "";
  $("global-warning").hidden = researchModel !== "bedrock-ergo";
  hostedCommands();
}
// Only Rust supplies the markup. Preserve an open alert or reading across
// background refreshes, and leave focus alone when nothing has changed.
function updateList(container, html) {
  if (container.rendered === html) return;
  const open = new Set([...container.querySelectorAll("details[open]")].map(el => el.dataset.key));
  container.innerHTML = html;
  container.rendered = html;
  for (const el of container.querySelectorAll("details[data-key]")) el.open = open.has(el.dataset.key);
}
// The URL owns the scope so a refresh or a missing project never widens a review.
let findingProject = "";
const findingCounts = new Map();
let findingPage = 1, findingRequest = 0, readingsByProject, hasCurrentFindings;
function updateFindingSummary(data) {
  readingsByProject = data.readings || {};
  hasCurrentFindings = data.count && !data.activity.preview;
  $("count").textContent = data.filters.reviews;
  $("review-count").textContent = findingProject ? findingCounts.get(findingProject) ?? 0 : data.filters.reviews;
  const hasResults = data.html || data.saved_review || Object.keys(readingsByProject).length;
  const welcome = data.activity.preview || (!data.count && (!hasResults || !hasProfile || needsModel || hosted));
  $("welcome").hidden = !welcome;
  if (welcome) firstRun(data);
}
async function loadFindings(page = 1) {
  if (!readingsByProject) return;
  const version = ++findingRequest;
  const mandate = findingProject;
  const project = roster.find(m => m.id === mandate);
  $("page-title").textContent = mandate ? "Findings / " + (project?.name || "Archived project") : "Findings";
  const status = $("finding-status"), cards = $("cards");
  const readings = $("project-readings");
  const saved = mandate && Object.hasOwn(readingsByProject, mandate) ? readingsByProject[mandate] : "";
  $("reading-panel").hidden = !saved;
  $("reading-title").textContent = project?.settings.briefing ?
    "Latest briefing" : "Latest readings";
  updateList(readings, saved);
  findingPage = page;
  const query = new URLSearchParams({reviews:true, mandate, page}).toString();
  if (cards.dataset.query !== query) {
    cards.hidden = true;
    $("finding-pages").hidden = true;
    $("review-count").textContent = "";
    status.textContent = "Loading findings…";
  }
  try {
    const data = await request("/api/findings?" + query);
    if (version !== findingRequest) return;
    cards.dataset.query = query;
    cards.hidden = false;
    findingPage = data.page;
    $("finding-pages").hidden = !(data.pages > 1);
    $("finding-prev").disabled = findingPage === 1;
    $("finding-next").disabled = findingPage === data.pages;
    $("review-count").textContent = data.count;
    if (!mandate) $("count").textContent = data.count;
    else {
      findingCounts.set(mandate, data.count);
      if (selected?.id === mandate) $("project-result").textContent = data.count;
    }
    status.textContent = !data.count ? (mandate ? "No findings for this project." : "No items for review.") :
      data.pages > 1 ? "Page " + findingPage + " of " + data.pages : "";
    updateList(cards, data.html);
  } catch (error) {
    if (version !== findingRequest) return;
    status.textContent = "Couldn’t load findings. " + error.message;
    updateList(cards, "");
    revision = undefined;
  }
}
$("finding-prev").onclick = () => loadFindings(findingPage - 1);
$("finding-next").onclick = () => loadFindings(findingPage + 1);
$("run-prev").onclick = () => loadWorkflowRuns(runPage - 1, true);
$("run-next").onclick = () => loadWorkflowRuns(runPage + 1, true);
const projects = projectWorkspace();
const team = teamPanel();
const projectPages = ["project", "private", "collection", "schedule", "files"];
function showTab(name) {
  if (!name) name = hasProfile === false ? "system" : "projects";
  const [page, reportId] = name.split("/");
  name = page === "reviews" ? "findings" : page;
  const sections = [...document.querySelectorAll("main section")];
  if (!sections.some((s) => s.id === name)) name = "findings";
  if (hasProfile && !roster.length && projectPages.includes(name)) {
    history.replaceState(null, "", "#/projects");
    name = "projects";
  }
  const previousPage = document.body.dataset.page;
  document.body.dataset.page = name;
  $("mandate-panel").hidden = !["private", "collection", "schedule", "files"].includes(name);
  projects.page(name);
  if (name === "system" && hasProfile !== undefined)
    loadWorkflowRuns(previousPage === "reports" ? runPage : 1);
  $("profile-heading").hidden = !["hours", "alerts", "defaults"].includes(name);
  // Preserve old validation bookmarks.
  if (page === "validation") {
    history.replaceState(null, "", "#/findings");
    validation.open();
  } else if ($("validation").open) $("validation").close();
  if (name === "team") team.load();
  showAlerts(name === "alerts");
  if (name === "files" || previousPage === "files") {
    showPrivateFiles(name === "files" && hasProfile ? selected : null);
  }
  if (name === "findings") {
    let id = page === "findings" ? reportId || "" : "";
    try { id = decodeURIComponent(id); } catch { /* Keep malformed links scoped. */ }
    findingProject = id;
    $("review-tab").href = findingsPath(id);
    loadFindings(previousPage === "reports" ? findingPage : 1);
  } else ++findingRequest;
  const fromActivity = name === "reports" && previousPage === "system";
  if (fromActivity) {
    // A prior project's Findings filter must not follow an unrelated run.
    findingProject = "";
    $("review-tab").href = findingsPath();
    $("review-count").textContent = $("count").textContent;
  }
  reports.show(name === "reports", reportId, fromActivity);
  window.scrollTo(0, 0);
  for (const s of sections) s.hidden = s.id !== name;
  // Preserve direct links to reports, notifications and private settings.
  let parent = name;
  for (const group of document.querySelectorAll(".subnav")) {
    const current = group.querySelector(name === "findings" ? "#review-tab" : 'a[href="#/' + name + '"]');
    group.hidden = !current;
    group.querySelector("[aria-current]")?.removeAttribute("aria-current");
    if (current) {
      current.setAttribute("aria-current", "page");
      parent = group.dataset.parent;
    }
  }
  for (const b of document.querySelectorAll("#sidebar nav button")) {
    b.classList.toggle("on", b.dataset.view === parent);
    b.setAttribute("aria-pressed", String(b.dataset.view === parent));
  }
  if (name === "system" && previousPage === "reports")
    $("activity-runs").scrollIntoView({block:"start"});
  message("");
}
document.querySelectorAll("#sidebar nav button").forEach(
  (b) =>
    (b.onclick = () => {
      if (b.dataset.view === "findings" && location.hash === "#/findings") loadFindings();
      location.hash = "/" + b.dataset.view;
    }),
);
window.addEventListener("hashchange", () => showTab(location.hash.replace(/^#\/?/, "")));
showTab(location.hash.replace(/^#\/?/, ""));
function row(container, title, value, tag = "article") {
  const wrap = document.createElement(tag);
  const label = document.createElement("b"),
    content = document.createElement("p");
  label.textContent = title;
  content.textContent = value;
  wrap.append(label, content);
  container.append(wrap);
}

const titleField = privateForm.elements.namedItem("title");
function draftChanged() {
  return selected && (titleField.value !== selected.name ||
    privateForm.elements.mandate.value !== selected.question || $("dirty").textContent || $("schedule-dirty").textContent);
}
window.addEventListener("beforeunload", e => {
  if (!draftChanged() && !team.changed()) return;
  e.preventDefault();
  e.returnValue = true;
});
// Keep only the opaque selection in this tab, never draft values or questions.
const selectionKey = "edgeforager.mandate";
function initialMandateId() {
  try { return sessionStorage.getItem(selectionKey); }
  catch { return null; } // Storage may be disabled.
}
function marketNames(m) {
  const s = m.settings, labels = [];
  if (s.extras?.includes("market-insights")) labels.push("Market Insights");
  if (s.markets.includes("commodities")) labels.push(...s.commodities);
  if (s.markets.includes("prediction-markets")) {
    if (s.extras?.includes("event-moves")) {
      labels.push(feedLabels["event-moves"]);
      if (s.extras.includes("event-news")) labels.push("Related news");
    } else labels.push("Polymarket " + s.event_ids.join(", "));
  }
  if (s.markets.includes("crypto")) labels.push("Base WETH/USDC");
  if (s.markets.includes("stocks")) labels.push(...s.stocks);
  if (s.extras?.includes("tech-index")) labels.push((s.benchmark || "QQQ") + " benchmark");
  for (const p of s.plugins || []) labels.push(feeds.providerName(p.provider));
  return [...new Set(labels)].join(" · ");
}
let marketTelegram = false;
function renderAlertMandates() {
  $("alerts").dispatchEvent(new Event("rosterchange"));
  const list = $("alert-mandate-list");
  list.replaceChildren();
  for (const m of roster) {
    const line = document.createElement("div"), name = document.createElement("strong"),
      state = document.createElement("span");
    line.className = "line";
    name.textContent = m.name;
    state.className = "tag neutral";
    state.textContent = !m.enabled ? "Paused" : !telegramState?.authorized ? "No authorized chat" :
      telegramState.delivery === "muted" ? "Muted" : telegramState.delivery === "daily" ? "Daily digest" : "Immediate";
    if (m.enabled && telegramState?.authorized && telegramState.delivery !== "muted") state.className = "tag good";
    const detail = document.createElement("div"), check = lastChecks[m.id];
    detail.append(name);
    if (m.settings.markets.length && telegramState?.authorized && telegramState.delivery === "instant" &&
        (marketTelegram || !m.settings.extras?.includes("market-insights"))) {
      const heading = document.createElement("small");
      heading.textContent = "Title · " + (telegramState.titles?.[m.id] || m.alert_label) + " · EdgeForager";
      detail.append(heading);
    }
    if (!m.settings.markets.length && m.settings.plugins?.length) {
      if (m.enabled) {
        state.textContent = "Readings only";
        state.className = "tag neutral";
      }
      const note = document.createElement("small");
      note.textContent = "Provider readings appear in Findings without analyst alerts.";
      detail.append(note);
    } else if (m.settings.extras?.includes("market-insights")) {
      if (m.enabled && (!marketTelegram || telegramState?.delivery !== "instant")) {
        state.textContent = "Dashboard only";
        state.className = "tag neutral";
      }
      const note = document.createElement("small");
      const stats = runHealth[m.id]?.market_insights;
      note.textContent = m.enabled && !researchModel ? "Choose a research model in Team to review Market Insights." :
        runHealth[m.id]?.attention?.unavailable ? "Model review unavailable · new alerts withheld" :
        marketTelegram && stats?.sent != null
        ? stats.received + " markets · " + stats.new + " new alerts · " + stats.sent + " messages sent"
        : "Open Market Insights and choose Live to review alerts.";
      detail.append(note);
    } else if (m.settings.extras?.includes("event-moves")) {
      const run = runHealth[m.id], v = run?.event_moves, note = document.createElement("small");
      note.textContent = v ? new Date(run.time).toLocaleString() + " · " + v.polymarket + " Polymarket · " + v.kalshi + " Kalshi · " + v.compared + " compared · " + v.triggered + " qualified · " + (v.thin ?? 0) + " below $100 · " + (v.depth_unavailable ?? 0) + " books unavailable · " + (v.unverified_trades ?? 0) + " stale or unverified Kalshi moves · " + v.sent + " messages sent" : run?.status || "Waiting for initial prices";
      const news = newsCoverageText(v?.news_coverage);
      if (news) note.textContent += " · " + news;
      detail.append(note);
    } else if (check) {
      const link = document.createElement("a");
      link.className = "report-link";
      link.href = "#/reports/" + encodeURIComponent(check.id);
      const reason = check.sent ? "Sent" : !check.reason ? "Delivery unconfirmed" :
        check.reason === "not-validated" ? "No alert" : check.reason.replaceAll("-", " ");
      link.textContent = new Date(check.time).toLocaleString() + " · " +
        check.verdict.replaceAll("_", " ").toLowerCase() + " · " + reason + " →";
      detail.append(link);
    } else if (m.enabled) {
      const waiting = document.createElement("small");
      waiting.textContent = "Waiting for a review with these settings";
      detail.append(waiting);
    }
    const review = runHealth[m.id]?.attention;
    if (review) {
      const note = document.createElement("small");
      const picks = review.alert?.map(group => group.join(" + ")).join(" · ");
      note.textContent = review.unavailable ? "Model review unavailable · alerts withheld" :
        "AI review · " + (picks || "No interruption") + " · " + (review.watch?.length ?? 0) + " on watch" +
        (review.invalid ? " · " + review.invalid + " invalid findings withheld" : "");
      detail.append(note);
    }
    line.append(detail, state);
    list.append(line);
  }
}
$("mandate-search").oninput = () => drawMandates();
function drawMandates() {
  const list = $("mandate-list");
  // Keep keyboard focus in the mandate list during periodic status refreshes.
  const focusId = list.contains(document.activeElement) ? document.activeElement.dataset.id : null;
  list.replaceChildren();
  const search = $("mandate-search");
  search.hidden = roster.length <= 6;
  if (search.hidden) search.value = "";
  const term = search.value.trim().toLowerCase();
  const visible = term ? roster.filter(m =>
    [m.name, marketNames(m), m.question].some(s => s.toLowerCase().includes(term))) : roster;
  $("library-new").disabled = $("mandate-new").disabled = $("reset-defaults").disabled = !hasProfile;
  drawDefaults();
  if (!selected) {
    projects.refresh();
    renderAlertMandates();
    if (projectPages.includes(document.body.dataset.page)) showTab("projects");
    return;
  }
  $("mandate-target").textContent = selected.name;
  $("built-in-note").hidden = !selected.agent;
  if (!visible.length) list.textContent = "No matching projects";
  for (const m of visible) {
    const button = projects.item("folder", m.name);
    const badge = document.createElement("small");
    badge.className = "schedule-badge";
    const seconds = m.settings.interval;
    badge.textContent = !m.enabled ? "Paused" : m.settings.calendar ? m.settings.calendar.times[0] + (m.settings.calendar.times.length > 1 ? "+" : "") : seconds === 86400 ? "Daily" :
      seconds % 3600 === 0 ? seconds/3600 + "h" : seconds % 60 === 0 ? seconds/60 + "m" : seconds + "s";
    badge.classList.toggle("paused", !m.enabled);
    button.append(badge);
    button.dataset.id = m.id;
    button.setAttribute("aria-pressed", String(selected.id === m.id));
    button.title = m.name + " · " + (m.enabled ? scheduleLabel(m.settings) : "Paused") + " · " + marketNames(m);
    button.onclick = () => projects.open(m);
    list.append(button);
    if (focusId === m.id) button.focus({preventScroll:true});
  }
  projects.refresh();
  $("mandate-toggle").disabled = !hasProfile;
  $("mandate-toggle").textContent = selected.enabled ? "Pause schedule" : !selected.question.trim() ? "Add instructions" :
    !selected.settings.markets.length && !selected.settings.plugins?.length ? "Add data feeds" : "Enable schedule";
  $("mandate-delete").hidden = !hasProfile;
  $("mandate-copy").hidden = !selected?.built_in;
  renderAlertMandates();
}
function chooseMandate(m) {
  if (selected?.id !== m?.id && $("message").dataset.savedEditor) message("");
  selected = m;
  if (!m) {
    try { sessionStorage.removeItem(selectionKey); } catch { /* Storage is optional. */ }
    clearTimeout(previewTimer);
    clearTimeout(evidenceTimer);
    ++previewVersion;
    ++evidenceVersion;
    original = undefined;
    titleField.value = privateForm.elements.mandate.value = "";
    drawMandates();
    return;
  }
  if (document.body.dataset.page === "files") showPrivateFiles(hasProfile ? m : null);
  try { sessionStorage.setItem(selectionKey, m.id); } catch { /* Storage is optional. */ }
  $("mandate-search").value = "";
  instructions = m.question;
  savedQuestion = undefined;
  lastDraft = null;
  privateForm.elements.mandate.value = m.question;
  titleField.value = m.name;
  privateForm.elements.mandate.required = m.enabled;
  privateForm.querySelector("button").disabled = !hasProfile;
  const shared = m.id !== "default";
  scheduleForm.elements.retention_days.readOnly = shared;
  const main = roster.find(item => item.id === "default");
  $("schedule-note").textContent = shared && main ?
    "Shared across projects. Edit this in " + main.name + "." : "Shared across all projects.";
  fillSchedule(m.settings);
  fill(m.settings);
  drawMandates();
  planEvidence();
}
let rosterVersion = 0;
async function changeMandate(action, fields = {}, scheduleOnly = false) {
  if (savingMandate) throw new Error("A save is already in progress.");
  const detach = selected?.agent && ["edit", "feeds"].includes(action);
  if (detach && !confirm("Save changes to “" + selected.name + "”? This pauses its schedule, disconnects the original conversation and removes any linked comparison rule.")) {
    throw Error("Changes were not saved.");
  }
  savingMandate = true;
  try {
    const result = await request("/api/mandates", {
      id: selected?.id, revision: selected?.revision, action, ...fields, ...(detach && {detach_agent:true})
    });
    const oldId = selected?.id;
    if (action !== "create" && result.revision !== selected.revision) {
      delete lastChecks[oldId];
      delete runHealth[oldId];
    }
    if (action === "delete") {
      projects.forget(oldId);
      roster = roster.filter((m) => m.id !== oldId);
    }
    if (action === "create") roster.push(result);
    roster = roster.map((m) => m.id === result.id ? result : m);
    if (detach) {
      chooseMandate(result);
    } else if (action === "feeds") {
      selected = result;
      savedPublic(result.settings, scheduleOnly);
      drawMandates();
      planEvidence();
    } else if (action === "edit") {
      selected = result;
      instructions = result.question;
      titleField.value = result.name;
      privateForm.elements.mandate.value = result.question;
      savedQuestion = result.question;
      lastDraft = null;
      drawMandates();
      planEvidence();
    } else {
      chooseMandate(result.id ? result : null);
    }
    return result;
  } finally { rosterVersion++; savingMandate = false; }
}
function newProject(template) {
  if (draftChanged()) return message("Save or reset your changes before creating a project.", true);
  const form = $("mandate-create"), source = template || roster[0];
  form.reset();
  form.elements.namedItem("title").value = template ? (template.name.slice(0,75) + " copy") : "";
  $("copy-source").textContent = template ?
    "Start paused with the instructions and feeds from " + template.name + "." :
    "You can add instructions and data feeds inside the project. Nothing runs until you enable a schedule.";
  $("create-error").textContent = "";
  form.onsubmit = async e => {
    e.preventDefault();
    const title = form.elements.namedItem("title").value.trim();
    if (!title) { $("create-error").textContent = "Enter a project title."; return; }
    const submit = form.querySelector(".primary");
    submit.disabled = true;
    try {
      const project = await changeMandate("create", {from:source?.id, revision:source?.revision,
        name:title, question:template?.question || "", blank:!template});
      $("new-mandate").close();
      projects.open(project);
      await update();
    } catch (err) {
      if ($("new-mandate").open) $("create-error").textContent = err.message;
      else message(err.message, true);
    } finally { submit.disabled = false; }
  };
  $("new-mandate").showModal();
}
$("library-new").onclick = $("mandate-new").onclick = () => newProject();
$("mandate-copy").onclick = () => { if (selected.built_in) newProject(selected); };
$("create-cancel").onclick = () => $("new-mandate").close();
$("mandate-toggle").onclick = async () => {
  if (draftChanged()) return message("Save or reset your changes before changing the schedule status.", true);
  if (!selected.enabled && !selected.question.trim()) {
    location.hash = "/private";
    requestAnimationFrame(() => privateForm.elements.mandate.focus());
    return;
  }
  if (!selected.enabled && !selected.settings.markets.length && !selected.settings.plugins?.length) {
    location.hash = "/collection";
    return;
  }
  if (!selected.enabled && !confirm("Enable " + selected.name + " with these public feeds?\n" + marketNames(selected) + "\nReview Data feeds first if you need to change the requests.")) return;
  try {
    const saved = await changeMandate("enable", {enabled: !selected.enabled});
    showActivity(await update());
    if (selected.id === saved.id) message(saved.enabled ?
      "Schedule enabled. " + savedScheduleSummary(roster.find(m => m.id === saved.id) || saved) :
      "Paused. Any current scan may finish.");
  } catch (err) { message(err.message, true); }
};
$("project-delete").onclick = $("mandate-delete").onclick = async () => {
  if (!selected || savingMandate) return;
  const name = selected.name;
  if (!confirm("Delete “" + name + "”? This removes the project, its schedule and its private uploads. Saved findings remain. This can’t be undone.")) return;
  try {
    const next = await changeMandate("delete");
    const page = next.id ? "project" : "projects";
    history.replaceState(null, "", "#/" + page);
    showTab(page);
    message("Deleted “" + name + "”.");
    showActivity(await update());
  }
  catch (err) { message(err.message, true); }
};

function drawDefaults() {
  const list = $("starter-list");
  list.replaceChildren();
  for (const [title, type] of [["Polymarket & Kalshi", "price_monitor"], ["Market Insights", "market_insights"]]) {
    const project = roster.find(m => m.built_in && (m.starter === type || (!m.starter && m.alert_label === title)));
    const row = document.createElement("li"), status = document.createElement("small");
    row.textContent = title;
    status.textContent = project ? project.name + " · " + (project.enabled ? "Enabled" : "Paused") :
      "Missing · Will be restored paused";
    row.append(status);
    list.append(row);
  }
}
$("reset-defaults").onclick = async () => {
  if (savingMandate || !hasProfile) return;
  if (selected?.built_in && draftChanged()) return message("Save or discard your project edits first.", true);
  if (!confirm("Reset Polymarket & Kalshi and Market Insights? This replaces edits to both defaults. Enabled schedules will use the original settings on the next run. Deleted defaults will return paused.")) return;
  savingMandate = true;
  $("reset-defaults").disabled = true;
  try {
    await request("/api/mandates", {action:"reset_defaults", revisions:roster.map(m => m.revision)});
    for (const m of roster) if (m.built_in) projects.forget(m.id);
  } catch (error) {
    return message(error.message, true);
  } finally {
    rosterVersion++;
    savingMandate = false;
    $("reset-defaults").disabled = false;
  }
  try {
    showActivity(await update());
    message("Default projects restored.");
  } catch {
    message("Defaults restored. Refresh to see the updated projects.");
  }
};

const catalog = $("catalog");
const preset = form.querySelector('[value="event-moves"]');
const market = value => form.querySelector('[name="markets"][value="' + value + '"]');
const extra = value => form.querySelector('[name="extras"][value="' + value + '"]');
const feeds = feedCatalog({ $, request, preset, changed() { preview(); planEvidence(); } });
$("leave-preset").onclick = () => {
  preset.checked = false;
  preview();
  planEvidence();
};
function syncFeedControls() {
  // Keep the standard draft in the controls so leaving the preset before saving restores it.
  for (const box of catalog.querySelectorAll('.feed:not(#moves-feed) input[type="checkbox"]')) {
    box.disabled = preset.checked;
  }
  const manualEvents = market("prediction-markets").checked && !preset.checked;
  form.elements.event_ids.disabled = form.elements.event_limit.disabled = !manualEvents;
  extra("books").disabled = !manualEvents;
  extra("execution").disabled = preset.checked || !market("crypto").checked;
  const metals = market("commodities").checked &&
    form.elements.commodities.value.toUpperCase().split(",").some(s => ["GC=F","SI=F"].includes(s.trim()));
  extra("reference").disabled = preset.checked || !(market("crypto").checked || metals);
  $("preset-notice").hidden = !preset.checked;
  $("eventNewsOption").hidden = !preset.checked;
}
function current() {
  const data = new FormData(form),
    result = {};
  for (const [key, before] of Object.entries(original)) {
    if (key === "benchmark" || key === "plugins") continue;
    if (scheduleKeys.includes(key) || key === "calendar" || key === "briefing") { result[key] = before; continue; }
    const raw = data.get(key);
    if (["markets", "rss", "extras"].includes(key)) {
      const selected = data.getAll(key);
      // Preserve saved dormant extras on unrelated edits, in their original order.
      if (key === "extras" && !preset.checked) {
        for (const id of before) {
          if (extra(id).disabled && extra(id).checked) selected.push(id);
        }
      }
      result[key] = before.filter((x) => selected.includes(x)).concat(selected.filter((x) => !before.includes(x)));
    }
    else if (Array.isArray(before))
      result[key] = (raw || "")
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean);
    else if (typeof before === "boolean") result[key] = data.has(key);
    else result[key] = Number(raw);
  }
  for (const k of ["stocks", "commodities"]) result[k] = result[k].map((s) => s.toUpperCase());
  if (preset.checked) {
    result.markets = ["prediction-markets"];
    result.base_status = original.base_status;
  }
  if (!preset.checked && feeds.actions().length) result.plugins = feeds.actions();
  const benchmark = result.extras.includes("tech-index") ? data.get("benchmark") : original.benchmark;
  if (benchmark && benchmark !== "QQQ") result.benchmark = benchmark;
  // A hidden field cannot receive a validation prompt. Retain its last saved value
  // when switching off a market with a partially edited field.
  if (!result.markets.includes("prediction-markets"))
    result.extras = result.extras.filter((id) => id !== "event-moves");
  if (!result.extras.includes("event-moves"))
    result.extras = result.extras.filter((id) => id !== "event-news");
  if (!result.markets.includes("prediction-markets") || result.extras.includes("event-moves")) {
    result.event_limit = original.event_limit;
    result.event_ids = result.extras.includes("event-moves") ? [] : original.event_ids;
  }
  for (const k of ["stocks", "commodities"]) if (!result.markets.includes(k)) result[k] = original[k];
  if (!result.hacker_news) result.topics = original.topics;
  return result;
}
function preview() {
  if (!original) return;
  syncFeedControls();
  $("schedule-link").textContent = scheduleLabel(original) + " · Edit schedule →";
  const settings = current(),
    version = ++previewVersion;
  feeds.render();
  const readingsOnly = settings.plugins?.length && !settings.markets.length;
  $("instruction-mode").textContent = readingsOnly ? "Readings only" : preset.checked ? "Price alerts" : settings.briefing ? "Briefing" : "OpenShell B";
  $("instruction-note").textContent = readingsOnly
    ? "This project saves provider readings in Findings. Add a market in Data feeds for analyst review of your instructions."
    : preset.checked ? "Price alerts use fixed rules. Editing the instructions leaves the alert conditions unchanged."
    : "Your research question guides the analyst. The public collector never receives it. If you opt into Bedrock, private prompts and tool results go to AWS.";
  if (settings.extras.includes("market-insights")) {
    $("instruction-mode").textContent = "Market Insights";
    $("instruction-note").textContent = "Your instructions guide which market signals the team reviews and which ones deserve an alert.";
  }
  showDirty("dirty", Object.keys({...original, ...settings}).some(k =>
    JSON.stringify(original[k]) !== JSON.stringify(settings[k])));
  const out = $("preview");
  clearTimeout(previewTimer);
  if (!settings.markets.length && !settings.plugins?.length) {
    out.textContent = "Choose a market or a data provider for this project.";
    return;
  }
  previewTimer = setTimeout(async () => {
    try {
      const { plan: p } = await request("/api/preview", { settings });
      if (version !== previewVersion) return;
      out.replaceChildren();
      for (const [label, items] of [
        ["Stocks", p.stocks],
        ["Futures", p.commodities],
      ]) {
        if (items.length) row(out, label, items.join(", "), "div");
      }
      if (p.event_limit && !p.extras?.includes("event-moves"))
        row(
          out,
          "Polymarket",
          "Up to " +
            p.event_limit +
            " events" +
            (p.event_ids.length ? " · IDs " + p.event_ids.join(", ") : ""),
          "div",
        );
      if (p.base) {
        row(out, "Base", "WETH/USDC · Both sizes" + (p.base_status ? " · Network status" : ""), "div");
        row(out, "Public price gap", "Up to 5 extra quotes in 45 seconds", "div");
        if (!p.stocks.length && !p.commodities.length && !p.event_limit)
          row(out, "Live checks", "Both sizes for up to 5 minutes after a scan", "div");
      }
      if (p.extras?.length) row(out, preset.checked ? "Price alerts" : "Additional data",
        p.extras.map(s => feedName(s, p.benchmark)).join(" · "), "div");
      if (settings.interval === 1200 && p.extras?.includes("reference") && p.commodities.some(s => ["GC=F","SI=F"].includes(s)))
        row(out, "Metals timer", "When installed, one extra spot quote per selected metal midway between scans.", "div");
      for (const action of p.plugins || []) row(out, feeds.providerName(action.provider), feeds.publicInputs(action), "div");
      if (p.plugins?.length && !settings.markets.length) row(out, "Readings only", "Saved in Findings without analyst scoring.", "div");
      if (p.topics.length) row(out, "Hacker News", p.topics.join(", "), "div");
      if (p.rss.length)
        row(
          out,
          "RSS",
          p.rss.map((s) => feedLabels[s]).join(", "),
          "div",
        );
    } catch (e) {
      if (version === previewVersion) out.textContent = e.message;
    }
  }, 170);
}
function fill(s) {
  original = s;
  previewSchedule();
  fillFeeds(s);
  // Capture the catalog's count on load/save only. Draft edits and feed
  // suggestions can change the picker without changing the saved project.
  $("project-feeds").textContent = $("selected-count").textContent;
}
function fillFeeds(s) {
  form.elements.benchmark.value = s.benchmark || "QQQ";
  for (const el of form.elements) {
    const val = s[el.name];
    if (val === undefined || el.name === "benchmark") continue;
    if (el.type === "checkbox") el.checked = Array.isArray(val) ? val.includes(el.value) : val;
    else el.value = Array.isArray(val) ? val.join(", ") : val;
  }
  feeds.load(s.plugins || []);
  preview();
}
function feedName(id, benchmark) {
  return id === "tech-index" ? (benchmark || "QQQ") + " benchmark" : feedLabels[id];
}
const feedLabels = {
  downloads: "Hugging Face model downloads",
  "openai": "OpenAI news",
  anthropic: "Anthropic newsroom",
  "google-ai": "Google AI news",
  "huggingface": "Hugging Face blog",
  "coreweave": "CoreWeave investor news",
  "oracle": "Oracle investor news",
  "lab-usage": "AI usage headlines via Google News",
  fed: "Federal Reserve", markets: "CNBC", jobs: "BLS jobs", cpi: "BLS CPI", hn: "Hacker News",
  releases: "BLS monthly data", macro: "Treasury yields and dollar index",
  "event-news": "Google News · fixed topics on every catalogue scan",
  "market-insights": "Market Insights · Five-minute bars",
  "event-moves": "Polymarket & Kalshi · Price alerts",
  reference: "Independent spot quotes", books: "Event books and trades", execution: "Base quotes and receipts",
};
let evidenceTimer, evidenceVersion = 0, lastDraft, savedQuestion;
function planEvidence(retry = false) {
  if (!original) return;
  const question = privateForm.elements.mandate.value.trim(), settings = current(),
    draft = JSON.stringify([selected?.id, question, settings]);
  if (draft === lastDraft && retry !== true) return;
  lastDraft = draft;
  $("first-feeds").hidden = true;
  const version = ++evidenceVersion, out = $("evidence-plan"), apply = $("apply-evidence");
  apply.disabled = true;
  clearTimeout(evidenceTimer);
  out.replaceChildren();
  if (!question || preset.checked || settings.extras.includes("market-insights") || selected?.agent) return;
  evidenceTimer = setTimeout(async () => {
    try {
      const result = await request("/api/evidence", {question, settings, id: selected?.id, saved: savedQuestion === question, retry: retry === true});
      if (version !== evidenceVersion) return;
      const n = result.needs;
      const targets = [...n.stocks, ...n.commodities];
      if (n.events) targets.push(n.extras.includes("event-moves") ? "Polymarket and Kalshi" : "Polymarket " + n.event_ids.join(", "));
      if (n.base) targets.push("Base WETH/USDC");
      row(out, "Targets", targets.join(" · ") || "Check the selected markets", "div");
      const feeds = [...n.extras, ...n.rss].map(s => feedName(s, n.benchmark));
      if (feeds.length) row(out, "Sources", feeds.join(" · "), "div");
      if (n.missing.length) row(out, "Still needed", n.missing.join(" "), "div");
      if (n.checks.length) row(out, "Checks", n.checks.join(" "), "div");
      if (!result.changed && targets.length) row(out, "Collection", "These feeds are already selected in the draft. Verify coverage after collecting.", "div");
      if (result.pending) {
        row(out, "Local model", "Checking the saved question for other data needs…", "div");
        evidenceTimer = setTimeout(() => { lastDraft = null; planEvidence(); }, 3000);
      } else if (result.fallback) {
        row(out, "Local model", "Unavailable. Showing keyword suggestions only.", "div");
        const again = document.createElement("button");
        again.type = "button";
        again.textContent = "Retry local analysis";
        again.onclick = () => planEvidence(true);
        out.append(again);
      }
      else if (result.semantic) row(out, "Local model", "Check suggested symbols and missing sources before use.", "div");
      if (selected && !selected.enabled && !selected.settings.markets.length &&
          !selected.settings.plugins?.length && result.changed && result.settings.markets.length &&
          !result.pending && !result.settings.plugins?.length && !result.settings.topics.length) {
        const proposed = result.settings;
        const sources = [marketNames({settings:proposed}), ...proposed.rss.map(id => feedName(id) || id),
          ...proposed.extras.filter(id => id !== "tech-index").map(id => feedName(id) || id),
          proposed.hacker_news ? "Hacker News" : ""].filter(Boolean);
        $("first-sources").textContent = sources.join(" · ");
        $("first-feeds").hidden = false;
        $("save-first-feeds").onclick = async () => {
          if (!privateForm.reportValidity() || version !== evidenceVersion || savingMandate) return;
          if (draft !== JSON.stringify([selected?.id, privateForm.elements.mandate.value.trim(), current()])) return planEvidence();
          try {
            const saved = await changeMandate("configure", {name:titleField.value, question, settings:proposed});
            projects.open(saved);
            await update();
          } catch (err) { message(err.message, true); }
        };
      }
      apply.disabled = !result.changed;
      apply.onclick = () => {
        if (draft !== JSON.stringify([selected?.id, privateForm.elements.mandate.value.trim(), current()])) return planEvidence();
        // Stage suggestions without replacing the saved feeds or the schedule draft.
        fillFeeds(result.settings);
        planEvidence();
        location.hash = "/collection";
      };
    } catch (err) {
      if (version === evidenceVersion) out.textContent = err.message;
    }
  }, 300);
}
privateForm.elements.mandate.addEventListener("input", planEvidence);
form.oninput = (e) => {
  if (e.target.type === "search") return;
  preview();
  planEvidence();
};
form.onreset = (e) => {
  e.preventDefault();
  fill(original);
  planEvidence();
  message("");
};
// Separate drafts share a single revision. Saving one tab never publishes or
// discards pending changes from the other.
const scheduleForm = $("schedule-form");
const scheduleKeys = ["interval", "news_interval", "retention_days"];
function duration(seconds) {
  for (const [unit, name] of [[86400,"day"],[3600,"hour"],[60,"minute"],[1,"second"]]) {
    if (seconds > 0 && seconds % unit === 0) return seconds === unit ? name : seconds / unit + " " + name + "s";
  }
  return "—";
}
let scheduleEditor, scheduleHoursState;
function scheduleDraft() {
  return scheduleValues(original, scheduleForm.elements, scheduleEditor?.value());
}
function previewSchedule() {
  const draft = scheduleDraft(), out = $("schedule-preview");
  for (const b of $("scan-presets").children) b.setAttribute("aria-pressed", String(Number(b.value) === draft.interval));
  showDirty("schedule-dirty", scheduleKeys.some(k => draft[k] !== original[k]) || JSON.stringify(draft.calendar) !== JSON.stringify(original.calendar));
  out.replaceChildren();
  if (draft.calendar && !scheduleEditor.validate()) { out.textContent = "Check your chosen days and times."; return; }
  if (!scheduleForm.matches(":valid")) { out.textContent = "Check the interval and history limits."; return; }
  if (draft.calendar) row(out, scheduleLabel(draft), "Research host time. Each run includes news and status feeds.", "div");
  else row(out, "Scan every " + duration(draft.interval), selected?.settings.extras?.includes("market-insights") ? "Market Insights uses five-minute bars from the last 24 hours." : "News and status at most once every " +
    duration(Math.ceil(draft.news_interval / draft.interval) * draft.interval) + ".", "div");
  if (selected?.settings.briefing) row(out, "Briefing", "Findings keeps the latest summary. No alerts are sent.", "div");
  if (selected?.settings.extras.includes("event-moves"))
    row(out, "Price alerts", "This feed uses fixed price and liquidity rules. Change feeds for model-based research.", "div");
  else if (selected && !selected.settings.markets.length && !selected.settings.plugins?.length)
    row(out, "Paused", "You can save a schedule now. Add instructions and data feeds before enabling it.", "div");
  else if (selected && !selected.settings.markets.length)
    row(out, "Readings only", "Add a market for model-based research.", "div");
  else if (selected && !selected.enabled)
    row(out, "Paused", "Enable this project to run it on schedule.", "div");
}
function fillSchedule(s) {
  for (const k of scheduleKeys) scheduleForm.elements[k].value = s[k];
  scheduleEditor = repeatEditor(scheduleForm, s.calendar, () => scheduleHoursState, previewSchedule);
}
for (const b of $("scan-presets").children) b.onclick = () => {
  scheduleForm.elements.interval.value = b.value;
  previewSchedule();
};
scheduleForm.oninput = previewSchedule;
scheduleForm.onreset = e => { e.preventDefault(); fillSchedule(original); previewSchedule(); };
function savedPublic(settings, scheduleOnly) {
  if (scheduleOnly) {
    original = settings;
    fillSchedule(settings);
    previewSchedule();
    preview();
  } else fill(settings);
}
async function savePublic(e) {
  e.preventDefault();
  const scheduleOnly = e.currentTarget === scheduleForm;
  const settings = scheduleOnly ? {...original, ...scheduleDraft()} : current();
  if (settings.retention_days && settings.retention_days !== original.retention_days &&
      !confirm("After a successful scan, delete eligible public history older than " + settings.retention_days + " days?")) return;
  try {
    if (hasProfile) await changeMandate("feeds", {settings}, scheduleOnly);
    else savedPublic((await request("/api/collection", {settings, previous: original})).settings, scheduleOnly);
    const saved = selected;
    const title = (scheduleOnly ? "Schedule" : "Feeds") + " saved for " + saved.name + ". ";
    try {
      showActivity(await update());
    } catch {
      return message(title + "Refresh to see the next run.");
    }
    if (selected.id === saved.id) message(title + (scheduleOnly ?
      savedScheduleSummary(roster.find(m => m.id === saved.id) || saved) :
      "Changes apply on the next scan unless the command overrides them."), false, scheduleOnly ? "schedule-dirty" : "dirty");
  } catch (err) { message(err.message, true); }
}
form.onsubmit = scheduleForm.onsubmit = savePublic;
privateForm.onsubmit = async (e) => {
  e.preventDefault();
  try {
    await changeMandate("edit", {name: titleField.value, question: privateForm.elements.mandate.value});
    message(selected.settings.extras.includes("event-moves") ?
      "Instructions saved. Alerts still use the price and liquidity rules shown in Activity → Project plans." :
      "Instructions saved. Enabled projects use them on the next scan.");
  } catch (err) {
    message(err.message, true);
  }
};
function motion(state) {
  mo.dataset.state = state;
  mo.toggleAttribute("data-team", state === "team");
  animate(state);
}
async function update() {
  const version = rosterVersion;
  const data = await request("/api/summary");
  currentModel = data.model;
  researchModel = data.research_model;
  hasProfile = data.activity.research.configured;
  if (!location.hash && (!hasProfile || data.activity.preview) && document.body.dataset.page !== "system") showTab("system");
  projects.model(data.models.find(m => m.id === currentModel), data.alerts);
  document.body.dataset.configured = String(hasProfile);
  // A missing Insights model must not block independent price checks.
  const independent = data.mandates.filter(m => !m.settings.extras.includes("market-insights"));
  needsModel = hasProfile && !researchModel && !movesOnly({ ...data, mandates: independent });
  findingCounts.clear();
  for (const m of data.filters.mandates) findingCounts.set(m.id, m.reviews);
  if (!savingMandate && version === rosterVersion) {
    marketTelegram = !!data.market_telegram;
    roster = data.mandates;
    lastChecks = data.mandate_checks || {};
    runHealth = data.mandate_runs || {};
    const target = selected?.id ?? initialMandateId();
    const match = roster.find((m) => m.id === target) || roster.find((m) => m.enabled) || roster[0];
    if (!selected || !roster.some(m => m.id === selected.id) ||
        (!draftChanged() && selected.revision !== match.revision)) chooseMandate(match);
    else drawMandates();
    const setup = document.body.dataset.cli + " setup";
    $("private-hint").textContent = researchModel ? "Research model · " + researchModel :
      hasProfile ? "Polymarket and Kalshi price alerts run without a model. Market Insights needs a model. Use " + setup + " to add one." :
      "Create a profile with " + setup + " first.";
  }
  revision = data.activity.revision;
  hosted = !movesOnly(data) && data.models.some((m) => m.id === researchModel && m.backend === "bedrock");
  if (lead !== undefined && data.lead && data.lead !== lead) {
    motion("found");
    clearTimeout(celebration);
    celebration = setTimeout(() => {
      celebration = null;
      motion("idle");
    }, 3200);
  }
  lead = data.lead;
  $("markets").textContent = [...new Set(data.mandates.filter((m) => m.enabled).flatMap((m) => m.settings.markets))]
    .map((m) => (m === "prediction-markets" ? "prediction markets" : m))
    .join(" · ");
  updateFindingSummary(data);
  if (!$("findings").hidden) loadFindings(findingPage);
  renderActivity(data);
  return data.activity;
}
const pitch = document.querySelector(".pitch"),
  toggle = $("research-toggle"),
  stopResearch = $("research-stop");
let pending = false,
  controlVersion = 0,
  hosted = false;
function displayRunStatus([state, label, detail]) {
  $("run-status").dataset.state = state;
  if ($("run-label").textContent !== label) $("run-label").textContent = label;
  if ($("run-detail").textContent !== detail) $("run-detail").textContent = detail;
}
const hoursForm = $("hours-form"),
  limitHours = $("hours-limit"),
  startTime = $("hours-start"),
  endTime = $("hours-end"),
  saveHours = $("hours-save");
let savedWindow, editingHours = false;
function hoursInputs() {
  startTime.disabled = endTime.disabled = !limitHours.checked;
  const overnight = limitHours.checked && endTime.value && endTime.value < startTime.value;
  $("hours-result").textContent = overnight ? "Ends the following day." : "";
  endTime.setCustomValidity(limitHours.checked && startTime.value === endTime.value ?
    "Choose different start and end times." : "");
}
hoursForm.oninput = () => {
  editingHours = true;
  hoursInputs();
};
function showHours({ hours, mode, scheduled, watching }) {
  scheduleHoursState = hours;
  $("schedule-zone").textContent = "Working hours · " + scheduleHours(hours);
  scheduleEditor?.validate();
  const w = hours.window;
  $("hours-clock").textContent = "Research host time · " + hours.host_time;
  $("hours-current").textContent = w ? w.start + " – " + w.end + " daily" : "No daily limit";
  $("hours-state").textContent = mode !== "enabled" ? "Research is manually " + mode + "." :
    !watching && (!scheduled || hosted) ? "Saving hours does not start a watcher." :
    !hours.open ? "Outside working hours. Research can resume from " + w.start + "." :
    w ? "Research is allowed until " + w.end + "." : "Research can run at any time.";
  if (editingHours || (savedWindow !== undefined && savedWindow?.start === w?.start && savedWindow?.end === w?.end)) return;
  savedWindow = w;
  limitHours.disabled = saveHours.disabled = false;
  limitHours.checked = Boolean(w);
  startTime.value = w?.start || "08:00";
  endTime.value = w?.end || "20:00";
  hoursInputs();
}
hoursForm.onsubmit = async (event) => {
  event.preventDefault();
  if (pending || savedWindow === undefined) return;
  pending = true;
  controlVersion++;
  saveHours.disabled = limitHours.disabled = startTime.disabled = endTime.disabled = true;
  $("hours-result").textContent = "Saving…";
  const nextWindow = limitHours.checked ? { start: startTime.value, end: endTime.value } : null;
  try {
    const a = await request("/api/research", { action: "hours", previous: savedWindow, window: nextWindow });
    editingHours = false;
    savedWindow = undefined;
    showActivity(a);
    $("hours-result").textContent = nextWindow ? "Working hours saved." : "Daily limit removed.";
  } catch (error) {
    $("hours-result").textContent = error.message;
  } finally {
    pending = false;
    saveHours.disabled = limitHours.disabled = false;
    startTime.disabled = endTime.disabled = !limitHours.checked;
  }
};
const renderSwarm = agentMap($("swarm"));
function showActivity(a) {
  const groups = swarmGroups(a, roster);
  renderSwarm(groups);
  showHours(a.research);
  displayRunStatus(researchStatus(a, groups));
  const { mode, scheduled, watching, workers, configured, hours } = a.research;
  const busy = a.scans || a.study || (a.collecting && watching);
  const stopping = mode === "stopped" && (workers || watching || busy);
  const active = (scheduled && configured && !hosted) || watching || workers || busy;
  const action = mode === "paused" ? "resume" : mode === "stopped" ? "restart" : active ? "pause" : "start";
  const labels = { pause: "Pause", resume: "Resume", restart: "Restart", start: "Start" };
  pitch.dataset.mode = mode;
  toggle.value = action;
  toggle.textContent =
    (hosted && !watching && mode !== "enabled" ? "Enable" : labels[action]) + " research";
  if (action === "pause") toggle.title = "Finish current work, then pause scans and studies.";
  else if (!hours.open) toggle.title = "Allow research during working hours.";
  else if (watching) toggle.title = "Continue the current watcher.";
  else if (hosted) toggle.title = "Allow new runs from the terminal.";
  else
    toggle.title = scheduled
      ? "Run a scan now and keep the current schedule."
      : "Start a continuous watcher with saved settings.";
  toggle.hidden = (!configured && !active) || (hosted && action === "start");
  toggle.disabled = stopping || (configured && !active && (needsModel || hasProfile === undefined));
  stopResearch.disabled = false;
  stopResearch.hidden = mode === "stopped" || action === "start";
  stopResearch.title = "Cancel current work and prevent new scans and studies.";
  let status, activitySummary;
  if (mode === "stopped") {
    status = stopping ? "Stopping research…" : "Research stopped. Your findings are saved.";
  } else if (mode === "paused") {
    status = busy
      ? "Pausing after the current work finishes…"
      : "Research paused. No new scans or studies will start.";
  } else if (configured && !hours.open) {
    status = busy ? "Working hours ended. Finishing cleanup…" :
      "Outside working hours. Research is allowed from " + hours.window.start + " to " + hours.window.end + " daily.";
  } else if (a.scans) {
    status = "Mo is checking the latest snapshot…";
  } else if (a.study) {
    status = "Mo is researching past observations…";
  } else if (a.collecting) {
    status = "Mo is collecting public market data…";
  } else if (!configured) {
    if (a.preview === "failed") activitySummary = "Collection failed. Retry from Activity or check your data feeds.";
    status = a.preview ? "Explore public quotes without AWS or a model." : "Create a profile to start research.";
  } else if (needsModel && !active) {
    status = "Choose a model with " + document.body.dataset.cli + " setup before starting research.";
  } else if (hosted && !watching) {
    status = hasCurrentFindings ? "Start Bedrock research in a terminal with --bedrock-region." : "Choose a region in Activity to test your model.";
  } else if (watching || scheduled) {
    const failed = roster.filter(m => m.enabled && runHealth[m.id] && !["Completed", "Waiting for market"].includes(runHealth[m.id].status));
    if (failed.length) activitySummary = "Research on · Some checks need attention.";
    status = failed.length ? "Research on · Check Activity for " + failed.map(m => m.name).join(", ") : lead
      ? "Research on · A validated finding is ready for review."
      : "Research on · Waiting for the next scan.";
  } else {
    status = workers ? "Mo is preparing research…" : "Start monitoring with your saved collection.";
  }
  const hoursWindow = hours.window;
  $("activity-hours").textContent = (hoursWindow ? hoursWindow.start + "–" + hoursWindow.end + " daily" : "No daily limit") +
    " · Host time " + hours.host_time;
  const live = (a.research.validating ? "Running a historical test. " : "") + (activitySummary || status);
  if ($("system-status").textContent !== live) $("system-status").textContent = live;
  if ($("activity").textContent !== status) $("activity").textContent = status;
  projects.status(a.research, a.jobs || []);
  if (!celebration) motion(a.study || a.scans > 1 ? "team" : busy ? "searching" : "idle");
}
async function changeResearch(action) {
  if (pending) return;
  const previous = pitch.dataset.mode;
  pending = true;
  controlVersion++;
  const transition = { start: "Starting", resume: "Resuming", restart: "Restarting", stop: "Stopping", pause: "Pausing" };
  displayRunStatus(["pending", transition[action], "Updating research"]);
  toggle.disabled = stopResearch.disabled = true;
  message("");
  try {
    showActivity(await request("/api/research", { action, previous }));
  } catch (e) {
    renderSwarm(null);
    displayRunStatus(researchStatus(null));
    message(e.message, true);
    toggle.disabled = false;
  } finally {
    stopResearch.disabled = false;
    pending = false;
  }
}
toggle.onclick = () => changeResearch(toggle.value);
stopResearch.onclick = () => changeResearch("stop");

async function poll() {
  const version = controlVersion;
  try {
    if (!document.hidden && !pending) {
      const a = await request("/mo.json");
      if (version === controlVersion) showActivity(a);
      if (version === controlVersion && (!original || a.revision !== revision)) {
        try {
          // The worker may have handed off while the summary was loading.
          const latest = await update();
          if (version === controlVersion) showActivity(latest);
        } catch (error) {
          if (version === controlVersion) {
            $("activity").textContent = $("system-status").textContent = "Dashboard refresh failed. " + error.message;
          }
        }
      }
    }
  } catch (e) {
    if (version === controlVersion) {
      renderSwarm(null);
      displayRunStatus(researchStatus(null));
      projects.status(null, []);
      $("system-status").textContent = $("activity").textContent = "Cannot reach the dashboard. Retrying…";
      toggle.disabled = stopResearch.disabled = true;
      if (!celebration) motion("idle");
    }
  }
  setTimeout(poll, 2000);
}
poll();
