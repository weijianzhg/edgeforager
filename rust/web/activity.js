"use strict";

function findingsPath(id) {
  return id ? "#/findings/" + encodeURIComponent(id) : "#/findings";
}

function activityTime(value) {
  const date = new Date(typeof value === "number" ? value * 1000 : value);
  if (!value || !Number.isFinite(date.getTime())) return "Time unavailable";
  return date.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

function newsCoverageText(coverage) {
  if (!coverage) return "";
  const { items, topics, missing } = coverage;
  if (![items, topics, missing].every(Number.isSafeInteger)) return "";
  return items + " headlines · " + (topics - missing) + " of " + topics + " news topics available";
}

function alertOutcome(check) {
  if (!check) return "";
  if (check.sent || check.reason === "sent") return "Alert sent.";
  if (check.reason === "not-validated" && check.stage === "costs")
    return "No alert. The price gap didn’t cover costs.";
  return {
    "not-validated": "No alert. The finding didn’t meet the review requirements.",
    "below-threshold": "No alert. The score or conviction was too low.",
    "digest-queued": "Queued for the daily digest.",
    "stale-quote": "No alert. The quote was too old.",
    "missing-recheck": "No alert. A second quote was unavailable.",
    "recheck-failed": "No alert. The second quote didn’t pass the checks.",
    "unverified-funding": "No alert. Funding couldn’t be verified.",
    "wrong-source": "Only live findings can trigger alerts.",
    disabled: "Alerts were off.",
    unauthorized: "Alert blocked. Check the recipient in Alert settings.",
    cooldown: "No repeat alert during the cooldown.",
    duplicate: "Duplicate alert skipped.",
    pending: "Alert delivery pending.",
    failed: "Alert delivery failed. Check Alert settings.",
    unconfirmed: "Alert delivery unconfirmed.",
  }[check.reason] || (check.reason ? "Alert status · " + check.reason.replaceAll("-", " ") : "");
}

// A decision and its delivery record may arrive at different times. Never
// attribute an older alert to a new check, or a past decision to a failed run.
function activityResult(run, check) {
  if (!run && !check) return { label: "No checks yet", detail: "Waiting for the first recorded check." };
  if (run?.category === "OpenShell gateway unavailable") {
    return {
      label: run.category, tone: "neutral", gateway: true,
      detail: "Run openshell status -o json on the research host. Connect a local HTTPS gateway, then restart research.",
      report: run.last_fresh_card, previous: true,
    };
  }
  if (run?.provider_check) {
    const {received, requested} = run.provider_check;
    const complete = run.status === "Completed";
    return {label: complete ? "Readings saved" : run.status, tone: complete ? "good" : "neutral",
      detail: received + " of " + requested + " provider actions returned data."};
  }
  const closed = run?.closed?.length ? "Skipped closed markets · " + run.closed.join(", ") + "." : "";
  const moves = run?.event_moves;
  if (run && run.status !== "Completed" && !Number.isFinite(moves?.compared)) {
    const waiting = run.status === "Waiting for market";
    const notes = closed ? [closed] : [];
    if (run.missing?.length) notes.push("Missing quotes for " + run.missing.join(", ") + ".");
    if (run.stale?.length) notes.push("Waiting for fresh quotes for " + run.stale.join(", ") + ".");
    if (run.oldest_quote) notes.push("Oldest quote · " + activityTime(run.oldest_quote) + ".");
    const reason = run.deferred?.reason || run.category;
    if (reason && reason !== run.status) notes.push(reason + ".");
    if (run.deferred?.retry_at) notes.push("Retry after " + activityTime(run.deferred.retry_at) + ".");
    if (run.failures > 1) notes.push(run.failures + " consecutive unsuccessful checks.");
    return {
      label: run.status,
      tone: waiting ? "" : "neutral",
      detail: notes.join(" ") || (waiting ? "Waiting for fresh market prices." : "No new decision from this check."),
      report: run.last_fresh_card,
      previous: true,
    };
  }
  if (Number.isFinite(moves?.compared)) {
    const counts = [moves.compared.toLocaleString() + (moves.compared === 1 ? " price compared" : " prices compared")];
    if (moves.triggered != null) counts.push(moves.triggered + " qualified");
    const news = newsCoverageText(moves.news_coverage);
    if (news) counts.push(news);
    if (moves.thin) counts.push(moves.thin + " lacked sufficient liquidity");
    if (moves.unverified_trades) {
      const gaps = moves.trade_gaps;
      if (gaps) {
        if (gaps.missing_history) counts.push(gaps.missing_history + " missing Kalshi trade history");
        if (gaps.stale) counts.push(gaps.stale + " stale Kalshi prices");
        if (gaps.price_mismatch) counts.push(gaps.price_mismatch + " unmatched Kalshi prices");
      } else {
        counts.push(moves.unverified_trades + " skipped for stale or unverified Kalshi trades");
      }
    }
    if (moves.depth_unavailable) counts.push(moves.depth_unavailable + (moves.depth_unavailable === 1 ? " missing order book" : " missing order books"));
    if (run.status !== "Completed") {
      if (moves.partial_prices && run.status !== "Missing prices") counts.push("Missing prices");
      counts.push((moves.sent || 0) + (moves.sent === 1 ? " alert sent" : " alerts sent"));
      return { label: run.status, detail: counts.join(" · "), tone: "neutral" };
    }
    return {
      label: moves.sent ? moves.sent + (moves.sent === 1 ? " alert sent" : " alerts sent") : "No alerts sent",
      tone: moves.sent ? "good" : "",
      detail: counts.join(" · "),
    };
  }
  const report = run ? run.card_id : check.id;
  const matching = report && check?.id === report ? check : null;
  const verdict = run?.verdict || matching?.verdict;
  const label = {
    REVIEW: "For review",
    REJECT: "Rejected",
    INSUFFICIENT_EVIDENCE: "Insufficient evidence",
  }[verdict] || "Completed";
  return {
    label,
    tone: verdict === "REVIEW" ? "good" : "",
    detail: [closed, alertOutcome(matching)].filter(Boolean).join(" "),
    report,
  };
}

function renderActivity(data) {
  const get = (id) => document.getElementById(id);
  function add(parent, tag, text, cls) {
    const el = document.createElement(tag);
    if (text != null) el.textContent = text;
    if (cls) el.className = cls;
    parent.append(el);
    return el;
  }
  const last = data.last || {}, desc = last.request_descriptor;
  const symbols = [...(desc?.symbols || []), ...(desc?.has_base_dex ? ["WETH/USDC"] : [])];
  get("collection-time").textContent = last.ts
    ? (last.request_capture ? "Last collection" : "Last replay") + " · " + activityTime(last.ts)
    : "No collection yet";
  get("collection-detail").textContent = symbols.join(", ") || (last.ts ? "Saved market data" : "");
  const errors = get("activity-errors");
  errors.hidden = !last.errors?.length;
  errors.textContent = errors.hidden ? "" : "Feed errors in the latest collection · " + last.errors.join(", ");

  get("workflow-plans").hidden = !data.mandates.length;
  if (document.body.dataset.page === "system") loadWorkflowRuns();

  const metrics = get("metrics"), models = get("models");
  metrics.replaceChildren();
  models.replaceChildren();
  function metric(title, text, parent = metrics) {
    if (!text) return;
    add(parent, "dt", title);
    add(parent, "dd", text);
  }
  const { watch, resources, study } = data;
  const count = last.request_capture?.request_count;
  if (count != null) metric("Latest collection", count + (count === 1 ? " request" : " requests"));
  metric("Watch cycles", (watch.completed || 0) + " completed (" + (watch.partial || 0) + " partial) · " + (watch.failed || 0) + " failed");
  metric("Last Base alert check", data.dex?.stage?.replaceAll("-", " "));
  metric("Automatic research", study?.reason);
  metric("Last research decision", study?.last_decision);
  metric("Last recorded outcome", data.memory?.outcome_class?.replaceAll("_", " ").toLowerCase());
  metric("Host resources", [
    Number.isFinite(resources.memory_available_bytes) && Math.round(resources.memory_available_bytes / 2 ** 30) + " GiB free",
    Number.isFinite(resources.gpu_temperature_c) && "GPU " + resources.gpu_temperature_c + " °C",
  ].filter(Boolean).join(" · ") || "Unavailable");
  if (resources.memory_route === "external-openai" && resources.reason) {
    metric("Model startup", resources.reason);
  }
  const modelName = id => data.models.find(m => m.id === id)?.name || id || "None selected";
  metric("Chat model", modelName(data.model));
  metric("Research model", modelName(data.research_model));
  for (const m of data.models) metric(m.name, m.backend + (m.installed ? " · Installed" : ""), models);
}

// Run rows are independent of the current project and its latest check.
function runProjectName(run, project) {
  return project?.name || "Archived project · " + run.mandate_id.slice(0, 8);
}

function runType(run, project) {
  if (run.event_moves) return "Price monitor";
  if (run.market_insights) return "Market Insights";
  if (run.provider_check) return "Data collection";
  if (run.card_id) return "Research";
  if (run.revision && project?.revision === run.revision) return workflowPlan(project).type;
  return "Scheduled run";
}

let runPage = 1, runRequest = 0, renderedRuns;
async function loadWorkflowRuns(page = runPage, focus = false) {
  const version = ++runRequest;
  const list = $("activity-runs"), pager = $("run-pages");
  if (!list.childElementCount) list.textContent = "Loading runs…";
  try {
    const data = await request("/api/workflow-runs?page=" + page);
    if (version !== runRequest) return;
    const owners = new Map(roster.map(m => [m.id, m]));
    const key = JSON.stringify([data, roster.map(m => [m.id, m.revision])]);
    if (renderedRuns === key) return;
    runPage = data.page;
    pager.hidden = data.pages <= 1;
    $("run-prev").disabled = data.page <= 1;
    $("run-next").disabled = data.page >= data.pages;
    $("run-page").textContent = "Page " + data.page + " of " + data.pages;
    const rows = data.runs.map(run => {
      const owner = owners.get(run.mandate_id);
      const result = activityResult(run);
      const button = document.createElement("button");
      button.type = "button";
      button.setAttribute("aria-haspopup", "dialog");
      const name = document.createElement("span");
      name.textContent = runProjectName(run, owner);
      const time = document.createElement("small");
      time.textContent = activityTime(run.time) + " · " + runType(run, owner);
      name.append(time);
      const badge = document.createElement("span");
      badge.className = "tag " + (result.tone || "");
      badge.textContent = result.label;
      button.append(name, badge);
      button.onclick = () => projects.showRun(run, owner);
      return button;
    });
    if (!rows.length) {
      const empty = document.createElement("p");
      empty.textContent = "Scheduled runs will appear here when they finish.";
      rows.push(empty);
    }
    list.replaceChildren(...rows);
    if (focus && document.body.dataset.page === "system" && rows[0].tagName === "BUTTON") {
      rows[0].focus({preventScroll:true});
      list.scrollIntoView({block:"start"});
    }
    renderedRuns = key;
  } catch {
    if (version !== runRequest) return;
    renderedRuns = null;
    pager.hidden = true;
    const retry = document.createElement("button");
    retry.textContent = "Couldn’t load runs. Try again";
    retry.onclick = () => loadWorkflowRuns(page, true);
    list.replaceChildren(retry);
  }
}
