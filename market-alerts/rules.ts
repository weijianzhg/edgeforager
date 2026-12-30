// Shared, dependency-free market rules. Time is a UTC five-minute close index.
import sessions from "./sessions.json" with { type: "json" };
export const ruleVersion = "market-alerts-v1";
export type Market = { id: string; group: string; bars: Bar[] };
export const change = (a: number, b: number) => (b / a - 1) * 100;

export type Bar = {
  slot?: { count: number; median: number };
  t: number;
  p: number;
  volume?: number;
  spread?: number;
};
export const sourceSymbol = (m: Pick<Market, "id" | "group">) =>
  m.group === "Crypto"
    ? m.id + "-USD"
    : ["Energy", "Metals", "Agriculture"].includes(m.group)
      ? m.id + "=F"
      : m.id;

export function session(group: string, t: number) {
  if (group === "Crypto") return { state: "24/7", next: undefined };
  if (t < Date.UTC(2026, 0, 1) / 300000 || t >= Date.UTC(2029, 0, 1) / 300000)
    return { state: "Unknown", next: undefined };
  const spans =
    group === "Agriculture"
      ? sessions.CMEGlobex_Grains
      : group === "Metals" || group === "Energy"
        ? sessions.CMEGlobex_EnergyAndMetals
        : sessions.NYSE;
  let lo = 0,
    hi = spans.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (spans[mid] <= t) lo = mid + 1;
    else hi = mid;
  }
  const next = spans[lo];
  return { state: lo % 2 ? "Open" : next - spans[lo - 1] <= 12 ? "Break" : "Closed", next };
}

function hourWithBaseline(m: Series, end: number) {
  return m.bars.filter((b) => b.t >= end - 12 && b.t <= end);
}

function returns(bars: Bar[]) {
  const out = new Map<number, number>();
  bars.forEach((b, i) => {
    if (bars[i - 1]?.t === b.t - 1) out.set(b.t, change(bars[i - 1].p, b.p));
  });
  return out;
}

// Match consecutive returns by interval, never by array position or across a market close.
export function correlation(a: Bar[], b: Bar[]) {
  const other = returns(b);
  const pairs = [...returns(a)].filter(([t]) => other.has(t)).map(([t, x]) => [x, other.get(t)!]);
  const n = pairs.length;
  if (n < 10) return null;
  const mx = pairs.reduce((s, [x]) => s + x, 0) / n,
    my = pairs.reduce((s, [, y]) => s + y, 0) / n;
  let xx = 0,
    yy = 0,
    xy = 0;
  for (const [x, y] of pairs) {
    xx += (x - mx) ** 2;
    yy += (y - my) ** 2;
    xy += (x - mx) * (y - my);
  }
  if (!xx || !yy) return null;
  return { r: Math.max(-1, Math.min(1, xy / Math.sqrt(xx * yy))), n };
}

export type Signal = {
  // Present on a consolidated display card only. Newest approved window first.
  windows?: Signal[];
  demo?: boolean;
  key: string;
  t: number;
  id: string;
  pair?: string;
  attention?: {
    facts: import("./ui/attention").Fact[];
    ids: string[];
    first: number;
    rank: number;
    context: { title: string; readings: string[]; guide: string }[];
    labels: string[];
    headline?: string;
    commentary?: string;
  };
  kind: "AI alert" | "Watch" | "Joint move" | "Price" | "Volume" | "Spread" | "Correlation";
  minutes?: 5 | 15 | 60;
  transition?: "strengthening" | "breaking" | "reversal";
  move: number;
  otherMove?: number;
  otherVolume?: number;
  pairedKey?: string;
  volume?: number;
  spread?: number;
  before?: number;
  after?: number;
};
export type Review = { key: string; priority: number };
export function recent(s: Pick<Signal, "t">, now: number) {
  return s.t <= now && now - s.t <= 3;
}
export const thresholds = { move: 1, volume: 3, spread: 2.5, correlation: 0.85, shift: 0.65 };
// Allow only floating-point noise at inclusive thresholds (e.g. 100 to 101.5).
const meets = (value: number, threshold: number) => value >= threshold - 1e-12;
export const priceWindows = [5, 15, 60] as const;

export function evidenceLength(s: Signal, id: string) {
  if (s.attention || s.kind === "Correlation") return 25;
  if ((s.volume || s.spread) && (id === s.id || s.otherVolume)) return 13;
  return (s.minutes ?? 5) / 5 + 1;
}

export function correlationTransition(before: number, after: number): Signal["transition"] {
  if (!meets(Math.abs(after - before), thresholds.shift)) return;
  const wasStrong = meets(Math.abs(before), thresholds.correlation);
  const isStrong = meets(Math.abs(after), thresholds.correlation);
  if (wasStrong && isStrong && before * after < 0) return "reversal";
  if (wasStrong && !isStrong) return "breaking";
  if (!wasStrong && isStrong) return "strengthening";
}

export const related = [
  ["BTC", "ETH"],
  ["GC", "SI"],
  ["CL", "NG"],
  ["ZW", "ZC"],
  ["AAPL", "MSFT"],
  ["LLY", "PFE"],
  ["XOM", "CVX"],
  ["JPM", "BAC"],
];

function ratio(bars: Bar[], field: "volume" | "spread") {
  const last = bars.at(-1)?.[field];
  if (last === undefined || bars.length !== 13 || bars[0].t !== bars[12].t - 12) return;
  if (field === "volume" && bars.slice(0, -1).some((b) => !(b.volume && b.volume > 0))) return;
  const avg = bars.slice(0, -1).reduce((s, b) => s + (b[field] ?? NaN), 0) / 12;
  if (avg > 0 && meets(last / avg, thresholds[field])) return last / avg;
}

function priceKey(id: string, t: number, minutes: number) {
  // Preserve existing five-minute review IDs in the offline replay.
  return id + "-" + t + (minutes === 5 ? "" : "-" + minutes + "m");
}

export type Series = { id: string; bars: Bar[] };
export function detect(rows: Series[]) {
  const signals: Signal[] = [];
  for (const m of rows) {
    for (let i = 1; i < m.bars.length; i++) {
      const { t, p } = m.bars[i],
        prev = m.bars[i - 1];
      if (prev.t !== t - 1) continue;
      const recent = m.bars.slice(Math.max(0, i - 12), i + 1);
      const volume = ratio(recent, "volume"),
        spread = ratio(recent, "spread");
      for (const minutes of priceWindows) {
        const steps = minutes / 5;
        const window = recent.slice(-steps - 1);
        if (window.length !== steps + 1 || window.some((b, j) => b.t !== t - steps + j)) continue;
        const move = change(window[0].p, p);
        const key = priceKey(m.id, t, minutes);
        if (minutes === 5) {
          if (!meets(Math.abs(move), thresholds.move) && !volume && !spread) continue;
          const kind = meets(Math.abs(move), thresholds.move) ? "Price" : volume ? "Volume" : "Spread";
          signals.push({ key, t, id: m.id, kind, move, volume, spread, minutes });
        } else if (meets(Math.abs(move), thresholds.move)) {
          signals.push({ key, t, id: m.id, kind: "Price", move, minutes });
        }
      }
    }
  }
  // Pair only moves measured over the same interval. Keep independent volume
  // and correlation evidence even when the same close triggers a price rule.
  const prices = new Map(signals.filter((s) => s.kind === "Price").map((s) => [s.key, s]));
  const joined = new Set<string>();
  for (const [id, pair] of related) {
    const a = rows.find((r) => r.id === id),
      b = rows.find((r) => r.id === pair);
    if (!a?.bars.length || !b?.bars.length) continue;
    const lastShift = new Map<string, number>();
    for (const first of prices.values()) {
      if (first.id !== id) continue;
      const second = prices.get(priceKey(pair, first.t, first.minutes!));
      if (second && !second.volume && !second.spread) {
        first.kind = "Joint move";
        first.pair = pair;
        first.otherMove = second.move;
        joined.add(second.key);
      }
    }
    for (const { t } of a.bars) {
      if (t < a.bars[0].t + 24 || !b.bars.some((v) => v.t === t)) continue;
      const corr = (end: number) => correlation(hourWithBaseline(a, end), hourWithBaseline(b, end));
      const after = corr(t),
        before = corr(t - 12);
      if (after?.n !== 12 || before?.n !== 12) continue;
      const transition = correlationTransition(before.r, after.r);
      if (!transition || t - (lastShift.get(transition) ?? -Infinity) < 12) continue;
      lastShift.set(transition, t);
      signals.push({
        id,
        pair,
        key: id + "-" + pair + "-" + t,
        t,
        kind: "Correlation",
        transition,
        move: 0,
        before: before.r,
        after: after.r,
      });
    }
  }
  return signals.filter((s) => !joined.has(s.key)).sort((a, b) => b.t - a.t);
}

// Join retained keys to recomputed values only.
export function checked(signals: Signal[], reviews: Review[]) {
  return signals
    .flatMap((s) => {
      const vote = reviews.find((r) => r.key === s.key);
      return vote && Number.isInteger(vote.priority) && vote.priority > 0 && vote.priority <= 100
        ? [{ ...s, priority: vote.priority }]
        : [];
    })
    .sort((a, b) => b.priority - a.priority || b.t - a.t);
}

// Combine related volume alerts only after both have passed independent checks.
// The combined card claims co-occurrence, never causality.
export function combineVolumes(approved: ReturnType<typeof checked>) {
  const consumed = new Set<string>();
  const result: typeof approved = [];
  for (const signal of approved) {
    if (consumed.has(signal.key)) continue;
    const pair = related.find((ids) => ids.includes(signal.id))?.find((id) => id !== signal.id);
    const match =
      signal.kind === "Volume" && pair && !signal.spread
        ? approved.find((r) => r.t === signal.t && r.id === pair && r.kind === "Volume" && !r.spread)
        : undefined;
    if (!match) {
      result.push(signal);
      continue;
    }
    consumed.add(match.key);
    result.push({ ...signal, pair: match.id, otherVolume: match.volume, pairedKey: match.key });
  }
  return result;
}

type Approved = ReturnType<typeof checked>[number];
type WindowGroup = {
  windows: Approved[];
  markets: Map<string, { direction: number; end: number }>;
};

const byClose = (a: Approved, b: Approved) =>
  a.t - b.t || (a.minutes ?? 5) - (b.minutes ?? 5) || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0);

// Earliest qualifying close owns the card. A later, longer window can also
// bridge two previously separate groups. Track overlap per market so a long
// move in one leg cannot extend a closed or inactive leg indefinitely.
function consolidateWindows(approved: Approved[]) {
  const priceGroups: WindowGroup[] = [];
  const volumeGroups: WindowGroup[] = [];
  const alerts: Approved[] = [];
  for (const s of [...approved].sort(byClose)) {
    const volume = s.kind === "Volume" && !s.spread;
    if (!volume && s.kind !== "Price" && s.kind !== "Joint move") {
      alerts.push(s);
      continue;
    }
    // A volume window is the preceding 12 bars, excluding the spike.
    // Its grouping is independent of the direction of the price return.
    const groups = volume ? volumeGroups : priceGroups;
    const start = s.t - (volume ? 12 : (s.minutes ?? 5) / 5);
    const legs = new Map([[s.id, volume ? 0 : Math.sign(s.move)]]);
    if (s.pair) legs.set(s.pair, volume ? 0 : Math.sign(s.otherMove!));
    const group: WindowGroup = { windows: [], markets: new Map() };
    for (const [id, direction] of legs) group.markets.set(id, { direction, end: s.t });

    for (let i = groups.length - 1; i >= 0; i--) {
      const prior = groups[i];
      // Groups are ordered by last close. Touching windows share no return.
      if (prior.windows.at(-1)!.t <= start) break;
      const overlaps = [...legs.keys()].some((id) => (prior.markets.get(id)?.end ?? -Infinity) > start);
      if (!overlaps) continue;
      const conflicts = [...prior.markets].some(([id, leg]) => {
        const known = group.markets.get(id);
        return known && known.direction !== leg.direction;
      });
      if (conflicts) continue;
      for (const [id, leg] of prior.markets) {
        if ((group.markets.get(id)?.end ?? -Infinity) < leg.end) group.markets.set(id, leg);
      }
      group.windows.push(...prior.windows);
      groups.splice(i, 1);
    }
    group.windows.push(s);
    groups.push(group);
  }
  for (const { windows } of [...priceGroups, ...volumeGroups]) {
    if (windows.length === 1) {
      alerts.push(windows[0]);
      continue;
    }
    windows.sort(byClose).reverse();
    alerts.push({
      ...windows[0],
      key: windows.at(-1)!.key,
      priority: Math.max(...windows.map((w) => w.priority)),
      windows,
    });
  }
  return alerts.sort((a, b) => b.priority - a.priority || b.t - a.t);
}

export function liveAlerts(approved: Approved[]) {
  return consolidateWindows(combineVolumes(approved));
}

export function newAlert(alerts: Approved[], previous: Set<string>, now: number) {
  return alerts.find(
    (s) =>
      recent(s, now) &&
      !(s.windows ?? [s]).some((w) => previous.has(w.key) || (w.pairedKey && previous.has(w.pairedKey))),
  );
}

export function largestMove(windows: Signal[]) {
  const magnitude = (s: Signal) =>
    s.kind === "Volume"
      ? Math.max(s.volume!, s.otherVolume ?? 0)
      : Math.max(Math.abs(s.move), Math.abs(s.otherMove ?? 0));
  return windows.reduce((best, s) => (magnitude(s) > magnitude(best) ? s : best));
}

// Recompute from the underlying closes, without trusting a candidate's
// reported percentages, ratios or correlations. Never let text alter a pass.
function pearson(prices: Bar[], other: Bar[], offset: number) {
  const returns = (xs: Bar[]) =>
    xs.slice(offset + 1, offset + 13).map(({ p }, i) => (p - xs[offset + i].p) / xs[offset + i].p);
  const x = returns(prices),
    y = returns(other);
  const sum = (ns: number[]) => ns.reduce((a, b) => a + b, 0);
  const center = (ns: number[]) => {
    const mean = sum(ns) / ns.length;
    return ns.map((v) => v - mean);
  };
  const a = center(x),
    b = center(y);
  const dot = (u: number[], v: number[]) => sum(u.map((n, i) => n * v[i]));
  return dot(a, b) / Math.sqrt(dot(a, a) * dot(b, b));
}

export function verify(s: Signal, rows: Series[]) {
  const near = (v: number | undefined, actual: number) =>
    Number.isFinite(v) && v !== undefined && Number.isFinite(actual) && Math.abs(v - actual) <= 1e-8;
  const read = (id: string) => {
    const n = evidenceLength(s, id);
    const bars = rows.find((r) => r.id === id)?.bars.filter((b) => b.t <= s.t && b.t > s.t - n);
    return bars?.length === n &&
      bars.every((b, i) => b.t === s.t - n + 1 + i && Number.isFinite(b.p) && b.p > 0)
      ? bars
      : null;
  };
  if (
    !Number.isSafeInteger(s.t) ||
    !Number.isFinite(s.move) ||
    s.windows ||
    s.pairedKey ||
    s.otherVolume !== undefined ||
    (s.kind !== "Joint move" && s.otherMove !== undefined)
  )
    return false;
  const a = read(s.id),
    b = s.pair ? read(s.pair) : null;
  if (!a || (s.pair && (!b || !related.some(([x, y]) => x === s.id && y === s.pair)))) return false;
  if (s.kind === "Correlation") {
    if (!b || s.volume !== undefined || s.spread !== undefined || s.move !== 0 || s.minutes !== undefined)
      return false;
    const before = pearson(a, b, 0),
      after = pearson(a, b, 12);
    return (
      near(s.before, before) &&
      near(s.after, after) &&
      !!s.transition &&
      correlationTransition(before, after) === s.transition
    );
  }
  if (
    s.before !== undefined ||
    s.after !== undefined ||
    s.transition !== undefined ||
    !["Price", "Joint move", "Volume", "Spread"].includes(s.kind)
  )
    return false;
  if (!s.minutes || !priceWindows.includes(s.minutes)) return false;
  const pct = (bars: Bar[]) => {
    const start = bars.at(-1 - s.minutes! / 5)!.p;
    return ((bars.at(-1)!.p - start) * 100) / start;
  };
  if (!near(s.move, pct(a))) return false;
  if (s.kind === "Joint move") {
    if (!b || !near(s.otherMove, pct(b)) || !meets(Math.abs(pct(b)), thresholds.move)) return false;
  } else if (s.pair) return false;
  if ((s.kind === "Volume" && !s.volume) || (s.kind === "Spread" && (!s.spread || s.volume !== undefined)))
    return false;
  for (const field of ["volume", "spread"] as const) {
    if (s[field] === undefined) continue;
    const baseline = a.slice(0, -1).map((v) => v[field]!);
    if (baseline.length !== 12 || baseline.some((v) => !Number.isFinite(v) || v <= 0)) return false;
    if (!Number.isFinite(a[12][field])) return false;
    const multiple = (a[12][field]! * 12) / baseline.reduce((sum, v) => sum + v, 0);
    if (!near(s[field], multiple) || !meets(multiple, thresholds[field])) return false;
  }
  return s.kind === "Volume" || s.kind === "Spread"
    ? !meets(Math.abs(pct(a)), thresholds.move)
    : meets(Math.abs(pct(a)), thresholds.move);
}

export const standaloneMove = 1.5;

// Priority is a relative ordering, never a probability. Use the strongest
// threshold multiple and double the weight of a corroborated price move.
export function evaluate(rows: Series[], end?: number) {
  const candidates = detect(rows);
  const verified = candidates.filter((s) => verify(s, rows));
  // Surface a confirmed five-minute spike in the evidence for a longer
  // price window ending at that close, even if it also has its own history.
  const enriched = verified.map((s) => {
    if (s.kind !== "Price" || s.minutes === 5) return s;
    const confirmation = verified.find(
      (v) => v.id === s.id && v.t === s.t && v.minutes === 5 && (v.volume || v.spread),
    );
    return confirmation ? { ...s, volume: confirmation.volume, spread: confirmation.spread } : s;
  });
  const reviews: Review[] = [];
  for (const s of enriched) {
    const price = s.kind === "Price" || s.kind === "Joint move";
    const corroborated = price && !!(s.pair || s.volume || s.spread);
    if (price && !corroborated && !meets(Math.abs(s.move), standaloneMove)) continue;
    const strength = Math.max(
      price ? Math.max(Math.abs(s.move), Math.abs(s.otherMove ?? 0)) / thresholds.move : 0,
      (s.volume ?? 0) / thresholds.volume,
      (s.spread ?? 0) / thresholds.spread,
      s.kind === "Correlation" ? Math.abs(s.after! - s.before!) / thresholds.shift : 0,
    );
    reviews.push({ key: s.key, priority: Math.min(100, Math.round(strength * (corroborated ? 20 : 10))) });
  }
  const alerts = liveAlerts(checked(enriched, reviews));
  if (end !== undefined)
    alerts.sort(
      (a, b) =>
        Number(recent(b, end)) - Number(recent(a, end)) ||
        Math.floor((end - a.t) / 12) - Math.floor((end - b.t) / 12) ||
        b.priority - a.priority ||
        b.t - a.t,
    );
  return { candidates, verified, reviews, alerts };
}
