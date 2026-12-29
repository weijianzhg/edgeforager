import {
  Activity,
  ChartNoAxesCombined,
  GitCompareArrows,
  Newspaper,
  ShieldCheck,
  TrendingDown,
  TrendingUp,
} from "lucide-react";
import { factText } from "../review.mjs";
import type { CSSProperties } from "react";
import { correlation, start, clock, signed, type Market, type Signal } from "./monitor";

export function priceTint(move: number) {
  return move > 0 ? "var(--gain)" : move < 0 ? "var(--loss)" : "var(--muted)";
}

export function alertTint(s: Signal): string {
  const joint = s.windows?.find((w) => w.pair);
  if (joint) return alertTint(joint);
  switch (s.kind) {
    case "AI alert":
    case "Watch":
      return "var(--lilac)";
    case "Volume":
      return "var(--volume)";
    case "Spread":
      return "var(--spread)";
    case "Correlation":
      return "var(--correlation)";
    case "Joint move":
      return s.move * s.otherMove! < 0 ? "var(--mixed)" : priceTint(s.move);
    case "Price":
      return priceTint(s.move);
  }
}

function priceSource(id: string, move: number, minutes = 5) {
  return {
    id,
    label: id + " · " + minutes + "m",
    value: signed(move) + "%",
    icon: move < 0 ? TrendingDown : TrendingUp,
    tint: priceTint(move),
  };
}

export function news(s: Signal) {
  if (!s.demo) return;
  if (s.id === "BTC" && s.t === start - 4)
    return {
      t: s.t - 1,
      text: "A payments company announces a pilot for Bitcoin and Ethereum transfers.",
    };
  if (s.id === "GC" && s.t === start + 1)
    return {
      t: s.t - 2,
      text: "A metals exchange publishes its latest gold and silver inventory report.",
    };
}

export function sources(s: Signal) {
  if (s.attention)
    return s.attention.facts.map((f) => {
      const [label, value] = factText(f, true);
      const price = /^p[0-9]+$/.test(f.field);
      const corr = f.field.startsWith("corr_");
      const tint = price ? priceTint(Number(f.value)) : corr ? "var(--correlation)" : "var(--volume)";
      return {
        id: f.subject,
        label,
        value,
        icon: price
          ? Number(f.value) > 0
            ? TrendingUp
            : TrendingDown
          : corr
            ? Activity
            : ChartNoAxesCombined,
        tint,
      };
    });
  const nodes = [];
  if (s.kind === "Correlation") {
    nodes.push(
      {
        id: s.id,
        label: s.id + " returns",
        value: "24 × 5m",
        icon: Activity,
        tint: "var(--correlation)",
      },
      {
        id: s.pair!,
        label: s.pair + " returns",
        value: "24 × 5m",
        icon: Activity,
        tint: "var(--correlation)",
      },
    );
  } else if (s.kind === "Price" || s.kind === "Joint move") {
    // When the latest closes differ, label each leg by its own UTC close.
    // A solo update should not imply a new simultaneous move in the other leg.
    const joint = s.windows?.find((w) => w.pair);
    if (joint && !s.pair) {
      const other = joint.id === s.id ? joint.pair! : joint.id;
      const prior = s.windows!.find((w) => w.id === other || w.pair === other)!;
      const otherMove = prior.id === other ? prior.move : prior.otherMove!;
      nodes.push(
        { ...priceSource(s.id, s.move), label: s.id + " · " + clock(s.t) },
        { ...priceSource(other, otherMove), label: other + " · " + clock(prior.t) },
      );
    } else {
      nodes.push(priceSource(s.id, s.move, s.minutes));
      if (s.pair) nodes.push(priceSource(s.pair, s.otherMove!, s.minutes));
    }
  }
  if (s.kind === "Volume" && s.windows) {
    // A later solo spike does not change the other market's last reading.
    const latest = new Map<string, { t: number; ratio: number }>();
    for (const w of s.windows) {
      if (!latest.has(w.id)) latest.set(w.id, { t: w.t, ratio: w.volume! });
      if (w.pair && w.otherVolume && !latest.has(w.pair))
        latest.set(w.pair, { t: w.t, ratio: w.otherVolume });
    }
    for (const [id, { t, ratio }] of latest) {
      nodes.push({
        id,
        label: latest.size > 1 && !s.pair ? id + " · " + clock(t) : id + " volume",
        value: ratio.toFixed(1) + "×",
        icon: ChartNoAxesCombined,
        tint: "var(--volume)",
      });
    }
    return nodes;
  }
  if (s.volume)
    nodes.push({
      id: s.id,
      label: s.id + " volume",
      value: s.volume.toFixed(1) + "×",
      icon: ChartNoAxesCombined,
      tint: "var(--volume)",
    });
  if (s.otherVolume && s.pair)
    nodes.push({
      id: s.pair,
      label: s.pair + " volume",
      value: s.otherVolume.toFixed(1) + "×",
      icon: ChartNoAxesCombined,
      tint: "var(--volume)",
    });
  if (s.spread)
    nodes.push({
      id: s.id,
      label: s.id + " spread",
      value: s.spread.toFixed(1) + "×",
      icon: GitCompareArrows,
      tint: "var(--spread)",
    });
  const headline = news(s);
  if (headline)
    nodes.push({
      id: "",
      label: "Demo news",
      value: clock(headline.t),
      icon: Newspaper,
      tint: "var(--news)",
    });
  return nodes;
}

export function slots(rows: Market[]) {
  return rows.flatMap((r, i) => (r.group !== rows[i - 1]?.group ? [r.group, r.id] : [r.id]));
}

export function colour(s: Signal | string): CSSProperties {
  return { "--signal": typeof s === "string" ? s : alertTint(s) } as CSSProperties;
}

function Wire({ d, delay = 0, dashed = false }: { d: string; delay?: number; dashed?: boolean }) {
  return (
    <g fill="none">
      <path
        d={d}
        stroke="currentColor"
        strokeDasharray={dashed ? "5 6" : undefined}
        vectorEffect="non-scaling-stroke"
        strokeWidth="1.6"
        opacity=".68"
      />
      {!dashed && (
        <path
          className="pulse"
          d={d}
          pathLength="100"
          stroke="currentColor"
          strokeWidth="3"
          strokeLinecap="round"
          strokeDasharray="5 95"
          style={{ animationDelay: delay + "s" }}
          vectorEffect="non-scaling-stroke"
        />
      )}
    </g>
  );
}

// Endpoints share the same grid as the market rows and alert cards. All coordinates
// are percentages so resizing the viewport never separates the wires from the data.
export function Connections({ rows, signals }: { rows: Market[]; signals: Signal[] }) {
  const positions = slots(rows);
  return (
    <div className="paths">
      {signals.map((s, i) => {
        const y = 12.5 + i * 25;
        const items = sources(s);
        // Up to eight cited fields share the alert’s quarter of the canvas.
        const step = Math.min(5.6, 24 / items.length);
        const offset = (j: number) => y + (j - (items.length - 1) / 2) * step;
        return (
          <div className="route" key={s.key} style={colour(s)}>
            <svg viewBox="0 0 1000 1000" preserveAspectRatio="none" aria-hidden="true">
              {items.map(({ id, label, tint }, j) => {
                const field = s.attention?.facts[j].field;
                const legs = field?.startsWith("corr_") ? [id, field.slice(5)] : [id];
                const to = offset(j) * 10;
                return (
                  <g key={label} color={tint}>
                    {legs.filter(Boolean).map((leg) => {
                      const from = (1000 * (positions.indexOf(leg!) + 0.5)) / positions.length;
                      return (
                        <Wire key={leg} d={`M0 ${from} C145 ${from} 120 ${to} 290 ${to}`} delay={-j * 0.4} />
                      );
                    })}
                    <Wire
                      d={`M620 ${to} C724 ${to} 708 ${y * 10} 820 ${y * 10}`}
                      delay={1.35 - j * 0.4}
                      dashed={!id}
                    />
                  </g>
                );
              })}
              <Wire d={`M820 ${y * 10} H1000`} delay={2.4} />
            </svg>
            {items.map(({ id, label, value, icon: Icon, tint }, j) => (
              <div key={label} style={colour(tint)}>
                {id && items.findIndex((item) => item.id === id) === j && (
                  <i
                    className="pin"
                    style={{ top: ((positions.indexOf(id) + 0.5) * 100) / positions.length + "%" }}
                  />
                )}
                <span
                  className={"node" + (id ? "" : " context")}
                  title={label + " " + value}
                  style={{ top: offset(j) + "%", maxHeight: Math.min(4.6, step * 0.88) + "%" }}
                >
                  <Icon size={16} />
                  <span>{label}</span>
                  <strong>{value}</strong>
                </span>
              </div>
            ))}
            <span
              className="hub"
              style={{ top: y + "%" }}
              aria-label={s.kind === "Watch" ? "On watch" : s.attention ? "Values checked" : "Verified"}
            >
              <ShieldCheck size={20} />
            </span>
            <i className="pin destination" style={{ top: y + "%" }} />
          </div>
        );
      })}
    </div>
  );
}

// With no approved alert, keep the evidence surface useful without drawing
// verification marks or implying that correlation alone passed a rule.
export function ObservedPairs({ rows }: { rows: Market[] }) {
  const positions = slots(rows);
  const pairs = rows
    .flatMap((a, index) =>
      rows.slice(index + 1).flatMap((b) => {
        const stat = correlation(a.bars, b.bars);
        return stat && stat.n >= 24 ? [{ a: a.id, b: b.id, ...stat }] : [];
      }),
    )
    .sort((a, b) => Math.abs(b.r) - Math.abs(a.r))
    .slice(0, 4);
  return (
    <div className="paths observed">
      <h3>Strongest correlations · 24h</h3>
      {!pairs.length && <p>Waiting for matching five-minute returns.</p>}
      {pairs.map(({ a, b, r, n }, i) => {
        const y = 17 + i * 22;
        const pins = [a, b].map((id) => (100 * (positions.indexOf(id) + 0.5)) / positions.length);
        return (
          <div className="route" key={a + b} style={colour("var(--correlation)")}>
            <svg viewBox="0 0 1000 1000" preserveAspectRatio="none" aria-hidden="true">
              {pins.map((from) => (
                <Wire key={from} d={`M0 ${from * 10} C195 ${from * 10} 215 ${y * 10} 410 ${y * 10}`} />
              ))}
            </svg>
            {pins.map((from) => (
              <i key={from} className="pin" style={{ top: from + "%" }} />
            ))}
            <div className="observedPair" style={{ top: y + "%" }}>
              <b>
                {a} &amp; {b}
              </b>
              <strong>{signed(r)}</strong>
              <small>{n} matching five-minute returns</small>
            </div>
          </div>
        );
      })}
    </div>
  );
}
