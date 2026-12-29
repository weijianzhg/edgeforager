// Embedded entry point. The Rust host supplies the private request on stdin.
// Keep network access opt-in. The ordinary replay and rule path work offline.
import { readFileSync } from "node:fs";
import { assess, localReviewer } from "./review.mjs";
import { changes } from "../market-alerts/telegram.mjs";
import { reviewMarket } from "../market-alerts/review.mjs";

async function run(input) {
  if (!input.reviewer) return changes(input.before, input.scan);
  const ask = localReviewer(input.reviewer.model, input.reviewer.url);
  return input.scan ? reviewMarket(input, ask) : assess(input.mandate, input.evidence, ask);
}

run(JSON.parse(readFileSync(0, "utf8")))
  .then((result) => console.log(JSON.stringify(result)))
  .catch(() => {
    process.exitCode = 1;
  });
