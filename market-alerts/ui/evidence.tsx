import { ArrowUpRight, ShieldCheck, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  alertTime,
  session,
  clock,
  correlation,
  describe,
  evidenceLength,
  largestMove,
  moveLabel,
  volumeLabel,
  format,
  signed,
  sourceSymbol,
  thresholds,
  type Market,
  type Signal,
} from "./monitor";
import { news, priceTint, sources } from "./connections";

export type Detail = {
  signal?: Signal;
  market?: Market;
  rows: Market[];
  local: boolean;
  end: number;
  ai?: boolean;
  intervalSeconds?: number;
  explanation?: { model?: string; text: string };
};

function Readings({ market: m, signal: s, local }: { market: Market; signal?: Signal; local: boolean }) {
  const data = s ? m.bars.filter((b) => b.t <= s.t).slice(-evidenceLength(s, m.id)) : m.bars;
  const hasVolume = data.some((b) => b.volume !== undefined);
  const hasSpread = data.some((b) => b.spread !== undefined);
  const baseline =
    s?.volume && hasVolume && data.length === 13
      ? data.slice(0, 12).reduce((n, b) => n + (b.volume ?? 0), 0) / 12
      : undefined;
  const points = data.map((b) => b.p);
  const low = Math.min(...points),
    high = Math.max(...points);
  const price = (p: number) =>
    p.toLocaleString("en-US", {
      minimumFractionDigits: 2,
      maximumFractionDigits: local ? (m.id === "NG" || m.id === "SI" ? 3 : 2) : 4,
    });
  return (
    <section>
      <h3>
        {m.name} · {m.id}
      </h3>
      <div className="quote">
        {price(data.at(-1)!.p)}{" "}
        <small>
          {["ZW", "ZC", "ZS"].includes(m.id) ? "US cents" : "USD"} ·{" "}
          {local ? alertTime(data.at(-1)!.t) : clock(data.at(-1)!.t)} UTC
        </small>
      </div>
      <svg viewBox="0 0 400 68" aria-label={m.name + " price history"} role="img">
        <polyline
          fill="none"
          stroke={priceTint(points.at(-1)! - points[0])}
          strokeWidth="1.8"
          points={points
            .map((p, i) => [
              (i * 400) / Math.max(1, points.length - 1),
              62 - (55 * (p - low)) / (high - low || 1),
            ])
            .join(" ")}
        />
      </svg>
      {local && (
        <a
          href={"https://finance.yahoo.com/quote/" + encodeURIComponent(sourceSymbol(m)) + "/"}
          target="_blank"
          rel="noreferrer"
        >
          Yahoo Finance · {sourceSymbol(m)} <ArrowUpRight size={14} />
        </a>
      )}
      {s && (s.kind === "Price" || s.kind === "Joint move") && (
        <p className="baseline">
          {clock(s.t - (s.minutes ?? 5) / 5)}–{clock(s.t)} UTC ·{" "}
          {price(data.at(-1 - (s.minutes ?? 5) / 5)!.p)} → {price(data.at(-1)!.p)} over {s.minutes ?? 5}{" "}
          minutes.
        </p>
      )}
      {baseline !== undefined && (
        <p className="baseline">
          Volume of {data.at(-1)!.volume?.toLocaleString("en-US")} versus a five-minute average of{" "}
          {format(baseline)} over the preceding hour.
        </p>
      )}
      <div className="tableWrap">
        <table>
          <thead>
            <tr>
              <th>UTC</th>
              <th>Price</th>
              {hasVolume && <th>Volume</th>}
              {hasSpread && <th>Spread</th>}
            </tr>
          </thead>
          <tbody>
            {[...data].reverse().map((b) => (
              <tr key={b.t}>
                <td>{clock(b.t)}</td>
                <td>{price(b.p)}</td>
                {hasVolume && <td>{b.volume ?? "—"}</td>}
                {hasSpread && <td>{b.spread} bp</td>}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}

export function Evidence({ detail, close }: { detail: Detail; close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current!;
    d.showModal();
    return () => d.close();
  }, []);
  const { signal: card, market: m, rows, local } = detail;
  const [selected, setSelected] = useState("");
  const windows = card?.windows;
  const peak = windows && largestMove(windows);
  const s = windows?.find((w) => w.key === selected) ?? windows?.[0] ?? card;
  const story = s && news(s);
  const hours = m && session(m.group, detail.end);
  const correlations = m
    ? rows
        .filter((r) => r !== m)
        .flatMap((r) => {
          const stat = correlation(m.bars, r.bars);
          return stat ? [{ ...stat, name: r.name }] : [];
        })
        .sort((a, b) => Math.abs(b.r) - Math.abs(a.r))
    : [];
  return (
    <dialog
      ref={ref}
      className="sheet"
      aria-labelledby="drawer-title"
      onCancel={close}
      onClick={(e) => {
        if (e.target === ref.current) close();
      }}
    >
      <div>
        <div className="heading">
          <ShieldCheck size={19} />
          <h2 id="drawer-title">{s ? "Alert evidence" : m ? "Market readings" : "How it works"}</h2>
          <div className="grow" />
          <button aria-label="Close" onClick={close}>
            <X size={20} />
          </button>
        </div>
        <p className="origin">
          {local ? "EdgeForager · Yahoo Finance · Delayed prices" : "Demo replay · Simulated data"}
        </p>
        {s ? (
          <>
            {s.attention && (
              <div className="why">
                {(s.attention.headline || s.attention.commentary) && (
                  <>
                    <h3>{s.attention.headline ?? s.attention.ids.join(" · ")}</h3>
                    {s.attention.commentary && <p>{s.attention.commentary}</p>}
                  </>
                )}
                <h3>Evidence selected by the reviewer</h3>
                {s.attention.context.map(({ title, readings, guide }) => (
                  <section className="readingGroup" key={title}>
                    <h4>{title}</h4>
                    {readings.map((reading) => <div key={reading}>{reading}</div>)}
                    <p>{guide}</p>
                  </section>
                ))}
                <small>
                  {s.kind === "Watch"
                    ? "On watch · no notification"
                    : "Model selection · Cited values checked against the scan"}{" "}
                  · {alertTime(s.t)} UTC
                </small>
              </div>
            )}
            {!s.attention && detail.explanation && (
              <div className="why">
                <h3>Why this alert matters</h3>
                <p>{detail.explanation.text}</p>
                <small>
                  {detail.explanation.model
                    ? (local ? "Local AI · " : "Recorded AI · ") + detail.explanation.model
                    : "Rule summary"}
                </small>
              </div>
            )}
            {windows && peak && (
              <div className="windowHistory">
                <div className="windowHeader">
                  <strong>{windows.length} verified windows</strong>
                  <div className="grow" />
                  <button aria-pressed={s === windows[0]} onClick={() => setSelected(windows[0].key)}>
                    Latest
                  </button>
                  <button aria-pressed={s === peak} onClick={() => setSelected(peak.key)}>
                    Largest
                  </button>
                </div>
                <label>
                  <span>Window ending (UTC)</span>
                  <select value={s.key} onChange={(e) => setSelected(e.target.value)}>
                    {windows.map((w) => (
                      <option key={w.key} value={w.key}>
                        {alertTime(w.t)} ·{" "}
                        {w.kind === "Volume" ? volumeLabel(w) : w.minutes + "m · " + moveLabel(w)}
                      </option>
                    ))}
                  </select>
                </label>
              </div>
            )}
            {!s.attention && (
              <>
                <h4>{describe(s)[0]}</h4>
                <p>{describe(s)[1]}</p>
                <div className="facts">
                  {sources(s).map(({ label, value, icon: Icon, tint }) => (
                    <div key={label}>
                      <Icon size={16} color={tint} />
                      {label}
                      <strong style={{ color: tint }}>{value}</strong>
                    </div>
                  ))}
                </div>
                <h3>What passed verification</h3>
                <p>
                  {local && <>{alertTime(s.t)} UTC. </>}
                  {s.kind === "Correlation" ? (
                    <>
                      Pearson correlation changed by {Math.abs(s.after! - s.before!).toFixed(2)} across two
                      hours, meeting the {thresholds.shift} minimum. Each hour uses 12 matched five-minute
                      returns.{" "}
                      {s.transition === "breaking"
                        ? "The pair fell out of the strong range."
                        : s.transition === "reversal"
                          ? "The pair switched between strong positive and negative correlation."
                          : "The pair entered the strong range."}{" "}
                      Strong means an absolute correlation of at least {thresholds.correlation}.
                    </>
                  ) : (
                    <>
                      {s.kind === "Joint move"
                        ? `Both prices moved at least ${thresholds.move}% over the same ${s.minutes ?? 5} minutes. `
                        : s.kind === "Price"
                          ? `The ${s.minutes ?? 5}-minute move reached at least ${thresholds.move}%. `
                          : ""}
                      {s.volume &&
                        (s.otherVolume
                          ? "Both volume readings independently reached at least 3× their previous 12 bars’ mean. "
                          : "Volume reached at least 3× the previous 12 bars’ mean. ")}
                      {s.spread && "The spread reached at least 2.5× the previous 12 bars’ mean."}
                    </>
                  )}
                </p>
              </>
            )}
            {story && (
              <>
                <h3>Fictional headline · {clock(story.t)} UTC</h3>
                <p>
                  {story.text} This is context only. The headline did not trigger the alert or establish a
                  cause.
                </p>
              </>
            )}
            {rows
              .filter((r) =>
                s.attention ? s.attention.ids.includes(r.id) : r.id === s.id || r.id === s.pair,
              )
              .map((r) => (
                <Readings market={r} key={r.id} signal={s} local={local} />
              ))}
          </>
        ) : m ? (
          <>
            <p>
              {hours?.state}
              {hours?.next && (
                <>
                  {hours.state === "Open" ? " · Closes " : " · Reopens "}
                  {new Date(hours.next * 300000).toUTCString()}
                </>
              )}
            </p>
            <Readings market={m} local={local} />
            <h3>Correlations · Last 24h</h3>
            <p>Pearson correlation of matching five-minute returns. A minimum of 10 intervals is required.</p>
            <div className="facts">
              {correlations.map((c) => (
                <div key={c.name}>
                  {c.name}
                  <small>{c.n} intervals</small>
                  <strong>{signed(c.r)}</strong>
                </div>
              ))}
            </div>
          </>
        ) : (
          <>
            <h4>From prices to alerts</h4>
            <p>
              {local
                ? `The mandate checks every ${detail.intervalSeconds === 300 ? "five minutes" : detail.intervalSeconds + " seconds"}. Quotes may be delayed. Volumes are checked for US shares and futures. This feed has no bid–ask spread. Recent alerts are from the last 15 minutes. Earlier bars remain available for 24 hours and never trigger new pop-ups.`
                : "The replay advances five simulated minutes every eight seconds and loops after one hour. Prices, volumes, spreads and headlines are fictional."}
            </p>
            {detail.ai && (
              <>
                <h3>How the mandate guides review</h3>
                <p>
                  Your configured model selects evidence for your mandate from all available readings. Watch
                  items stay quiet. Volume comparisons use prior sessions at the same UTC time when available.
                </p>
              </>
            )}
            <h3>{detail.ai ? "Comparison rules" : "Market checks"}</h3>
            <p>
              A rise or fall of at least {thresholds.move}% over 5, 15 or 60 minutes triggers a check. A move
              alone needs 1.5%. A paired move or a volume or spread spike at the same close can qualify it at
              1%. Volume must reach {thresholds.volume}× the average of the prior twelve five-minute
              intervals. {!local && <>The spread threshold is {thresholds.spread}× its prior average. </>}
              Two related markets can share one alert when they cross the same threshold in the same interval.
            </p>
            {
              <>
                <h3>Overlapping moves</h3>
                <p>
                  The qualified count includes each signal that met the rules. The alert count groups related
                  volume spikes and overlapping price moves. Price windows for the same market and direction
                  update one alert when they share a five-minute return. Volume spikes for one market update
                  the same alert while their prior-hour averages share at least one five-minute bar. Spikes an
                  hour apart start separate alerts unless another verified spike connects them. Only
                  simultaneous spikes can link related markets. The lines show each market’s latest reading.
                  Open an alert to inspect any window or jump to the largest move or volume multiple. Updates
                  do not repeat the pop-up.
                </p>
              </>
            }
            <h3>Reading the lines</h3>
            <p>
              Solid lines connect readings to the alerts they triggered.{" "}
              {!local && "A dashed line adds a nearby demo headline for context. "}We compare two successive
              hours of matched five-minute returns. A pair can enter or leave strong correlation (absolute
              value of at least {thresholds.correlation}) or reverse from one strong direction to the other.
              The correlation must change by at least {thresholds.shift}. Missing bars and trading breaks
              interrupt the calculation.
            </p>
            <h3>{local ? "Verification and priority" : "AI review"}</h3>
            <p>
              {detail.ai
                ? "The model ranks findings for each close. Code checks each citation and supplies its value from the scan. Priority shows the highest-ranked findings first, newest first within each rank. These checks use one data provider and cannot establish the cause of a move."
                : local
                  ? "Code recalculates the numbers from the source bars. Priority puts the last 15 minutes first, then orders alerts by age in hours and strength relative to their thresholds. Corroborated price moves get double weight. Each group keeps its highest score. The dashboard explains each alert from the verified readings without calling a model. These checks use one data provider."
                  : "The same rules as a live scan recompute prices, volume ratios, spreads and correlations from simulated readings, then group and rank the alerts. The explanations were generated locally with Qwen4 35B and edited for accuracy. No model or internet connection is needed for this replay."}
            </p>
            <h3>Trading hours</h3>
            <p>
              Status follows scheduled US stock sessions, grain and energy or metal futures sessions, and 24/7
              crypto. The 2026–28 calendar includes scheduled holidays and breaks. Unscheduled halts may not
              appear. Prices more than 15 minutes old during trading are marked delayed.
            </p>
            <a href="https://www.nyse.com/trade/hours-calendars" target="_blank" rel="noreferrer">
              NYSE trading hours <ArrowUpRight size={14} />
            </a>
            <a href="https://www.cmegroup.com/trading-hours" target="_blank" rel="noreferrer">
              CME trading hours <ArrowUpRight size={14} />
            </a>
            <h3>24-hour window</h3>
            <p>
              The list shows the change between the first and last available price in that window. Open any
              market for its readings and strongest correlations. All times are UTC.
            </p>
          </>
        )}
      </div>
    </dialog>
  );
}
