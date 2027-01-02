"use strict";

// Studies run one contributor at a time. Only a posted board advances the
// counter. The independent reviewer gets a separate turn after all rounds.
function studyRows(job) {
  const { agents, rounds, completed, phase } = job || {};
  const total = agents * rounds;
  // A lock indicates live work even if a legacy or inconsistent record
  // cannot tell us which turn it is. Never infer a finished study from it.
  const validPhase = (phase === "preparing" && completed === 0) ||
    (phase === "turn" && completed < total) ||
    (["review", "saving"].includes(phase) && completed === total);
  if (!Number.isInteger(agents) || agents < 1 || agents > 6 ||
      !Number.isInteger(rounds) || rounds < 1 || rounds > 3 ||
      !Number.isInteger(completed) || completed < 0 || !validPhase)
    return { rows: [{ name: "Study", group: "scan", state: "Working" }] };

  const round = Math.min(rounds, 1 + Math.floor(completed / agents));
  const done = completed - (round - 1) * agents;
  const rows = [];
  if (phase === "preparing") rows.push({ name: "Study setup", group: "scan", state: "Working" });
  for (let i = 0; i < agents; i++) {
    const state = i < done ? "Done" : phase === "turn" && i === done ? "Working" : "Waiting";
    const name = "Agent " + (i + 1);
    if (state === "Working" && job.helper) {
      rows.push({ name, state: "Waiting" });
      rows.push({ name: "Helper " + job.helper, detail: "For " + name, state: "Working" });
    } else rows.push({ name, state });
  }
  if (phase === "saving") rows.push({ name: "Saving report", group: "scan", state: "Working" });
  else rows.push({ name: "Reviewer", group: "verify", state: phase === "review" ? "Working" : "Waiting" });
  return { rows, progress: "Round " + round + " of " + rounds + " · " + done + " of " + agents + " done" };
}

function swarmGroups(activity, roster) {
  const jobs = activity.jobs || [];
  const groups = {
    collect: { rows: [], idle: "Fetches public quotes, news and order books." },
    study: { rows: [], idle: "The analyst and research team investigate saved evidence." },
    verify: { rows: [], idle: "The team combines rule checks with OpenClaw reviews of the answer and evidence." },
    scan: { rows: [] },
  };
  let scans = 0;
  const feeds = {
    stocks: "Stock quotes", commodities: "Commodities", crypto: "Base quotes",
    "prediction-markets": "Prediction markets", all: "Multiple markets",
    depth: "Order books", burst: "Base follow-up",
  };
  const phases = {
    preparing: ["scan", "Scan setup"], prices: ["scan", "Price monitor"],
    insights: ["scan", "Market Insights"], briefing: ["scan", "Briefing"],
    planning: ["verify", "Verification planner"], analyst: ["study", "Analyst"],
    verifier: ["verify", "Rules worker"], reviewing: ["verify", "Verification agent"],
    finishing: ["scan", "Final checks"],
  };
  for (const job of jobs) {
    if (job.kind === "collect")
      groups.collect.rows.push({ name: feeds[job.task] || "Public data", state: "Working" });
    if (job.kind !== "scan") continue;
    scans++;
    const [key, role] = phases[job.phase] || ["scan", "Market scan"];
    const detail = roster.find(m => m.id === job.mandate)?.name;
    if (job.phase === "reviewing" && Number.isInteger(job.agents) && job.agents <= 3 &&
        Number.isInteger(job.agent) && job.agent >= 1 && job.agent <= job.agents) {
      groups.verify.rows.push({name: "Rules worker", detail, state: "Done"});
      for (let i = 1; i <= job.agents; i++) groups.verify.rows.push({
        name: "Verification agent " + i + (i === job.agent ? " of " + job.agents : ""), detail,
        state: i < job.agent ? "Done" : i === job.agent ? "Working" : "Waiting",
      });
    } else groups[key].rows.push({
      name: job.phase === "analyst" && job.helper ? "Analyst helper " + job.helper : role,
      state: "Working", detail,
    });
  }
  // Count a marker once even as a single scan moves between workspaces.
  while (groups.collect.rows.length < (activity.collectors ?? Number(activity.collecting)))
    groups.collect.rows.push({ name: "Public data", state: "Working" });
  for (; scans < activity.scans; scans++) groups.scan.rows.push({ name: "Market scan", state: "Working" });
  if (activity.research.validating) groups.verify.rows.push({ name: "Historical test", state: "Working" });
  if (activity.study) {
    const study = studyRows(jobs.find(j => j.kind === "study"));
    groups.study.progress = study.progress;
    for (const row of study.rows) groups[row.group || "study"].rows.push(row);
  }
  return groups;
}

function agentMap(root) {
  const feed = root.querySelector("#swarm-feed");
  const canvas = root.querySelector(".swarm-canvas");
  const counter = root.querySelector("#swarm-count");
  const host = root.querySelector("#swarm-host");
  const filters = root.querySelectorAll("button");
  let workingOnly = false, groups, previous;
  filters.forEach((button, index) => {
    button.onclick = () => {
      workingOnly = index === 1;
      filters.forEach(b => b.setAttribute("aria-pressed", String(b === button)));
      if (groups) draw();
    };
  });

  function add(parent, text, cls) {
    const el = document.createElement("span");
    el.className = cls;
    el.textContent = text;
    parent.append(el);
    return el;
  }

  function draw() {
    const { scan, ...teams } = groups;
    // Host work belongs to the desk even when no OpenShell is active.
    host.replaceChildren();
    host.hidden = !scan.rows.length;
    for (const row of scan.rows)
      add(host, "Host · " + row.name + (row.detail ? " · " + row.detail : ""), "swarm-detail");
    let total = scan.rows.length;
    const visible = [];
    for (const [key, group] of Object.entries(teams)) {
      const branch = root.querySelector("#swarm-" + key);
      const active = group.rows.filter(r => r.state === "Working");
      const count = active.length;
      total += count;
      branch.hidden = workingOnly && !count;
      if (!branch.hidden) visible.push(branch);
      // Keep manual disclosure choices and keyboard focus through refreshes.
      const busy = count > 0;
      if (busy !== branch.classList.contains("busy")) branch.open = busy;
      branch.classList.toggle("busy", busy);
      branch.classList.remove("first", "last");
      const state = branch.querySelector(".swarm-state");
      state.textContent = count ? count + " working" : "Idle";
      if (count === 1) add(state, " · " + active[0].name, "swarm-current");
      const list = branch.querySelector(".swarm-rows");
      list.replaceChildren();
      if (group.idle && !count) add(list, group.idle, "swarm-note");
      if (group.progress) add(list, group.progress, "swarm-note");
      for (const row of workingOnly ? active : group.rows) {
        const line = add(list, "", "swarm-row");
        const label = add(line, row.name, "swarm-label");
        if (row.detail) add(label, row.detail, "swarm-detail");
        add(line, row.state, "swarm-badge " + row.state.toLowerCase());
      }
    }
    visible[0]?.classList.add("first");
    visible.at(-1)?.classList.add("last");
    counter.textContent = total ? total + (total === 1 ? " task running" : " tasks running") : "No active tasks";
    canvas.classList.toggle("empty", !visible.length);
  }

  return (next) => {
    const key = JSON.stringify(next);
    if (key === previous) return;
    previous = key;
    groups = next;
    canvas.hidden = !groups;
    feed.textContent = groups ? "Live" : "Reconnecting";
    for (const button of filters) button.disabled = !groups;
    feed.classList.toggle("live", !!groups);
    if (groups) draw();
  };
}
