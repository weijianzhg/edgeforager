import { episodes, factText, subjects } from "../review.mjs";
import type { Scan, Signal } from "./monitor";

export type Fact = { subject: string; field: string; value: string | number | boolean | number[] };
export type ReviewScan = {
  t: number;
  alert: Fact[][];
  watch: Fact[][];
  rejected: number;
  invalid: number;
  reviewed: number;
};

export function attentionCards(scan: Scan, watching: boolean, now: number): Signal[] {
  const readings = scan.attention?.scans?.filter((r) => r.t > now - 288 && r.t <= scan.end) ?? [];
  const selected = watching ? readings.map((r) => ({ ...r, alert: r.watch })) : readings;
  return episodes(selected).flatMap(
    ({
      key,
      t,
      first,
      facts,
      rank,
    }: {
      key: string;
      t: number;
      first: number;
      facts: Fact[];
      rank: number;
    }) => {
      const ids = subjects(facts);
      if (!ids.every((id: string) => scan.rows.find((m) => m.id === id)?.bars.some((b) => b.t === t)))
        return [];
      const labels = facts.map((f) => factText(f).join(" "));
      const context = facts.map((f) => {
        const bar = scan.rows.find((m) => m.id === f.subject)?.bars.find((b) => b.t === t);
        if (f.field === "slot" && bar?.slot)
          return (
            f.subject +
            " traded " +
            bar.volume?.toLocaleString("en-US") +
            " vs a median of " +
            bar.slot.median.toLocaleString("en-US") +
            " in this five-minute slot across " +
            bar.slot.count +
            " earlier sessions."
          );
        if (f.field === "hour")
          return f.subject + " volume was " + f.value + "× its five-minute average over the prior hour.";
        if (f.field.startsWith("corr_"))
          return "Hourly return correlation for " + labels[facts.indexOf(f)] + ".";
        return factText(f).join(" ") + ".";
      });
      return [
        {
          key,
          t,
          id: facts[0].subject,
          move: 0,
          kind: watching ? "Watch" : "AI alert",
          attention: { facts, ids, first, rank, context: context.join(" "), labels },
        } as Signal,
      ];
    },
  );
}
