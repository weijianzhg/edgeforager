import assert from "node:assert/strict";
import test from "node:test";
import { facts } from "../explain.mjs";
import { start, lastStep, sample, evaluate } from "./monitor.ts";
import { draft, readNote } from "./record.mjs";
import recording from "./notes.json" with { type: "json" };

test("recorded explanations match all verified groups throughout the replay", () => {
  const used = new Set();
  for (let t = start; t <= lastStep; t++) {
    const rows = sample(t);
    assert.equal(rows.length, 22);
    const { alerts } = evaluate(rows, t);
    assert.ok(alerts.length >= 4);
    for (const card of alerts) {
      const note = recording.notes[card.key];
      assert.ok(note?.text, card.key);
      assert.deepEqual(note.evidence, facts(card, rows), card.key);
      used.add(card.key);
    }
  }
  assert.deepEqual(used, new Set(Object.keys(recording.notes)));
});
test("first scan connects gold and silver with their volume and overlapping price evidence", () => {
  const { alerts } = evaluate(sample(start + 1), start + 1);
  const first = alerts[0];
  assert.equal(first.id, "GC");
  assert.equal(first.pair, "SI");
  assert.ok(first.windows.some((w) => w.volume));
  assert.deepEqual(
    first.windows.map((w) => w.minutes ?? 5).sort((a, b) => a - b),
    [5, 15, 60],
  );
});

test("recording produces a review draft using only locally computed keys and evidence", async () => {
  const text = "Gold and silver rose together.";
  const output = await draft(async () =>
    Response.json({ choices: [{ message: { content: text } }], model: "foreign", notes: { other: {} } }),
  );
  assert.equal(output.model, recording.model);
  assert.deepEqual(Object.keys(output.notes), Object.keys(recording.notes));
  for (const [key, note] of Object.entries(output.notes)) {
    assert.deepEqual(note, { evidence: recording.notes[key].evidence, text });
    assert.equal(
      await readNote(Response.json({ choices: [{ message: { content: recording.notes[key].text } }] })),
      recording.notes[key].text,
    );
  }
});

test("rejects invalid, oversized or unsafe model output before preview", async () => {
  for (const content of [
    null,
    {},
    42,
    "",
    "A\nline.",
    "A\x1b[2J.",
    "Price\u202e text.",
    "<img>.",
    "A".repeat(281) + ".",
    "word ".repeat(33) + ".",
  ]) {
    await assert.rejects(readNote(Response.json({ choices: [{ message: { content } }] })), /plain-text/);
  }
  await assert.rejects(readNote(new Response("x".repeat(65537))), /Oversized/);
  await assert.rejects(readNote(new Response("{}", { status: 503 })), /failed/);
  await assert.rejects(readNote(new Response("{")), SyntaxError);
});

import { attentionCards } from "./attention.ts";

test("AI alerts and Watch distinguish recent activity from time-of-day volume", () => {
  const facts = [
    { subject: "NG", field: "p5", value: 0.108 },
    { subject: "NG", field: "hour", value: 0.498 },
    { subject: "NG", field: "slot", value: 1.781 },
    { subject: "CL", field: "corr_NG", value: [-0.232, -0.262] },
  ];
  const scan = {
    end: 10,
    rows: [
      { id: "NG", bars: [{ t: 10, volume: 1781, slot: { median: 1000, count: 7 } }] },
      { id: "CL", bars: [{ t: 10 }] },
    ],
    attention: { scans: [{ t: 10, alert: [facts], watch: [facts] }] },
  };
  for (const watch of [true, false]) {
    const [{ attention }] = attentionCards(scan, watch, 10);
    const [price, hour, slot, corr] = attention.context;
    assert.match(price.readings[0], /NG \+0.108% over 5 minutes/);
    assert.match(hour.readings[0], /50.2% below/);
    assert.match(hour.guide, /mean of the previous 12/);
    assert.match(slot.readings[0], /78.1% above.*1,781 vs 1,000.*7 prior sessions/);
    assert.match(slot.guide, /UTC.*median/);
    assert.match(corr.readings[0], /-0.232 → -0.262 · stronger link/);
    assert.match(corr.guide, /12 matched five-minute returns/);
    assert.match(attention.labels[1], /5m volume vs prior hour’s 5m mean/);
    assert.match(attention.labels[2], /same UTC interval median/);
    assert.match(attention.labels[3], /return correlation.*prior hour → latest hour/);
  }
});

test("weaker correlation and a baseline reading keep their original values", () => {
  const facts = [
    { subject: "LLY", field: "corr_PFE", value: [0.631, 0.09] },
    { subject: "LLY", field: "hour", value: 1 },
  ];
  const scan = {
    end: 10,
    rows: ["LLY", "PFE"].map((id) => ({ id, bars: [{ t: 10 }] })),
    attention: {
      scans: [
        {
          t: 10,
          alert: [facts],
          alertNotes: [
            {
              headline: "LLY decouples from PFE",
              commentary: "Hourly return link faded sharply while volume stayed right at baseline.",
            },
          ],
        },
      ],
    },
  };
  const card = attentionCards(scan, false, 10)[0];
  const [corr, hour] = card.attention.context;
  assert.match(corr.readings[0], /0.631 → 0.09 · weaker link/);
  assert.equal(hour.readings[0], "LLY 1× (at baseline)");
  assert.equal(card.attention.headline, "LLY decouples from PFE");
  assert.match(card.attention.commentary, /faded sharply/);
});
