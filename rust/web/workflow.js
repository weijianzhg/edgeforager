"use strict";

// Project plans describe scheduled work. Only a matching saved report can
// supply the actual assignments, handoffs and verdict for a completed run.
function workflowPlan(m) {
  const s = m.settings;
  if (m.agent?.trails_bps != null) return {
    type: "Benchmark monitor", path: "Compare returns → Check threshold",
    steps: [["Compare returns", "Measure the gap between the stock and its benchmark."],
      ["Apply the rule", "Flag a shortfall of at least " + m.agent.trails_bps + " basis points. This rule runs without a model."]],
  };
  if (s.extras?.includes("event-moves")) return {
    type: "Price monitor", path: "Compare prices → Check liquidity → Alert",
    steps: [
      ["Compare prices", "Compare fresh Polymarket and Kalshi prices with earlier readings."],
      ["Check liquidity", "Apply the movement threshold and check trade and order book coverage."],
      ["Qualifying alerts", "The price monitor uses rules. It doesn’t send the results to a research team."],
    ],
  };
  if (s.extras?.includes("market-insights")) return {
    type: "Market Insights", insights: true, path: "Collect bars → Review signals → Alert",
    steps: [
      ["Collect market data", "Update five-minute price bars and look for signals."],
      ["Review signals", "The model uses your instructions and recent alerts to select signals. A second pass checks any proposed alerts against the data."],
      ["Publish updates", "Check Market Insights for live alerts. New alerts are withheld if model review is unavailable."],
    ],
  };
  if (s.briefing) return {
    type: "Scheduled briefing", path: "Collect data → Write briefing → Save",
    steps: [
      ["Collect data", "Gather current readings from the project’s feeds."],
      ["Write the briefing", "The researcher answers the saved question using those readings. Briefings skip independent review."],
      ["Save in Findings", "Open Findings to read the briefing."],
    ],
  };
  if (!s.markets.length && !s.plugins?.length) return {
    type: "Research project", path: "Set up research",
    steps: [["Choose data feeds", "Add a market or provider before running this project. You can save instructions first to see suggested feeds."]],
  };
  if (!s.markets.length) return {
    type: "Data collection", path: "Request data → Save readings",
    steps: [["Collect readings", "Run the selected provider actions and record which ones returned data."]],
  };
  return {
    type: "Research project", path: "Plan checks → Research → Verify", team: true,
    steps: [
      ["Plan independent checks", "For specific instructions, the planner sets tests and review questions before research starts. The researcher can’t see those questions."],
      ["Research the question", "The researcher gets your instructions, market data and an evidence plan. It reports a conclusion, the strongest objection and what to check next."],
      ["Verify the answer", "A rules check tests the measurements. Independent reviewers compare the answer with your instructions and the evidence. Each gets its own assignment."],
      ["Decide what to share", "The system combines the checks and reviews into a verdict. Unsupported claims can block an alert."],
    ],
  };
}

function workflowPhase(jobs, id) {
  const job = jobs.find(j => j.kind === "scan" && j.mandate === id);
  if (!job) return "";
  if (job.phase === "reviewing" && job.agents) return "Reviewer " + job.agent + " of " + job.agents;
  return {preparing: "Preparing data", planning: "Planning checks", analyst: "Researching",
    verifier: "Checking rules", reviewing: "Reviewing", finishing: "Saving decision",
    insights: "Reviewing market signals", briefing: "Writing a briefing", prices: "Checking prices"}[job.phase] || "Running";
}

function workflowMatches(card, m, id, run) {
  return !!id && card?.card_id === id && card.mandate_id === m.id && card.mandate_revision === m.revision &&
    (!run?.snapshot_id || run.snapshot_id === card.snapshot_id);
}

// Both report surfaces lead with the recorded outcome. Keep the researcher’s
// recommendation separate because independent checks can reverse it.
function decisionSummary(parent, {card, brief}, add) {
  const row = add(parent, "div");
  row.className = "decision-summary";
  if (brief?.timing) add(row, "small", brief.timing);
  const issues = brief?.objections || card.validator_flags || [];
  if (issues.length) {
    const warning = add(row, "div");
    warning.className = "decision-issue";
    add(warning, "strong", issues[0]);
    if (issues.length > 1) {
      const more = add(warning, "details");
      add(more, "summary", "Other checks (" + (issues.length - 1) + ")");
      for (const item of issues.slice(1)) add(more, "p", item);
    }
  }
  const label = card.model_verdict && card.model_verdict !== card.verdict ?
    "Researcher proposed " + card.model_verdict.replaceAll("_", " ").toLowerCase() : "Researcher’s conclusion";
  add(row, "strong", label);
  add(row, "p", card.analyst_summary || "No summary recorded.");
  if (!issues.length && card.strongest_objection && card.strongest_objection !== "Not provided by model.")
    add(row, "p", "Objection · " + card.strongest_objection);
  for (const gap of card.alpha_metrics?.evidence_gaps || []) add(row, "p", "Evidence gap · " + gap);
  if (card.next_check) add(row, "p", "Next check · " + card.next_check);
}

function projectWorkflow() {
  const dialog = $("workflow"), body = $("workflow-body");
  let scope, current, plan, view, latest, lastResult, files, jobs = [];

  function add(parent, tag, value) {
    const node = document.createElement(tag);
    if (value) node.textContent = value;
    parent.append(node);
    return node;
  }
  function step(title, text, parent = body) {
    const row = add(parent, "div");
    row.className = "workflow-step";
    add(row, "h3", title);
    if (text) add(row, "p", text);
    return row;
  }
  function disclosure(row, label, text) {
    if (!text) return;
    const details = add(row, "details");
    add(details, "summary", label);
    add(details, "p", text);
  }
  function list(row, items) {
    if (!items?.length) return;
    const ul = add(row, "ul");
    for (const text of items) add(ul, "li", text);
  }

  function loadFiles() {
    const m = current;
    if (!m?.accepts_files || document.body.dataset.page !== "project") return;
    const pending = files = request("/api/files", {action:"list", mandate_id:m.id, revision:m.revision})
      .then(data => data.files.map(file => file.name)).catch(() => null);
    pending.then(names => {
      if (files !== pending) return;
      $("project-file-count").textContent = !names ? "View files" : !names.length ? "Add files" :
        names.length + (names.length === 1 ? " file" : " files") + (m.uses_private_files ? " · Scheduled research" : " · Stored only");
    });
  }

  function preview(m, token) {
    const instructions = step("Your instructions", m.question || "Add instructions to guide this project.");
    add(instructions, "a", "Edit instructions").href = "#/private";
    const sources = [marketNames(m), ...[...(m.settings.rss || []), ...m.settings.extras]
      .filter(id => !["tech-index","event-moves","market-insights","event-news"].includes(id))
      .map(id => feedName(id, m.settings.benchmark))].filter(Boolean);
    const inputs = step("Project inputs", sources.join(" · ") || "No feeds selected");
    add(inputs, "a", "View data feeds").href = "#/collection";
    if (m.accepts_files) {
      const info = add(inputs, "p", "Checking private files…");
      const namesList = add(inputs, "div");
      files?.then(names => {
        if (view !== token) return;
        info.textContent = !names ? "Private file list unavailable." : names.length ?
          (m.uses_private_files ? "Available for scheduled research only" : "Stored in this project. This workflow doesn’t read them.") :
          "No private files attached.";
        list(namesList, names);
      });
      add(inputs, "a", "Manage private files").href = "#/files";
    }
    const rows = plan.steps.map(item => step(...item));
    if (plan.team || plan.insights || m.settings.briefing)
      add(rows[1], "a", "View team models").href = "#/team";
    if (!plan.team && !plan.insights) return;
    const research = rows[1];
    request("/api/workflow", {id:m.id, revision:m.revision}).then(({needs, communication}) => {
      if (view !== token) return;
      if (plan.team) {
        const subjects = [...needs.stocks, ...needs.commodities];
        if (needs.benchmark) subjects.push(needs.benchmark + " benchmark");
        if (subjects.length) add(research, "small", "Detected in your instructions · " + subjects.join(" · "));
        if (needs.checks.length) {
          add(research, "small", "Suggested evidence checks");
          list(research, needs.checks);
        }
        list(research, needs.missing);
      }
      if (communication) {
        const row = rows.at(-1);
        add(row, "small", "Saved alert instructions");
        add(row, "p", communication.focus);
        disclosure(row, "What to filter out", communication.noise);
        disclosure(row, "When to notify", communication.cadence);
        disclosure(row, "How to write alerts", communication.style);
      }
    }).catch(() => {
      if (view === token) add(research, "small", "Project details unavailable. Reopen the workflow to retry.");
    });
  }

  function readable(value) {
    return value ? value.replaceAll("_", " ").toLowerCase() : "unavailable";
  }
  function recordedModel(row, runtime) {
    const name = runtime?.model_id || runtime?.model_alias;
    if (name) add(row, "small", "Model · " + name);
  }
  function decision(data, m, summary, result) {
    const {card, evidence, brief} = data;
    const trace = evidence?.card_id === card.card_id ? evidence.trace : null;
    summary.replaceChildren();
    add(summary, "strong", brief?.verdict || readable(card.verdict));
    if (result.detail) add(summary, "p", result.detail);
    decisionSummary(summary, data, add);
    add(summary, "a", "View full report").href = "#/reports/" + encodeURIComponent(card.card_id);
    const history = add(body, "details");
    history.className = "decision-history";
    add(history, "summary", "Team assignments and evidence");
    const record = (title, text) => step(title, text, history);
    if (m.question) record("Saved instructions", m.question);
    const team = card.verification, planner = team?.planner || card.verification_planner;
    if (planner?.questions?.length) {
      const row = record("Planner’s questions");
      list(row, planner.questions);
      recordedModel(row, planner.runtime);
    }
    const analyst = record("Researcher");
    recordedModel(analyst, card.runtime);
    if (trace?.private_file_count) add(analyst, "small", "Private files provided · " + trace.private_file_count);
    if (trace?.evidence_checks?.length) {
      add(analyst, "small", "Evidence checks sent with the task");
      list(analyst, trace.evidence_checks);
    }
    if (card.snapshot_id) add(analyst, "small", "Snapshot · " + card.snapshot_id);
    disclosure(analyst, "Task sent to the researcher", trace?.task);
    if (brief?.objections?.length && card.strongest_objection !== "Not provided by model.")
      disclosure(analyst, "Researcher’s objection", card.strongest_objection);
    const rules = team?.rules?.mandate || card.mandate_checks;
    if (rules?.results?.length) list(record("Independent checks"), rules.results.map(reports.mandateResult));
    for (const [i, agent] of (team?.agents || []).entries()) {
      const row = record(["Reviewer " + (i + 1), agent.focus, readable(agent.status)].filter(Boolean).join(" · "));
      list(row, agent.questions);
      add(row, "p", agent.reason);
      if (agent.evidence) add(row, "small", "Cited evidence · " + readable(agent.evidence));
      recordedModel(row, agent.runtime);
      disclosure(row, "Task sent to the reviewer", trace?.review_assignments?.[i]);
    }
  }

  async function recorded(m, token) {
    const run = runHealth[m.id], check = lastChecks[m.id];
    if (!run && !check) {
      add(body, "p", "No run recorded for these instructions. The plan shows how scheduled runs work.");
      return;
    }
    const result = activityResult(run, check);
    const summary = add(body, "div");
    summary.className = "run-summary";
    add(summary, "strong", result.label);
    if (result.detail) add(summary, "p", result.detail);
    const time = run ? run.time : check.time;
    if (time) add(summary, "small", activityTime(time));
    if (m.settings.briefing && run?.status === "Completed") {
      const link = add(summary, "a", "Read briefing in Findings");
      link.href = "#/findings";
      link.onclick = () => { findingMandate.value = m.id; $("reading-panel").open = true; };
    }
    if (run?.market_insights) {
      const stats = run.market_insights;
      add(summary, "p", stats.received + " markets" + (stats.new != null ? " · " + stats.new + " new alerts" : ""));
      const review = run.attention;
      if (review?.unavailable) step("Model review unavailable", "New alerts withheld.");
      else if (review) {
        const picks = review.alert?.map(group => group.join(" + "));
        const row = step("Signal review", picks?.length ? "Selected for alerts" : "No signals selected for alerts.");
        list(row, picks);
        if (review.watch?.length) {
          add(row, "small", "On watch");
          list(row, review.watch.map(group => group.join(" + ")));
        }
        if (review.invalid) add(row, "p", review.invalid + " invalid findings withheld.");
      }
    }
    if (result.previous || !result.report || !plan.team) return;
    try {
      const data = await request("/api/reports/" + encodeURIComponent(result.report));
      if (view !== token) return;
      if (!workflowMatches(data.card, m, result.report, run)) {
        add(summary, "p", "No matching report for this project revision.");
        return;
      }
      decision(data, m, summary, result);
    } catch {
      if (view === token) add(summary, "p", "Run details unavailable. Reopen to retry.");
    }
  }

  function show(run) {
    const token = view = {};
    latest = run;
    $("workflow-plan").setAttribute("aria-pressed", String(!run));
    $("workflow-run").setAttribute("aria-pressed", String(run));
    body.replaceChildren();
    body.scrollTop = 0;
    if (run) recorded(current, token);
    else preview(current, token);
  }

  function status(label, active = jobs) {
    jobs = active;
    if (!current) return;
    const phase = workflowPhase(jobs, current.id);
    const state = phase ? "Running · " + phase : label;
    $("workflow-status").textContent = state;
    const live = scheduleLabel(current.settings) + " · " + state;
    if ($("workflow-live").textContent !== live) $("workflow-live").textContent = live;
  }

  function refresh(m) {
    if (!m) {
      dialog.close();
      scope = current = view = files = null;
      return;
    }
    const next = JSON.stringify([m.id, m.revision]);
    const result = JSON.stringify([runHealth[m.id], lastChecks[m.id]]);
    if (scope !== next) {
      dialog.close();
      view = files = null;
      scope = next;
      $("project-file-count").textContent = "View files";
    }
    current = m;
    plan = workflowPlan(m);
    $("project-type").textContent = plan.type;
    $("workflow-path").textContent = plan.path;
    if (!files) loadFiles();
    if (dialog.open && latest && result !== lastResult) show(true);
    lastResult = result;
  }
  function page(name) {
    if (name !== "project") {
      dialog.close();
      view = files = null;
    } else if (!files) loadFiles();
  }
  $("workflow-preview").onclick = () => {
    if (!current) return;
    $("workflow-title").textContent = current.name;
    const toggle = $("mandate-toggle");
    $("workflow-toggle").disabled = toggle.disabled;
    $("workflow-toggle").textContent = toggle.textContent;
    show(false);
    dialog.showModal();
  };
  $("workflow-plan").onclick = () => show(false);
  $("workflow-run").onclick = () => show(true);
  $("workflow-toggle").onclick = () => {
    dialog.close();
    $("mandate-toggle").click();
  };
  $("workflow-close").onclick = () => dialog.close();
  dialog.onclick = e => {
    if (e.target.closest("a") || (e.target === dialog && e.clientX < dialog.getBoundingClientRect().left)) dialog.close();
  };
  dialog.onclose = () => {
    if (dialog.open) return;
    view = null;
    body.replaceChildren();
  };
  return {page, refresh, status};
}
