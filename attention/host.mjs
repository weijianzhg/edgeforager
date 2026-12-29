// Embedded entry point. The Rust host supplies the private request on stdin.
// Keep network access opt-in. The ordinary replay and rule path work offline.
import { json } from "node:stream/consumers";
import { assess, localReviewer } from "./review.mjs";
import { changes } from "../market-alerts/telegram.mjs";
import { reviewMarket } from "../market-alerts/review.mjs";

async function run() {
  const { before, scan, history, mandate, evidence } = await json(process.stdin);
  const model = process.env.EDGEFORAGER_REVIEW_MODEL;
  if (model === undefined) return changes(before, scan);
  const ask = localReviewer(model, process.env.EDGEFORAGER_REVIEW_URL);
  if (scan) return reviewMarket({ before, scan, history, mandate }, ask);
  const { asOfUTC, rows } = evidence;
  return assess(mandate, { asOfUTC, rows }, ask);
}

run()
  .then((result) => console.log(JSON.stringify(result)))
  .catch(() => {
    process.exitCode = 1;
  });
