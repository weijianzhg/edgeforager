"use client";

import { useEffect, useMemo, useState } from "react";
import { ArrowRight, Bell, ChevronUp, ChevronDown, ListFilter, ShieldCheck, X } from "lucide-react";
import { EdgeForagerMark } from "./edgeforager-mark";
import {
  recent,
  alertTime,
  evaluate,
  ruleVersion,
  liveRows,
  newAlert,
  sample,
  change,
  signed,
  start,
  lastStep,
  clock,
  describe,
  session,
  type Market,
  type Scan,
  type Signal,
} from "./monitor";
import { ObservedPairs, Connections, colour, priceTint, slots, sources } from "./connections";
import { Evidence, type Detail } from "./evidence";
import { attentionCards } from "./attention";
import { facts } from "../facts.mjs";
import recording from "./notes.json";
import "./insights.css";

function recordedNote(key: string) {
  const note = recording.notes[key as keyof typeof recording.notes];
  return note && { model: recording.model, text: note.text };
}

const dateFormat = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "short",
  year: "numeric",
  timeZone: "UTC",
});

function CurrentTime() {
  const [now, setNow] = useState<Date | null>(null);
  useEffect(() => {
    const update = () => setNow(new Date());
    const first = setTimeout(update, 0);
    const timer = setInterval(update, 1000);
    return () => {
      clearTimeout(first);
      clearInterval(timer);
    };
  }, []);
  if (!now) return null;
  const iso = now.toISOString();
  return (
    <time dateTime={iso}>
      <span>{dateFormat.format(now)}</span> {iso.slice(11, 19)} UTC
    </time>
  );
}

function Spark({ m }: { m: Market }) {
  const data = m.bars
    .filter((_, i) => i % Math.ceil(m.bars.length / 56) === 0 || i === m.bars.length - 1)
    .map((b) => b.p);
  const lo = Math.min(...data),
    hi = Math.max(...data);
  return (
    <svg viewBox="0 0 80 30" className="spark" aria-hidden>
      <polyline
        points={data
          .map((p, i) => [(i * 80) / Math.max(1, data.length - 1), 27 - (24 * (p - lo)) / (hi - lo || 1)])
          .join(" ")}
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
      />
    </svg>
  );
}

const shortNames: Record<string, string> = {
  JNJ: "J&J",
  JPM: "JPMorgan",
};

function MarketRow({ m, end, show }: { m: Market; end: number; show: () => void }) {
  const { state, next } = session(m.group, end);
  const last = m.bars.at(-1);
  const pct = last ? change(m.bars[0].p, last.p) : 0;
  const open = state === "Open" || state === "24/7";
  const delayed = open && last && end - last.t > 3;
  const title =
    m.name +
    " · " +
    state +
    (next ? (open ? " until " : " · Reopens ") + new Date(next * 300000).toUTCString() : "");
  return (
    <button
      className={open ? "row" : "row inactive"}
      style={open ? { color: last ? priceTint(pct) : "var(--muted)" } : undefined}
      title={last ? title + " · Latest reading " + alertTime(last.t) + " UTC" : title}
      onClick={show}
      disabled={!last}
    >
      <span
        className="coin"
        style={{ color: m.color, background: m.color + "1c", borderColor: m.color + "45" }}
      >
        {m.mark}
      </span>
      <b>{shortNames[m.id] ?? m.name}</b>
      <small className={open ? "trading" : ""}>{state}</small>
      {last && <Spark m={m} />}
      <span>{!last ? "No data" : delayed ? "Delayed" : signed(pct) + "%"}</span>
    </button>
  );
}

function Card({ s, show }: { s: Signal; show: () => void }) {
  const [title, summary] = describe(s);
  return (
    <div className="entry" style={colour(s)}>
      <div className="compact">
        {sources(s).map(({ label, value, icon: Icon, id, tint }) => (
          <span className={id ? "" : "context"} key={label} style={colour(tint)}>
            <Icon size={14} />
            {label}
            <strong>{value}</strong>
          </span>
        ))}
      </div>
      <button className={s.attention ? "alert reviewed" : "alert"} onClick={show}>
        <span className="meta">
          <i />
          {s.kind}
          {s.windows && ` · ${s.windows.length} windows`}
          <span className="grow" />
          <time>{s.demo ? clock(s.t) : alertTime(s.t)}</time>
        </span>
        <strong>{title}</strong>
        <span className="summary">{summary}</span>
        <span className="evidence">
          <ShieldCheck size={15} />{" "}
          {s.kind === "Watch" ? "On watch" : s.attention ? "Values checked" : "Verified"}{" "}
          <span className="grow" />
          {"Why & evidence"} <ArrowRight size={14} />
        </span>
      </button>
    </div>
  );
}

function endpoint(available: boolean) {
  const path = location.pathname;
  if (path.startsWith("/market-insights/")) return "/api" + path + (available ? "/available" : "/snapshot");
  return available ? "/market-available" : "/edgeforager/insights.local.json";
}

export function Dashboard() {
  const [live, setLive] = useState(() => location.pathname.startsWith("/market-insights/"));
  const [available, setAvailable] = useState(false);
  useEffect(() => {
    if (document.body.dataset.mode !== "watch") return;
    let active = true;
    async function refresh() {
      let enabled = false;
      try {
        const res = await fetch(endpoint(true), { cache: "no-store", signal: AbortSignal.timeout(4000) });
        enabled = res.ok && (await res.json()) === true;
      } catch {}
      if (active) setAvailable(enabled);
    }
    refresh();
    const timer = setInterval(refresh, 5000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, []);
  // Remount on every switch to isolate timers, evidence, notifications and scan history.
  return (
    <MarketView key={live ? "live" : "simulated"} local={live} available={available} switchMode={setLive} />
  );
}

function useLocalSnapshot(local: boolean) {
  const [scan, setScan] = useState<Scan | null>(null);
  const [message, setMessage] = useState("");
  const [asOf, setAsOf] = useState(0);
  const [newKey, setNewKey] = useState("");
  useEffect(() => {
    if (!local) return;
    let active = true;
    let previous: Set<string> | undefined;
    async function read() {
      try {
        const r = await fetch(endpoint(false), {
          cache: "no-store",
          signal: AbortSignal.timeout(8000),
        });

        if (!r.ok) throw Error();
        const data = await r.json();
        if (!active) return;
        if (["waiting", "paused", "disabled"].includes(data.status)) {
          setScan(null);
          previous = undefined;
          setNewKey("");
          setMessage(
            data.status === "waiting"
              ? "Waiting for the first scan. Choose Start research in EdgeForager’s Findings tab."
              : data.status === "paused"
                ? "Research is paused or outside working hours."
                : "Market Insights is disabled. Enable it under Projects to resume.",
          );
          return;
        }
        const snapshot: Scan = data;
        const now = Math.floor(Date.now() / 300000);
        if (
          snapshot.version !== ruleVersion ||
          !Array.isArray(snapshot.universe) ||
          !Array.isArray(snapshot.rows) ||
          !Number.isInteger(snapshot.end) ||
          snapshot.end > now ||
          now - snapshot.end >= 288
        )
          throw Error();
        // Show missing instruments too. Never substitute simulated prices in a local scan.
        snapshot.rows = liveRows(snapshot, now);
        if (active) {
          const result = evaluate(snapshot.rows, snapshot.end);
          snapshot.result = result;
          snapshot.explanations = Object.fromEntries(
            result.alerts.map((card) => [card.key, { text: facts(card, snapshot.rows).join(" ") }]),
          );
          const ai = snapshot.attention ? attentionCards(snapshot, false, now) : undefined;
          const ids = (ai ?? result.reviews).map((r) => r.key);
          if (previous && !snapshot.outsideHours && !snapshot.attention?.pending) {
            const cards = result.alerts;
            const incoming = ai
              ? ai.find((a) => recent(a, now) && !previous!.has(a.key))
              : newAlert(cards, previous, now);
            if (incoming) setNewKey(incoming.key);
          }
          if (!snapshot.attention?.pending) previous = new Set(ids);
          setAsOf(now);
          setScan(snapshot);
          setMessage(
            snapshot.outsideHours
              ? "Outside working hours. Showing the last saved scan from " + new Date(snapshot.end * 300000).toUTCString() + "."
              : snapshot.attention?.pending
              ? "Waiting for model review."
              : snapshot.attention?.unavailable
                ? "Model review unavailable. New alerts are withheld. Rules remain available."
                : now - snapshot.end > Math.max(2, snapshot.intervalSeconds / 300 + 1)
                  ? "Scan delayed. Check the times on individual readings."
                  : "",
          );
        }
      } catch {
        if (active) {
          setScan(null);
          setMessage("Market feed unavailable. Retrying automatically.");
        }
      }
    }
    read();
    const timer = setInterval(read, 5000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [local]);
  return { scan, message, asOf, newKey };
}

function MarketView({
  local,
  available,
  switchMode,
}: {
  local: boolean;
  available: boolean;
  switchMode: (live: boolean) => void;
}) {
  const { scan, message, asOf, newKey } = useLocalSnapshot(local);
  const [view, setView] = useState("AI alerts");
  const [tick, setTick] = useState(start);
  const [newest, setNewest] = useState(false);
  const [page, setPage] = useState(0);
  const [detail, setDetail] = useState<Detail | null>(null);
  const [dismissed, setDismissed] = useState("");
  const [list, setList] = useState(false);
  const end = scan?.end ?? tick;
  const status = (scan ? "EdgeForager · Last scan" : "Simulated data") + " · " + clock(end) + " UTC";
  const rows = useMemo(() => scan?.rows ?? (local === false ? sample(tick) : []), [scan, tick, local]);
  const result = useMemo(() => {
    if (scan?.result) return scan.result;
    return evaluate(rows, tick);
  }, [rows, scan, tick]);
  const ai = !!scan?.attention && view !== "Rules";
  const ranked =
    ai && scan
      ? attentionCards(scan, view === "Watch", asOf)
      : result.alerts.map((s) => {
          if (scan) return s;
          // A single update may qualify on multiple horizons. Show the shortest
          // current one first so the graph includes its price and volume evidence.
          const windows = s.windows
            ?.map((w) => ({ ...w, demo: true }))
            .sort((a, b) => b.t - a.t || (a.minutes ?? 5) - (b.minutes ?? 5));
          const latest = windows?.[0] ?? s;
          return { ...latest, key: s.key, priority: s.priority, windows, demo: true };
        });
  if (newest) ranked.sort((a, b) => b.t - a.t);
  else if (ai) ranked.sort((a, b) => a.attention!.rank - b.attention!.rank || b.t - a.t);
  const fresh = ranked.filter((s) => recent(s, asOf)).length;
  const pages = Math.max(1, Math.ceil(ranked.length / 4));
  const at = Math.min(page, pages - 1);
  const visible = ranked.slice(at * 4, at * 4 + 4);
  const latest = ranked.find((s) =>
    scan
      ? s.kind !== "Watch" && recent(s, asOf) && s.key === newKey
      : s.t === end && (s.windows ?? [s]).every((w) => w.t === end),
  );
  const latestKey = latest?.key;
  const notify = latest && dismissed !== latest.key && !detail;
  const open = (signal?: Signal, market?: Market) =>
    setDetail({
      signal,
      market,
      rows,
      local: !!scan,
      ai,
      end: scan ? asOf : end,
      intervalSeconds: scan?.intervalSeconds,
      explanation: signal && (scan ? scan.explanations?.[signal.key] : recordedNote(signal.key)),
    });
  useEffect(() => {
    if (local && !scan) setDetail(null);
  }, [local, scan]);
  function advance() {
    setTick((t) => (t === lastStep ? start : t + 1));
    setPage(0);
    setDismissed("");
  }
  useEffect(() => {
    if (detail || local !== false) return;
    const timer = setInterval(advance, 8000);
    return () => clearInterval(timer);
  }, [detail, local]);
  useEffect(() => {
    if (!latestKey) return;
    const timer = setTimeout(() => setDismissed(latestKey), 6500);
    return () => clearTimeout(timer);
  }, [latestKey]);
  return (
    <main className="insights">
      <header>
        <span className="brand">
          <EdgeForagerMark />
          EdgeForager
        </span>
        <h1>Market insights</h1>
        {(available || local) && (
          <div className="sourceSwitch" role="group" aria-label="Data source">
            <button aria-pressed={!local} onClick={() => switchMode(false)}>
              Simulated
            </button>
            <button aria-pressed={local} disabled={!available} onClick={() => switchMode(true)}>
              Live
            </button>
          </div>
        )}
        {local ? (
          <CurrentTime />
        ) : (
          <time dateTime={new Date(tick * 300000).toISOString()}>
            {!available && <span>Simulated</span>}
            {clock(tick)} UTC
          </time>
        )}
      </header>
      {message && scan && (
        <p className="notice" role="status">
          {message}
        </p>
      )}
      {local !== false && !scan ? (
        <p className="waiting" role="status">
          {message || "Loading live readings…"}
        </p>
      ) : (
        <div className="workspace">
          <div className="heading marketsTitle">
            <h2>Markets</h2>
            <span className="count">{rows.length}</span>
            <div className="grow" />
            <small>24h change</small>
          </div>
          <div className="heading middle" data-status={status}>
            {scan?.attention ? (
              <div className="reviewTabs" role="group" aria-label="Review results">
                {["AI alerts", "Watch", "Rules"].map((v) => (
                  <button
                    key={v}
                    aria-pressed={view === v}
                    onClick={() => {
                      setView(v);
                      setPage(0);
                      setNewest(false);
                    }}
                  >
                    {v}
                  </button>
                ))}
              </div>
            ) : (
              <button className="review" onClick={() => open()}>
                <img src="/mo.png" width={49} height={49} alt="Mo" />
                {result.candidates.length} checked <ArrowRight size={14} />
                {result.reviews.length} qualified
              </button>
            )}
          </div>
          <div className="heading feedTitle">
            <Bell size={18} />
            <h2>{ai && view === "Watch" ? "On watch" : "Alerts"}</h2>
            <span className="count">{ranked.length}</span>
            {scan && <small>{fresh} recent</small>}
            <div className="grow" />
            <label className="sortOrder" title="Sort alerts">
              <ListFilter size={15} aria-hidden="true" />
              <select
                aria-label="Alert order"
                value={newest ? "Newest" : "Priority"}
                onChange={(e) => {
                  setNewest(e.target.value === "Newest");
                  setPage(0);
                }}
              >
                <option>Priority</option>
                <option>Newest</option>
              </select>
            </label>
            {pages > 1 && (
              <div className="alertPages" role="group" aria-label={`Alert page ${at + 1} of ${pages}`}>
                <button
                  aria-label="Previous alerts"
                  title="Previous alerts"
                  onClick={() => setPage(at - 1)}
                  disabled={!at}
                >
                  <ChevronUp size={17} />
                </button>
                <button
                  aria-label="More alerts"
                  title="More alerts"
                  onClick={() => setPage(at + 1)}
                  disabled={at === pages - 1}
                >
                  <ChevronDown size={17} />
                </button>
              </div>
            )}
          </div>
          <button className="mobileSwitch" onClick={() => setList(!list)}>
            {list ? "See alerts" : "See all markets"}
            {list ? <ChevronUp size={15} /> : <ChevronDown size={15} />}
          </button>
          <aside aria-label="Markets" className={"marketlist" + (list ? " expanded" : "")}>
            {slots(rows).map((id) => {
              const m = rows.find((r) => r.id === id);
              return m ? (
                <MarketRow m={m} key={id} end={scan ? asOf : end} show={() => open(undefined, m)} />
              ) : (
                <h3 key={id}>{id === "Energy" ? "Energy futures" : id}</h3>
              );
            })}
          </aside>
          {visible.length ? <Connections rows={rows} signals={visible} /> : <ObservedPairs rows={rows} />}
          <section className="feed" aria-label={ai ? view : "Verified alerts"}>
            {visible.map((s) => (
              <Card
                key={s.key}
                s={s}
                show={() => {
                  setDismissed(s.key);
                  open(s);
                }}
              />
            ))}
            {!visible.length && (
              <div className="quiet">
                <ShieldCheck size={26} />
                <h2>{ai ? "Nothing flagged" : "No verified alerts"}</h2>
                <p>
                  {ai
                    ? "The reviewer has no findings in this view. See Rules for the original checks."
                    : scan?.status === "paused"
                      ? "Scanning is paused."
                      : result.candidates.length
                        ? "No signals met all the rules."
                        : "No readings crossed the thresholds."}
                </p>
              </div>
            )}
          </section>
          <footer>
            <span>{scan ? status + " · Quotes may lag" : "Simulated data · Recorded AI"}</span>
            {visible.length > 0 && (
              <span className="legend">
                <span className="gain">Up</span>
                <span className="loss">Down</span>
                <span className="volume">Volume</span>
                {!scan && <span className="spread">Spread</span>}
                <span className="correlation">Correlation</span>
                {!scan && <span className="news">News context</span>}
              </span>
            )}
            <button onClick={() => open()}>
              How it works <ArrowRight size={14} />
            </button>
          </footer>
        </div>
      )}
      {detail && (!local || scan) && <Evidence detail={detail} close={() => setDetail(null)} />}
      <div aria-live="polite">
        {notify && (
          <div className="toast" style={colour(latest)}>
            <button
              onClick={() => {
                setDismissed(latest.key);
                open(latest);
              }}
            >
              <Bell size={17} />
              {describe(latest)[0]}
              <ArrowRight size={16} />
            </button>
            <button aria-label="Dismiss alert" onClick={() => setDismissed(latest.key)}>
              <X size={16} />
            </button>
          </div>
        )}
      </div>
    </main>
  );
}
