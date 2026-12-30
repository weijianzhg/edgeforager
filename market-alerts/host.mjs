// Embedded offline worker. The Rust host owns all model calls and supplies
// requests on stdin. No network access or model credentials cross here.
import { json } from "node:stream/consumers";
import { applyMarket, parsePlan, prepareMarket, preparePlan } from "./review.mjs";

async function run() {
  const { mode, before, scan, history, responses, draft } = await json(process.stdin);
  if (mode === "plan") return preparePlan({ scan });
  if (mode === "parse_plan") return parsePlan(draft);
  if (mode === "prepare") return prepareMarket({ before, scan, history });
  if (mode === "apply") return applyMarket({ before, scan, history, responses });
  throw Error("Unknown worker mode");
}

run()
  .then((result) => console.log(JSON.stringify(result)))
  .catch(() => {
    process.exitCode = 1;
  });
