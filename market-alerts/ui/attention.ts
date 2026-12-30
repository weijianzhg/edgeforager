import { correlationShift, episodes, factText, subjects, volumeDifference } from "../review.mjs";
import type { Scan, Signal } from "./monitor";

export type Fact = { subject: string; field: string; value: string | number | boolean | number[] };
export type ReviewNote = { headline?: string; message?: string; commentary?: string };
export type ReviewScan = {
  t: number;
  alert: Fact[][];
  watch: Fact[][];
  alertNotes?: ReviewNote[];
  watchNotes?: ReviewNote[];
  invalid: number;
  reviewed: number;
};

export function attentionCards(scan: Scan, watching: boolean, now: number): Signal[] {
  const readings = scan.attention?.scans?.filter((r) => r.t > now - 288 && r.t <= scan.end) ?? [];
  const selected = watching
    ? readings.map((r) => ({ ...r, alert: r.watch, alertNotes: r.watchNotes }))
    : readings;
  return episodes(selected).flatMap(
    ({
      key,
      t,
      first,
      facts,
      rank,
      note,
    }: {
      key: string;
      t: number;
      first: number;
      facts: Fact[];
      rank: number;
      note?: ReviewNote;
    }) => {
      const ids = subjects(facts);
      if (!ids.every((id: string) => scan.rows.find((m) => m.id === id)?.bars.some((b) => b.t === t)))
        return [];
      const labels = facts.map((f) => factText(f).join(" "));
      const context = explainReadings(facts, scan, t);
      return [
        {
          key,
          t,
          id: facts[0].subject,
          move: 0,
          kind: watching ? "Watch" : "AI alert",
          attention: {
            facts,
            ids,
            first,
            rank,
            context,
            labels,
            ...(note?.headline ? { headline: note.headline } : {}),
            ...((note?.message ?? note?.commentary) ? { commentary: note?.message ?? note?.commentary } : {}),
          },
        } as Signal,
      ];
    },
  );
}

function explainReadings(facts: Fact[], scan: Scan, t: number) {
  const groups = new Map<string, { title: string; readings: string[]; guide: string }>();
  function add(title: string, reading: string, guide: string) {
    if (!groups.has(title)) groups.set(title, { title, readings: [], guide });
    groups.get(title)!.readings.push(reading);
  }
  for (const f of facts) {
    const { subject, field, value } = f;
    const [, display] = factText(f);
    if (/^p(5|15|60)$/.test(field)) {
      add("Price change", subject + " " + display + " over " + field.slice(1) + " minutes",
        "Each change compares the latest close with an earlier close. Opposite signs can show a recent pullback or rebound within a longer move. The windows overlap.");
    } else if (field === "hour" || field === "slot") {
      const bar = scan.rows.find((m) => m.id === subject)?.bars.find((b) => b.t === t);
      const difference = volumeDifference(value);
      const details = field === "slot" && bar?.slot && bar.volume != null
        ? " · " + bar.volume.toLocaleString("en-US") + " vs " + bar.slot.median.toLocaleString("en-US") +
          " across " + bar.slot.count + " prior sessions" : "";
      const reading = subject + " " + display + " (" + difference + ")" + details;
      if (field === "hour")
        add("Volume vs recent activity", reading,
          "The latest five-minute volume is compared with the mean of the previous 12 five-minute intervals. This shows how busy trading is relative to the last hour.");
      else
        add("Volume vs this time of day", reading,
          "The same five-minute UTC interval in prior sessions supplies the median. This helps distinguish unusual activity from a routinely busy period.");
    } else if (field.startsWith("corr_") && Array.isArray(value)) {
      const shift = correlationShift(value);
      add("Return correlation", subject + " / " + field.slice(5) + " " + display + " · " + shift,
        "Prior hour → latest hour. Near +1, returns tend to move together. Near −1, they move oppositely. Near zero, there is little linear association. Each hour uses only 12 matched five-minute returns, so the relationship can change quickly.");
    } else {
      const guides: Record<string, string> = {
        price: "The latest completed five-minute closing price anchors the percentage changes.",
        vol: "The amount traded in the latest five minutes measures activity alone. It cannot tell you which way prices moved.",
        spread: "The gap between the best bid and ask is measured in basis points. A wider gap can make immediate execution more expensive.",
        days: "This counts prior sessions in the same-time median. Fewer observations make the comparison less reliable.",
        group: "The market group helps identify related instruments.",
        firstBar: "Activity can change sharply when a trading session starts.",
        session: "The scheduled state after this interval helps identify breaks in trading.",
        toBoundary: "Time until the next scheduled session change helps put activity around opens and closes in context.",
      };
      const [label, reading] = factText(f);
      add(label.slice(subject.length + 1), subject + " " + reading, guides[field] ?? "");
    }
  }
  return [...groups.values()];
}
