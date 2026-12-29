#!/usr/bin/env node
// Run a quotes mandate or reproduce a frozen window without a server or model.
import { execFile } from "node:child_process";
import { readFile, writeFile, rename } from "node:fs/promises";
import { parseArgs, promisify } from "node:util";
import { setTimeout as sleep } from "node:timers/promises";
import { evaluate, ruleVersion, sourceSymbol } from "./rules.ts";
import { completedBars, market, step, validate } from "./market-data.mjs";
import { digest, explainer, facts, fingerprint, acceptedText } from "./explain.mjs";

const string = { type: "string" };
const { values: opt } = parseArgs({
  options: {
    mandate: string,
    installed: string,
    replay: string,
    out: string,
    model: string,
    url: string,
    "review-history": { type: "boolean" },
    watch: { type: "boolean" },
    help: { type: "boolean" },
  },
});
const usage =
  "node market-alerts/run.mjs (--mandate TEMPLATE | --installed NAME_OR_ID | --replay SNAPSHOT) [--watch] [--review-history] [--out FILE] [--model NAME [--url LOCAL_ENDPOINT]]";
if (opt.help) {
  console.log(usage);
  process.exit(0);
}
if (
  [opt.mandate, opt.installed, opt.replay].filter(Boolean).length !== 1 ||
  (opt.watch && opt.replay) ||
  (opt.url && !opt.model)
)
  throw Error(usage);
const generate = opt.model && explainer(opt.url || "http://127.0.0.1:18291/v1/chat/completions", opt.model);
const json = async (path) => JSON.parse(await readFile(path, "utf8"));
const cli = async (...args) =>
  JSON.parse(
    (await promisify(execFile)(process.env.EDGEFORAGER_BIN || "edgeforager", args, { timeout: 15000 }))
      .stdout,
  );

async function plan() {
  if (opt.replay) {
    const { end, rows, universe, intervalSeconds, version } = await json(opt.replay);
    if (version !== ruleVersion || !Number.isSafeInteger(end) || end > Math.floor(Date.now() / step))
      throw Error("Incompatible replay version or cutoff");
    return { end, rows, universe, intervalSeconds };
  }
  let feeds,
    intervalSeconds,
    paused = false;
  if (opt.installed) {
    if (!process.env.EDGEFORAGER_HOME) throw Error("Set EDGEFORAGER_HOME to the mandate profile directory");
    const list = await json(process.env.EDGEFORAGER_HOME + "/mandates.json");
    const matches = list.filter((m) => m.id === opt.installed || m.name === opt.installed);
    if (matches.length !== 1) throw Error("Select one installed mandate by name or ID");
    const entry = matches[0];
    paused = !entry.enabled;
    feeds = entry.settings;
    intervalSeconds = feeds.interval;
  } else {
    const { template } = await cli("mandates", "preview", opt.mandate, "--json");
    feeds = template.feeds;
    if (feeds.kind !== "quotes") throw Error("Choose a quotes mandate");
    intervalSeconds = template.interval_seconds;
  }
  return { universe: [...(feeds.commodities ?? []), ...(feeds.stocks ?? [])], intervalSeconds, paused };
}

async function collect(markets, end) {
  const rows = [];
  for (const m of markets) {
    const symbol = sourceSymbol(m);
    const history = opt["review-history"] && m.group !== "Crypto";
    try {
      const data = await cli(
        "sources",
        "signal",
        "yahoo",
        "get_history",
        "--params",
        JSON.stringify({ symbol, period: history ? "1mo" : "5d", interval: "5m", include_volume: true }),
        "--max-items",
        "1000",
      );
      const bars = completedBars(m, data, end, history);
      if (bars.length) rows.push({ id: m.id, bars });
    } catch {
      console.error(symbol, "unavailable");
    }
  }
  if (!rows.length) throw Error("No recent EdgeForager readings");
  return rows;
}

async function save(data) {
  if (!opt.out) return console.log(JSON.stringify(data));
  const tmp = opt.out + "." + process.pid + ".tmp";
  await writeFile(tmp, JSON.stringify(data), { mode: 0o600, flag: "wx" });
  await rename(tmp, opt.out);
}

let priorNotes;
async function scan(config) {
  const { universe, intervalSeconds, paused } = config;
  const markets = universe.map(market);
  if (!markets.length || new Set(markets.map((m) => m.id)).size !== markets.length)
    throw Error("Choose distinct quote symbols");
  const end = config.end ?? Math.floor(Date.now() / step);
  const rows = paused ? [] : opt.replay ? config.rows : await collect(markets, end);
  validate(rows, markets, end);
  const { candidates, verified, reviews, alerts } = evaluate(rows, end);
  const explanations = {};
  const result = {
    version: ruleVersion,
    intervalSeconds,
    universe,
    end,
    rows,
    missing: markets.filter((m) => !rows.some((r) => r.id === m.id)).map(sourceSymbol),
    candidates: candidates.length,
    reviewed: verified.length,
    reviews,
    alerts,
    alertHash: digest(alerts),
    explanations,
    status: paused ? "paused" : "complete",
  };
  const cached =
    generate && opt.out && !opt.replay ? (await json(opt.out).catch(() => null))?.explanations : priorNotes;
  const pending = [];
  for (const card of alerts) {
    const note = cached?.[card.key];
    const fallback = { text: facts(card, rows).join(" ") };
    if (
      generate &&
      note?.fingerprint === fingerprint(opt.model, card, rows) &&
      ((note.model === opt.model && acceptedText(note.text, card)) ||
        (!note.model && note.text === fallback.text))
    ) {
      explanations[card.key] = note;
    } else {
      explanations[card.key] = fallback;
      if (generate) pending.push(card);
    }
  }
  async function publish() {
    if (opt.installed && digest(await plan()) !== digest(config)) throw Error("Mandate changed during scan");
    await save(result);
  }
  if (pending.length) {
    if (opt.out || opt.watch) await publish();
    for (const card of pending) {
      try {
        const note = await generate(card, rows);
        if (note) explanations[card.key] = note;
        else explanations[card.key].fingerprint = fingerprint(opt.model, card, rows);
      } catch (err) {
        console.error("Local model unavailable, retaining rule explanations.", err.message);
        break;
      }
    }
  }
  await publish();
  if (opt.watch && !opt.out) priorNotes = explanations;
  console.error(
    new Date(end * step).toISOString(),
    result.status,
    rows.length,
    "markets,",
    candidates.length,
    "candidates,",
    reviews.length,
    "qualified,",
    alerts.length,
    "alerts,",
    Object.values(explanations).filter((e) => e.model).length,
    "AI explanations,",
    result.alertHash,
  );
}

do {
  let period = 60000;
  try {
    const config = await plan();
    const seconds = config.intervalSeconds;
    if (!Number.isInteger(seconds) || seconds < 60 || seconds > 86400)
      throw Error("Invalid mandate interval");
    period = seconds * 1000;
    await scan(config);
  } catch (err) {
    if (!opt.watch) throw err;
    console.error(err.message);
  }
  if (opt.watch) await sleep(period - ((Date.now() - 15000) % period));
} while (opt.watch);
