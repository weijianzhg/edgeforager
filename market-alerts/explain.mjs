import { createHash } from "node:crypto";
import { facts } from "./facts.mjs";
export { facts };

export const digest = (value) => createHash("sha256").update(JSON.stringify(value)).digest("hex");

const instructions = `Explain why a market observer might want to inspect this alert. Write a single short sentence in plain English. Explain what makes this unusual relative to its baseline, or what limits the interpretation. For volume, specify the prior hour explicitly. Mention simultaneous spikes only when stated. For price moves focus on direction and confirmation. Never speculate about events, pressure or common drivers. Use only the supplied facts. Lead with the most distinctive observation and its significance. Avoid advice, predictions, causes, outside information or claims about market participants. Do not introduce any context beyond these facts. Do not give numbers, symbols or tickers. Avoid jargon. Do not infer trading direction from volume or call overlapping windows independent. Maximum 24 words. Return only the sentence.`;

export function acceptedText(text, card) {
  if (
    typeof text !== "string" ||
    text.length < 25 ||
    text.length > 210 ||
    text.split(/\s+/).length > 24 ||
    /[\d%×<>\n\r$]/.test(text) ||
    /\b(missing|hourly increase|events?|shared|cause|escalating|drivers?|stress|pressure|underlying|coordinated|record|unprecedented|sustained|unique|independently|stock|buy|sell|shorting|trade now|will|caused|triggered by|due to|guarantee|insiders?|investors|institutional|news|thin|liquidity|twice|three|four|five|six|seven|eight|nine|ten|hundred)\b/i.test(
      text,
    )
  )
    return false;
  if (
    card.kind === "Volume" &&
    !card.otherVolume &&
    /simultaneously|same time/i.test(text) &&
    !/earlier/i.test(text)
  )
    return false;
  const windows = card.windows ?? [card];
  if (/\bvolume\b/i.test(text) && !windows.some((w) => w.volume)) return false;
  if (/\bspread\b/i.test(text) && !windows.some((w) => w.spread)) return false;
  if (card.kind === "Volume" && !/\bhour\b/i.test(text)) return false;
  if (card.kind === "Volume" && /\b(price|prices|bullish|bearish|selling|buying)\b/i.test(text)) return false;
  return true;
}

const concise =
  "Rewrite the most informative observation as one factual sentence under sixteen words explaining why it stands out. For volume, explicitly compare with the prior hour. For a price change, mention any paired move or volume confirmation. No numbers, speculation, causes, advice or forecasts. Return only the sentence.";

export function fingerprint(model, card, rows) {
  return digest([model, instructions, concise, card, facts(card, rows).join(" ")]);
}

export function explainer(url, model) {
  const endpoint = new URL(url);
  if (!["localhost", "127.0.0.1", "[::1]"].includes(endpoint.hostname) || endpoint.protocol !== "http:")
    throw Error("Use a loopback HTTP model endpoint");
  return async (card, rows) => {
    const content = facts(card, rows).join(" ");
    for (const prompt of [instructions, concise]) {
      const response = await fetch(endpoint, {
        method: "POST",
        redirect: "error",
        signal: AbortSignal.timeout(15000),
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          model,
          temperature: 0,
          seed: 42,
          max_tokens: 96,
          messages: [
            { role: "system", content: prompt },
            { role: "user", content },
          ],
        }),
      });
      if (!response.ok) throw Error("Local explanation failed " + response.status);
      const choice = (await response.json()).choices[0];
      const text = choice.message.content?.trim();
      if (choice.finish_reason !== "stop" || !acceptedText(text, card)) continue;
      return { fingerprint: fingerprint(model, card, rows), model, text };
    }
    return null;
  };
}
