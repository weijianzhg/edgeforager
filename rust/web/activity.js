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
    const counts = [moves.compared.toLocaleString() + (moves.compared === 1 ? " price compared" : " prices compared"), moves.triggered + " qualified"];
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

  const list = get("activity-checks");
  const enabled = data.mandates.filter(m => m.enabled);
  get("activity-count").textContent = enabled.length + " of " + data.mandates.length + " projects enabled";
  const rows = enabled.map(m => {
    const run = data.mandate_runs?.[m.id], check = data.mandate_checks?.[m.id];
    return { m, run, time: run ? run.time : check?.time, result: activityResult(run, check) };
  });
  rows.sort((a, b) => (Date.parse(b.time) || 0) - (Date.parse(a.time) || 0));
  list.replaceChildren();
  if (!rows.length) {
    add(list, "p", "All projects are paused.");
    add(list, "a", "Manage projects →", "report-link").href = "#/collection";
  }
  for (const { m, run, time, result } of rows) {
    const item = add(list, "article");
    const info = add(item, "div");
    add(info, "b", m.name);
    const seconds = m.settings.interval;
    const interval = seconds % 60 ? seconds + " sec" : seconds / 60 + " min";
    add(info, "small", (time ? activityTime(time) + " · " : "") + (m.settings.calendar ? scheduleLabel(m.settings) : "Scan interval " + interval));
    const outcome = add(item, "div");
    add(outcome, "span", result.label, "tag " + (result.tone || ""));
    if (result.detail) add(outcome, "p", result.detail);
    if (run?.feed_errors) add(outcome, "small", run.feed_errors + (run.feed_errors === 1 ? " feed error" : " feed errors"), "feed-warning");
    const action = add(item, "div");
    if (!result.report && data.readings?.[m.id]) {
      const link = add(action, "a", m.settings.briefing ? "View briefing →" : "View readings →", "report-link");
      link.href = findingsPath(m.id);
      link.onclick = () => { get("reading-panel").open = true; };
    } else if (result.report) {
      const title = result.previous ? "Previous decision" : "View decision";
      add(action, "a", title + " →", "report-link").href = "#/reports/" + encodeURIComponent(result.report);
      if (result.previous && run.last_fresh) add(action, "small", activityTime(run.last_fresh));
    } else if (!result.gateway && (run?.feed_errors || run?.status === "Collection failed" || run?.missing?.length)) {
      add(action, "a", "Check feeds →", "report-link").href = "#/collection";
    }
  }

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
