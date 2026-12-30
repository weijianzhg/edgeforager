// The watcher supplies only two validated public snapshots. No prompts,
// model text, contact information, mocked prices or network calls.
import { evaluate, newAlert, ruleVersion } from "./rules.ts";
import { describe, liveRows, clock } from "./ui/monitor.ts";

function evaluateScan(scan) {
  if (scan.version !== ruleVersion) throw Error("Unknown scan version");
  const rows = liveRows(scan);
  return { ...evaluate(rows, scan.end), rows };
}

export function changes(before, scan) {
  const previous = evaluateScan(before);
  const current = evaluateScan(scan);
  const seen = new Set(previous.reviews.map((r) => r.key));
  const oldCloses = new Map(previous.rows.map((r) => [r.id, r.bars.at(-1)?.t]));
  const fresh = current.alerts.filter((s) => {
    if (!newAlert([s], seen, scan.end)) return false;
    // Treat newly restored instruments as baselines. A moving 24h cutoff
    // or a correction to a past close must not generate a new notification.
    return (s.windows ?? [s]).some((w) => {
      const closes = (w.pair ? [w.id, w.pair] : [w.id]).map((id) => oldCloses.get(id));
      return closes.every(Number.isInteger) && closes.some((t) => t < w.t);
    });
  });
  return {
    total: current.alerts.length,
    items: fresh.map((s) => {
      const [title, body] = describe(s);
      return { key: s.key, t: s.t, line: clock(s.t) + " UTC · " + title + "\n" + body.trim() };
    }),
  };
}
