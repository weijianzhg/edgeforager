// Project every completed reading at a cutoff, including observations that
// never crossed a detector threshold. The mandate owns the attention policy.
import { correlation, related, session, change } from "./rules.ts";
import { assess, prompt, resolveReview } from "../attention/review.mjs";
import { clock, liveRows } from "./ui/monitor.ts";

const round = (n) => Math.round(n * 1000) / 1000;
const iso = (t) => new Date(t * 300000).toISOString().slice(0, 16) + "Z";
export function observations(scan, end = scan.end) {
  const rows = Object.create(null);
  const series = new Map();
  for (const m of liveRows({ ...scan, end })) {
    const bar = m.bars.at(-1);
    if (!bar || bar.t !== end) continue;
    const tail = m.bars.slice(-25);
    series.set(m.id, tail);
    const fields = { group: m.group, price: bar.p };
    for (const k of [1, 3, 12]) {
      const start = tail.at(-1 - k);
      if (start?.t === end - k) fields["p" + k * 5] = round(change(start.p, bar.p));
    }
    if (bar.volume != null && m.group !== "Crypto") {
      fields.vol = bar.volume;
      if (tail.at(-13)?.t === end - 12) {
        const prev = tail.slice(-13, -1).map((b) => b.volume);
        if (prev.every((x) => x > 0)) fields.hour = round((bar.volume * 12) / prev.reduce((a, b) => a + b));
      }
      if (bar.slot?.median > 0 && bar.slot.count > 0) {
        fields.slot = round(bar.volume / bar.slot.median);
        fields.days = bar.slot.count;
      }
    }
    if (bar.spread != null) fields.spread = bar.spread;
    const state = session(m.group, end);
    if (session(m.group, end - 2).state !== session(m.group, end - 1).state) fields.firstBar = true;
    if (state.next) fields.toBoundary = (state.next - end) * 5;
    fields.session = state.state;
    rows[m.id] = fields;
  }
  for (const [id, peer] of related) {
    const a = series.get(id),
      b = series.get(peer);
    if (a?.[0]?.t !== end - 24 || b?.[0]?.t !== end - 24) continue;
    const before = correlation(a.slice(0, 13), b.slice(0, 13)),
      after = correlation(a.slice(12), b.slice(12));
    if (before?.n === 12 && after?.n === 12) rows[id]["corr_" + peer] = [round(before.r), round(after.r)];
  }
  return {
    utc: iso(end),
    legend:
      "Completed 5min bars. p5/p15/p60: signed % changes. vol: count. hour: volume multiple of previous 12-bar mean. slot: volume multiple of same UTC slot median across previous sessions (days = sample count). session: state after bar; toBoundary: minutes until next session boundary. corr_peer: consecutive hourly return correlations [before,after].",
    rows,
  };
}

export function factText({ subject, field, value }) {
  const label = {
    p5: "5m",
    p15: "15m",
    p60: "60m",
    hour: "vs prior hour",
    slot: "vs usual",
    vol: "volume",
    days: "prior sessions",
    firstBar: "session open",
    toBoundary: "to boundary",
    session: "session",
    price: "price",
    group: "sector",
    spread: "spread",
  };
  const peer = field.startsWith("corr_") && field.slice(5);
  return [
    subject + " " + (peer ? "/ " + peer : (label[field] ?? field)),
    peer
      ? value.join(" → ")
      : ["p5", "p15", "p60"].includes(field)
        ? (value > 0 ? "+" : "") + value + "%"
        : field === "hour" || field === "slot"
          ? value + "×"
          : field === "toBoundary"
            ? value + "m"
            : String(value),
  ];
}

export function subjects(item) {
  return [
    ...new Set(
      item.flatMap((f) => (f.field.startsWith("corr_") ? [f.subject, f.field.slice(5)] : [f.subject])),
    ),
  ].sort();
}

export function topic(item) {
  return subjects(item).join(" / ");
}

// Merge repeated calls about the same instruments on successive closes.
// Keep the latest facts and retain the time the interruption first appeared.
export function episodes(scans) {
  const groups = new Map();
  const active = new Map();
  for (const scan of scans) {
    for (const [rank, facts] of scan.alert.entries()) {
      const id = topic(facts);
      const last = active.get(id);
      const first = last && last.t >= scan.t - 1 ? last.first : scan.t;
      const key = id + "@" + first;
      const item = { key, t: scan.t, first, rank, facts };
      if (last?.t === scan.t) continue;
      active.set(id, item);
      groups.set(key, item);
    }
  }
  return [...groups.values()].sort((a, b) => b.t - a.t || a.rank - b.rank);
}

function freshCloses(before, scan) {
  const previous = new Map((before?.rows ?? []).map((r) => [r.id, r.bars.at(-1)?.t]));
  const changed = new Map();
  // Delayed feeds can close at different times. No future rows may help a
  // decision about a delayed close. Compare each new close with aligned peers.
  for (const r of liveRows(scan)) {
    const t = r.bars.at(-1)?.t;
    if (t === undefined || t < scan.end - 3 || (previous.get(r.id) ?? -Infinity) >= t) continue;
    if (!changed.has(t)) changed.set(t, new Set());
    changed.get(t).add(r.id);
  }
  return { previous, changed };
}

export function prepareMarket({ before, scan }) {
  const { changed } = freshCloses(before, scan);
  const pending = [...changed.keys()].map((t) => ({ t, evidence: observations(scan, t) }));
  return { prompt, pending };
}

export function applyMarket({ before, scan, history = [], responses = {} }) {
  const { previous, changed } = freshCloses(before, scan);
  const prior = history.filter((h) => h.t > scan.end - 288 && h.t <= scan.end);
  const oldKeys = new Set(episodes(prior).map((a) => a.key));
  const saved = new Map(prior.map((h) => [h.t, h]));
  const fresh = new Set();
  for (const [t, ids] of changed) {
    const draft = responses[String(t)];
    if (!draft) throw Error("Missing review response");
    const review = resolveReview(observations(scan, t), draft);
    const old = saved.get(t);
    for (const list of ["alert", "watch"]) {
      const updated = review[list].filter((item) => subjects(item).some((id) => ids.has(id)));
      const unchanged = (old?.[list] ?? []).filter((item) => !subjects(item).some((id) => ids.has(id)));
      review[list] = [...updated, ...unchanged];
    }
    for (const item of review.alert) {
      if (subjects(item).some((id) => ids.has(id)) && subjects(item).every((id) => previous.get(id) <= t))
        fresh.add(topic(item) + "@" + t);
    }
    saved.set(t, { t, ...review });
  }
  const scans = [...saved.values()].sort((a, b) => a.t - b.t);
  const groups = episodes(scans);
  const items = groups
    .filter((g) => fresh.has(g.key) && !oldKeys.has(g.key))
    .map((g) => ({
      key: g.key,
      t: g.t,
      line: clock(g.t) + " UTC · " + g.facts.map((f) => factText(f).join(" ")).join(" · "),
    }));
  return { scans, total: groups.length, items };
}

export async function reviewMarket({ mandate, before, scan, history = [] }, ask) {
  const { pending } = prepareMarket({ before, scan });
  const responses = {};
  for (const { t, evidence } of pending) {
    const r = await assess(mandate, evidence, ask);
    responses[String(t)] = {
      alert: r.alert.map((g) => g.map((f) => f.subject + "." + f.field)),
      watch: r.watch.map((g) => g.map((f) => f.subject + "." + f.field)),
    };
  }
  return applyMarket({ before, scan, history, responses });
}
