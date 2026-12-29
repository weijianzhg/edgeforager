// Read-only replay. Compare findings before notification cooldown or routing.
import { readFile } from "node:fs/promises";
import { parseArgs } from "node:util";
import starter from "../mandates/market-insights.json" with { type: "json" };
import { previewTemplate } from "./cli.mjs";
import { localReviewer, references, review } from "../attention/review.mjs";
import { market, step, validate } from "./market-data.mjs";
import { episodes, observations, subjects } from "./review.mjs";
import { evaluate, ruleVersion } from "./rules.ts";
import { liveRows } from "./ui/monitor.ts";

export function compare(scan, decisions) {
  const rules = evaluate(liveRows(scan), scan.end).alerts;
  const scans = decisions
    .map(({ end, alert, watch }) => {
      const facts = references(observations(scan, end).rows);
      const expand = (list) =>
        list.map((item) =>
          item.map((key) => {
            if (!facts.has(key)) throw Error("Unknown citation");
            return facts.get(key);
          }),
        );
      return { t: end, alert: expand(alert), watch: expand(watch) };
    })
    .sort((a, b) => a.t - b.t);
  if (scans.length !== 288 || scans.some((r, i) => r.t !== scan.end - 287 + i))
    throw Error("Incomplete replay");
  const ai = episodes(scans);
  const watch = episodes(scans.map((s) => ({ ...s, alert: s.watch })));
  // Any shared instrument at the same close counts as overlap, even if
  // the reasons or other members of the group differ. This is many-to-many.
  const byClose = new Map();
  for (const g of ai)
    for (let t = g.first; t <= g.t; t++)
      for (const id of subjects(g.facts)) {
        const key = id + "@" + t;
        if (!byClose.has(key)) byClose.set(key, []);
        byClose.get(key).push(g.key);
      }
  const shared = new Set(),
    matched = new Set();
  for (const r of rules)
    for (const w of r.windows ?? [r])
      for (const id of [w.id, w.pair]) {
        for (const key of byClose.get(id + "@" + w.t) ?? []) {
          shared.add(r.key);
          matched.add(key);
        }
      }
  // Also use one consolidation method on both sides. The default rules
  // can connect nonconsecutive volume spikes as much as an hour apart.
  const windows = rules.flatMap((r) => r.windows ?? [r]);
  const normalized = scans.map(({ t }) => ({
    t,
    alert: windows
      .filter((w) => w.t === t)
      .map((w) => [w.id, w.pair].filter(Boolean).map((subject) => ({ subject, field: "rule" }))),
  }));
  const count = (fn) => decisions.reduce((n, d) => n + fn(d), 0);
  const summary = {
    scans: scans.length,
    ruleCards: rules.length,
    ruleCardsWithAiGrouping: episodes(normalized).length,
    ruleCloses: normalized.filter((r) => r.alert.length).length,
    aiCloses: scans.filter((r) => r.alert.length).length,
    ruleCardsMatched: shared.size,
    aiAlerts: ai.length,
    aiMatched: matched.size,
    watchGroups: watch.length,
    confirmed: count((d) => d.alert.length),
    vetoed: count((d) => d.rejected.length),
    invalidGroups: count((d) => d.invalid ?? 0),
  };
  return { summary, rules, ai, watch, shared, matched, scans };
}

if (import.meta.main) {
  const string = { type: "string" };
  const { values: o } = parseArgs({
    options: { replay: string, mandate: string, model: string, url: string },
  });
  if (!o.replay) throw Error("Provide --replay SNAPSHOT and --model NAME");
  const scan = JSON.parse(await readFile(o.replay, "utf8"));
  if (
    scan.version !== ruleVersion ||
    !Number.isSafeInteger(scan.end) ||
    scan.end > Math.floor(Date.now() / step) ||
    scan.intervalSeconds !== 300
  )
    throw Error("Choose a five-minute quotes snapshot");
  const markets = scan.universe.map(market);
  if (!markets.length || new Set(markets.map((m) => m.id)).size !== markets.length)
    throw Error("Choose distinct symbols");
  validate(scan.rows, markets, scan.end);
  const m = o.mandate === undefined ? starter : await previewTemplate(o.mandate);
  const mandate = [m.question, m.method, m.invalidation].join("\n\n");
  const ask = localReviewer(
    o.model ?? process.env.EDGEFORAGER_REVIEW_MODEL,
    o.url ?? process.env.EDGEFORAGER_REVIEW_URL,
  );
  const decisions = [];
  for (let end = scan.end - 287; end <= scan.end; end++) {
    const evidence = observations(scan, end);
    decisions.push({ end, utc: evidence.utc, ...(await review(mandate, evidence, ask)) });
  }
  console.log(JSON.stringify({ summary: compare(scan, decisions).summary, decisions }, null, 2));
}
