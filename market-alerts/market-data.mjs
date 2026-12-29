import { evidenceLength, session, sourceSymbol } from "./rules.ts";

export const step = 300000;

// Yahoo timestamps name the start of a bar. Wait for the provider's last trade
// to reach its end as well as the wall clock. Keep close times in the dashboard.
export function completedBars(m, data, end, history = false) {
  if (data.symbol !== sourceSymbol(m) || !Number.isInteger(data.market_time))
    throw Error("Missing or mismatched symbol or provider time");
  const cutoff = Math.min(end, Math.floor(data.market_time / 300));
  const bars = [];
  const counts = new Map();
  for (const [time, p] of Object.entries(data.prices)) {
    const t = Date.parse(time) / step + 1;
    const size = data.volumes?.[time];
    const volume = m.group !== "Crypto" && Number.isSafeInteger(size) && size >= 0 ? size : undefined;
    if (history && volume !== undefined && Number.isFinite(p) && p > 0) counts.set(t, volume);
    if (!Number.isInteger(t) || t <= end - 288 || t > cutoff || !Number.isFinite(p) || p <= 0) continue;
    if (!["Open", "24/7"].includes(session(m.group, t - 1).state)) continue;
    // Yahoo crypto volume has many zeroes and large aggregated changes. Do
    // not mix those figures with per-interval exchange contract/share counts.
    bars.push({ t, p, volume });
  }
  if (counts.size)
    for (const bar of bars) {
      const prior = [];
      for (let day = 1; day <= 30 && prior.length < 20; day++) {
        const value = counts.get(bar.t - 288 * day);
        if (value !== undefined) prior.push(value);
      }
      const n = prior.length;
      prior.sort((a, b) => a - b);
      if (n) bar.slot = { median: (prior[(n - 1) >> 1] + prior[n >> 1]) / 2, count: n };
    }
  return bars.sort((a, b) => a.t - b.t);
}

export function evidenceFor(s, rows) {
  const ids = s.pair ? [s.id, s.pair] : [s.id];
  return ids.map((id) => {
    const count = evidenceLength(s, id);
    const bars = rows
      .find((m) => m.id === id)
      .bars.filter((b) => b.t <= s.t)
      .slice(-count);
    if (bars.length !== count || bars.some((b, i) => b.t !== s.t - count + 1 + i))
      throw Error("Incomplete evidence");
    return {
      id,
      firstUTC: new Date(bars[0].t * step).toISOString(),
      lastUTC: new Date(s.t * step).toISOString(),
      prices: bars.map((b) => b.p),
      volumes: s.volume && id === s.id ? bars.map((b) => b.volume) : undefined,
      spreads: s.spread && id === s.id ? bars.map((b) => b.spread) : undefined,
    };
  });
}

export function market(symbol) {
  if (/^[A-Z0-9]+-USD$/.test(symbol)) return { id: symbol.slice(0, -4), group: "Crypto" };
  if (/^(GC|SI|CL|NG|ZC|ZW|ZS)=F$/.test(symbol)) {
    const id = symbol.slice(0, -2);
    return {
      id,
      group: id.startsWith("Z") ? "Agriculture" : ["GC", "SI"].includes(id) ? "Metals" : "Energy",
    };
  }
  if (/^[A-Z][A-Z0-9-]{0,9}$/.test(symbol)) return { id: symbol, group: "Stocks" };
  throw Error("Unsupported instrument or calendar: " + symbol);
}

export function validate(rows, markets, end) {
  const seen = new Set();
  for (const { id, bars } of rows) {
    const m = markets.find((v) => v.id === id);
    if (!m || seen.has(id) || !Array.isArray(bars)) throw Error("Invalid or duplicate market");
    seen.add(id);
    let last = end - 288;
    for (const { t, p, volume, spread, slot } of bars) {
      if (
        !Number.isSafeInteger(t) ||
        t <= last ||
        t > end ||
        !Number.isFinite(p) ||
        p <= 0 ||
        !["Open", "24/7"].includes(session(m.group, t - 1).state) ||
        (volume !== undefined && (m.group === "Crypto" || !Number.isSafeInteger(volume) || volume < 0)) ||
        (slot !== undefined &&
          (m.group === "Crypto" ||
            !Number.isInteger(slot?.count) ||
            slot.count < 1 ||
            slot.count > 20 ||
            !Number.isFinite(slot.median) ||
            slot.median < 0)) ||
        (spread !== undefined && (!Number.isFinite(spread) || spread <= 0))
      )
        throw Error("Invalid or out-of-session bar for " + id);
      last = t;
    }
  }
}
