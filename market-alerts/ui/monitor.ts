import { largestMove, session, sourceSymbol, thresholds, type Bar, type Signal } from "../rules.ts";
export * from "../rules.ts";
export const markets = [
  ["Crypto", "BTC", "Bitcoin", 94520, "₿", "#ff9d27"],
  ["Crypto", "ETH", "Ethereum", 3280, "♦", "#8398ff"],
  ["Crypto", "SOL", "Solana", 187, "≋", "#b58aff"],
  ["Metals", "GC", "Gold", 2655, "Au", "#f4c25e"],
  ["Metals", "SI", "Silver", 31.2, "Ag", "#c6d0e5"],
  ["Energy", "CL", "WTI crude", 73.2, "CL", "#86b6ff"],
  ["Energy", "NG", "Natural gas", 3.6, "NG", "#68d4ff"],
  ["Agriculture", "ZW", "Wheat", 547, "W", "#eaba79"],
  ["Agriculture", "ZC", "Corn", 449, "C", "#fbdb6e"],
  ["Agriculture", "ZS", "Soybeans", 980, "S", "#a7d782"],
  ["Technology", "NVDA", "NVIDIA", 136, "N", "#a5d95b"],
  ["Technology", "AAPL", "Apple", 241, "A", "#ccd6f2"],
  ["Technology", "MSFT", "Microsoft", 435, "M", "#759ff5"],
  ["Pharma", "LLY", "Eli Lilly", 798, "L", "#ff8899"],
  ["Pharma", "JNJ", "Johnson & Johnson", 146, "J", "#ff9f76"],
  ["Pharma", "PFE", "Pfizer", 26, "P", "#8795ff"],
  ["Energy stocks", "XOM", "Exxon Mobil", 110, "X", "#ff888d"],
  ["Energy stocks", "CVX", "Chevron", 158, "C", "#76bdff"],
  ["Energy stocks", "COP", "ConocoPhillips", 104, "C", "#ffaf86"],
  ["Finance", "JPM", "JPMorgan Chase", 245, "J", "#8ab5ff"],
  ["Finance", "BAC", "Bank of America", 47, "B", "#ff8699"],
  ["Finance", "GS", "Goldman Sachs", 557, "G", "#86ceff"],
].map(([group, id, name, price, mark, color]) => ({
  group: String(group),
  id: String(id),
  name: String(name),
  price: Number(price),
  mark: String(mark),
  color: String(color),
}));

export const clock = (t: number) => new Date(t * 300000).toISOString().slice(11, 16);
export const start = Date.parse("2026-12-29T20:40:00Z") / 300000;
export const format = (p: number) =>
  p.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
export const signed = (n: number) => (n > 0 ? "+" : "") + n.toFixed(2);
function noise(t: number, index: number) {
  const x = Math.sin(t * 24.7 + index * 345.71) * 8352;
  return 2 * (x - Math.floor(x)) - 1;
}

export type Market = (typeof markets)[number] & { bars: Bar[] };
export const lastStep = start + 12;
export function sample(end: number): Market[] {
  return markets.map((market, i) => {
    let p = market.price;
    const bars: Bar[] = [];
    // Anchor the path once. Advancing the clock must never rewrite earlier quotes.
    for (let t = start - 287; t <= end; t++) {
      if (!["Open", "24/7"].includes(session(market.group, t - 1).state)) continue;
      const index = t - start + 198;
      const n =
        i === 6 && t > start - 32 && t <= start - 20
          ? noise(index, 6) * 0.96 + noise(index, 7) * 0.04
          : noise(index, i + 1);
      const move =
        i === 1 ? noise(index, 1) * 0.82 + n * 0.48 : i === 2 ? n * 0.82 - noise(index, 1) * 0.58 : n;
      const k = t - start;
      p *= 1 + move * 0.00135 + (i < 2 ? 0.00016 : 0);
      if (k === -4 && i < 2) p *= i === 0 ? 1.021 : 1.017;
      if (i === 5 && k === -11) p *= 0.996;
      if (k === 1 && (i === 3 || i === 4)) p *= i === 3 ? 1.018 : 1.024;
      if (k === 3 && [11, 12].includes(i)) p *= 0.983;
      if (k === 9 && i === 2) p *= 1.019;
      if (k === -35 && i === 14) p *= 1.012;
      if (k === -45 && i === 8) p *= 0.988;
      if (k === 12 && i === 5) p *= 0.976;
      const spike =
        (k === -4 && i === 0) || (k === -1 && i === 10) || (k === 1 && i === 3) || (k === 9 && i === 2);
      const volume = Math.round((550 + 250 * noise(index, i + 55)) * (spike ? 6 : 1));
      const spread = ((k === -8 && i === 4) || (k === 3 && i === 6) ? 12 : 3) + noise(index, i + 20);
      if (t > end - 288) bars.push({ t, p: +p.toFixed(4), volume, spread: +spread.toFixed(2) });
    }
    return { ...market, bars };
  });
}

export type Scan = {
  outsideHours?: boolean;
  attention?: { pending?: boolean; scans?: import("./attention").ReviewScan[] | null; unavailable?: boolean };
  end: number;
  rows: Market[];
  status: "complete" | "paused";
  result?: ReturnType<typeof import("../rules.ts").evaluate>;
  version: string;
  universe: string[];
  intervalSeconds: number;
  explanations?: Record<string, { model?: string; text: string }>;
};
// Keep custom watch symbols, session filters and missing quotes identical
// in the browser and the watcher's Telegram evaluation.
export function liveRows(scan: Pick<Scan, "universe" | "rows" | "end">, now = scan.end): Market[] {
  return scan.universe.map((symbol) => {
    const known = markets.find((m) => sourceSymbol(m) === symbol);
    const crypto = symbol.endsWith("-USD");
    const id = crypto ? symbol.slice(0, -4) : symbol;
    const market = known ?? {
      id,
      group: crypto ? "Crypto" : "Stocks",
      name: id,
      mark: id[0],
      color: "#86ceff",
      price: 0,
    };
    const bars = (scan.rows.find((r) => r.id === market.id)?.bars ?? []).filter(
      (b) =>
        b.t > now - 288 && b.t <= scan.end && ["Open", "24/7"].includes(session(market.group, b.t - 1).state),
    );
    return { ...market, bars };
  });
}

export function alertTime(t: number) {
  return (
    new Date(t * 300000).toLocaleDateString("en-GB", {
      day: "numeric",
      month: "short",
      timeZone: "UTC",
    }) +
    " · " +
    clock(t)
  );
}
export function volumeLabel(s: Signal) {
  return (
    s.id +
    " " +
    s.volume!.toFixed(1) +
    "×" +
    (s.otherVolume && s.pair ? " · " + s.pair + " " + s.otherVolume.toFixed(1) + "×" : "")
  );
}

export function moveLabel(s: Signal) {
  return (
    s.id + " " + signed(s.move) + "%" + (s.pair ? " · " + s.pair + " " + signed(s.otherMove!) + "%" : "")
  );
}

export function describe(s: Signal): string[] {
  if (s.attention) {
    return [
      s.attention.headline ?? s.attention.ids.join(" · "),
      s.attention.commentary ?? s.attention.labels.join(" · "),
    ];
  }
  if (s.windows) {
    const latest = s.windows[0];
    const peak = largestMove(s.windows);
    const joint = s.windows.find((w) => w.pair);
    const headline = describe(joint ?? latest)[0];
    if (s.kind === "Volume") {
      const largest =
        (peak.otherVolume ?? 0) > peak.volume!
          ? peak.pair + " " + peak.otherVolume!.toFixed(1)
          : peak.id + " " + peak.volume!.toFixed(1);
      const context =
        peak === latest
          ? "First flagged at " + clock(s.windows.at(-1)!.t) + " UTC"
          : "Largest · " + largest + "× at " + clock(peak.t) + " UTC";
      return [headline, "Latest · " + volumeLabel(latest) + "\n" + context];
    }
    const largest =
      Math.abs(peak.otherMove ?? 0) > Math.abs(peak.move)
        ? peak.pair + " " + signed(peak.otherMove!)
        : peak.id + " " + signed(peak.move);
    const summary = joint
      ? "Latest · " + moveLabel(latest) + " in " + latest.minutes + "m"
      : "First flagged at " + clock(s.windows.at(-1)!.t) + " UTC";
    return [headline, summary + "\nLargest · " + largest + "% in " + peak.minutes + "m"];
  }
  const name = (id: string) => markets.find((m) => m.id === id)?.name ?? id;
  const primary = name(s.id);
  const second = s.pair ? name(s.pair) : "";
  const both =
    primary +
    " and " +
    (["Natural gas", "Silver", "Gold", "Wheat", "Corn"].includes(second) ? second.toLowerCase() : second);
  const move = s.move > 0 ? "rises" : "falls";
  const period = (s.minutes ?? 5) + " min";
  const vol = s.volume ? "Volume reached " + s.volume.toFixed(1) + "× the prior hour’s average." : "";
  if (s.kind === "Correlation")
    return [
      both +
        (s.transition === "breaking"
          ? " decouple"
          : s.transition === "reversal"
            ? " reverse direction relative to each other"
            : s.after! > 0
              ? " move in sync"
              : " move in opposite directions"),
      "Hourly correlation shifted from " + signed(s.before!) + " to " + signed(s.after!) + ".",
    ];
  if (s.kind === "Joint move")
    return [
      both + (s.move * s.otherMove! < 0 ? " diverge" : s.move > 0 ? " jump together" : " fall together"),
      s.id +
        " " +
        signed(s.move) +
        "%, " +
        s.pair +
        " " +
        signed(s.otherMove!) +
        "% in " +
        period +
        ". " +
        vol,
    ];
  if (s.kind === "Volume" && s.otherVolume)
    return [
      both + " volume surges",
      s.id +
        " " +
        s.volume!.toFixed(1) +
        "× and " +
        s.pair +
        " " +
        s.otherVolume.toFixed(1) +
        "× their prior-hour averages in the same five minutes.",
    ];
  if (s.kind === "Volume") return [primary + " volume surges", vol];
  if (s.kind === "Spread")
    return [
      primary + " spread widens",
      "The bid–ask gap reached " + s.spread!.toFixed(1) + "× the prior hour’s average.",
    ];
  return [
    primary + " " + move + " " + Math.abs(s.move).toFixed(2) + "% in " + period,
    vol || "The move crossed the " + thresholds.move + "% price threshold.",
  ];
}
