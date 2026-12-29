// Embedded offline worker. The Rust host owns all model calls and supplies
// requests on stdin. No network access or model credentials cross here.
import { json } from "node:stream/consumers";
import { changes } from "../market-alerts/telegram.mjs";
import { applyMarket, prepareMarket } from "../market-alerts/review.mjs";

async function run() {
  const { mode, before, scan, history, responses } = await json(process.stdin);
  if (mode === "prepare") return prepareMarket({ before, scan });
  if (mode === "apply") return applyMarket({ before, scan, history, responses });
  return changes(before, scan);
}

run()
  .then((result) => console.log(JSON.stringify(result)))
  .catch(() => {
    process.exitCode = 1;
  });
