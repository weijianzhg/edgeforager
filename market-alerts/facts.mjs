import { largestMove } from "./rules.ts";

export function facts(card, rows) {
  const windows = card.windows ?? [card];
  const peak = largestMove(windows);
  const observations = [];
  if (card.kind === "Correlation") {
    const transition = {
      breaking: "weakened from a strong reading",
      strengthening: "became strong",
      reversal: "reversed sign while remaining strong",
    };
    return [
      "The correlation between the two markets’ returns " +
        transition[card.transition] +
        " across adjacent hours.",
      "The sample is short and does not establish a permanent change.",
    ];
  }
  if (card.kind === "Volume") {
    const multiple = Math.max(peak.volume, peak.otherVolume ?? 0);
    observations.push(
      "Volume " +
        (multiple >= 10 ? "was an extreme outlier" : multiple >= 6 ? "rose sharply" : "was elevated") +
        " relative to the preceding hour's average.",
    );
    if (card.otherVolume) observations.push("Related markets spiked at the same time.");
    else if (windows.some((w) => w.otherVolume))
      observations.push(
        "An earlier spike coincided with a spike in a related market. The latest spike is unpaired.",
      );
    if (windows.length > 1)
      observations.push(
        peak === windows[0]
          ? "Repeated spikes, with the highest relative volume in the latest window."
          : "The latest spike is smaller relative to its prior-hour average than the earlier peak was to its own.",
      );
    if (observations.length === 1) observations.push("An isolated burst does not establish a trend.");
    const series = rows
      .find((r) => r.id === card.id)
      .bars.filter((b) => b.t <= card.t)
      .slice(-13);
    const current = series.at(-1).volume;
    if (series.length === 13 && series.slice(0, -1).every((b) => b.volume < current))
      observations.push("The latest burst exceeded every individual interval in its prior hour.");
    else if (series.length === 13 && current < series.at(-2).volume)
      observations.push("Activity eased from the immediately preceding interval.");
  } else if (card.kind === "Spread") {
    observations.push("The bid–ask spread widened relative to the preceding hour.");
  } else {
    const joint = windows.find((w) => w.pair);
    observations.push(
      joint
        ? joint.move * joint.otherMove < 0
          ? "Related markets moved in opposite directions."
          : joint.move > 0
            ? "Related markets rose together."
            : "Related markets fell together."
        : card.move > 0
          ? "A sharp price increase."
          : "A sharp price decline.",
    );
    if (windows.length > 1) observations.push("The move appears in overlapping price windows.");
    if (windows.some((w) => w.volume)) observations.push("Trading volume spiked alongside the price move.");
    if (windows.some((w) => w.spread)) observations.push("The spread widened alongside the price move.");
    if (observations.length === 1)
      observations.push("Look for additional evidence before inferring a trend.");
  }
  return observations;
}
