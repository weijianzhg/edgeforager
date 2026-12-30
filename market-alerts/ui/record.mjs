// Maintainer-only capture. Never looks at a local profile or a live snapshot.

import { facts } from "../explain.mjs";
import { start, lastStep, sample, evaluate, markets } from "./monitor.ts";
const model = "Qwen4-35B-A3B";
const name = (id) => markets.find((m) => m.id === id)?.name;
// Treat a loopback service as untrusted. Bound the decoded body even for
// compressed or chunked responses, and accept only short, single-line prose.
export async function readNote(response) {
  if (!response.ok || !response.body) throw Error("Model request failed: " + response.status);
  const chunks = [];
  let bytes = 0;
  for await (const chunk of response.body) {
    bytes += chunk.length;
    if (bytes > 65536) throw Error("Oversized model response");
    chunks.push(chunk);
  }
  const content = JSON.parse(Buffer.concat(chunks).toString("utf8"))?.choices?.[0]?.message?.content;
  if (
    typeof content !== "string" ||
    !/^[A-Za-z][A-Za-z .,‘’'–-]{1,278}\.$/u.test(content) ||
    content.split(/ +/).length > 32
  )
    throw Error("Expected a brief plain-text explanation");
  return content;
}

export async function draft(request = fetch) {
  const notes = {};
  for (let t = start; t <= lastStep; t++) {
    const rows = sample(t);
    for (const card of evaluate(rows, t).alerts) {
      const evidence = facts(card, rows);
      if (notes[card.key]) {
        if (JSON.stringify(notes[card.key].evidence) !== JSON.stringify(evidence))
          throw Error("A changed explanation needs a new recording.");
        continue;
      }
      const subject = [name(card.id), name(card.pair)]
        .filter(Boolean)
        .join(" and ")
        .replace("and Natural gas", "and natural gas")
        .replace("and Silver", "and silver");
      const hint =
        card.kind === "Spread"
          ? "The gap between the best bid and ask is wider than usual. Do not refer to liquidity or possible reasons."
          : card.kind === "Correlation"
            ? "The comparison covers just two adjacent hours. Highlight the transition."
            : card.kind === "Volume"
              ? "A volume spike alone cannot tell us whether the price rose or fell."
              : "The overlapping intervals can include the same price change. " +
                (evidence.some((x) => x.includes("volume"))
                  ? name(card.id) + " had a volume spike relative to its own prior hour."
                  : "Only discuss the price change.");
      const response = await request("http://127.0.0.1:18291/v1/chat/completions", {
        method: "POST",
        redirect: "error",
        signal: AbortSignal.timeout(30000),
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          model,
          temperature: 0,
          seed: 42,
          max_tokens: 110,
          messages: [
            {
              role: "system",
              content:
                "Summarize the given facts as two brief sentences for a market dashboard. Name the instruments. First describe the change. Then state the supplied limitation or comparison. Stay strictly factual, under 32 words total. Do not speculate about participants, intentions, causes, market conditions, liquidity, noise or future events. Never say suggests, signals, implies, genuine, coordinated, or rather than. Return only the text.",
            },
            { role: "user", content: subject + ". " + evidence.join(" ") + " " + hint },
          ],
        }),
      });
      notes[card.key] = { evidence, text: await readNote(response) };
    }
  }
  return { model, notes };
}

// Only a maintainer can promote reviewed wording to the bundled recording.
if (import.meta.main) console.log(JSON.stringify(await draft(), null, 2));
