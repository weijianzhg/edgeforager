import { test } from "node:test";
import assert from "node:assert/strict";
import { completedBars, step, evidenceFor } from "./market-data.mjs";
const start = Date.parse("2026-12-29T20:40:00Z") / step;
const btc = { id: "BTC", group: "Crypto" },
  gold = { id: "GC", group: "Metals" };
const silver = { id: "SI", group: "Metals" },
  stock = { id: "NVDA", group: "Stocks" };

const time = (t) => new Date(t * step).toISOString();
const prices = { [time(start - 1)]: 60, [time(start)]: 61, [time(start + 0.25)]: 62 };
const data = {
  prices,
  symbol: "GC=F",
  volumes: { [time(start - 1)]: 200 },
  market_time: start * 300 + 20,
};

test("rejects a partial bar on a delayed feed and labels completed bars by close", () => {
  assert.deepEqual(completedBars(gold, data, start + 2), [{ p: 60, volume: 200, t: start }]);
  assert.deepEqual(completedBars(gold, data, start + 288), []);
  assert.throws(() => completedBars(silver, data, start));
});
test("filters closed US bars and excludes unreliable crypto volumes", () => {
  const bar = completedBars(btc, { ...data, symbol: "BTC-USD" }, start)[0];
  assert.equal(bar.volume, undefined);
  const afterClose = start + 4;
  assert.deepEqual(
    completedBars(
      stock,
      {
        ...data,
        symbol: "NVDA",
        prices: { [time(afterClose)]: 12 },
        market_time: (afterClose + 1) * 300,
      },
      afterClose + 2,
    ),
    [],
  );
});
test("a verifier cannot receive incomplete points or later quotes", () => {
  const s = { id: "GC", t: start, kind: "Price" };
  const row = {
    id: "GC",
    bars: [
      { t: start - 1, p: 60 },
      { t: start, p: 63 },
      { t: start + 1, p: 64 },
    ],
  };
  assert.deepEqual(evidenceFor(s, [row])[0].prices, [60, 63]);
  assert.throws(() => evidenceFor({ ...s, t: start - 1 }, [row]));
});

test("a paired alert supplies the complete price horizon for each market", () => {
  const bars = Array.from({ length: 26 }, (_, i) => ({ t: start - 24 + i, p: 50 + i }));
  const rows = ["LLY", "PFE"].map((id) => ({ id, bars }));
  const s = { id: "LLY", pair: "PFE", t: start, kind: "Joint move" };
  for (const minutes of [5, 15, 60]) {
    const readings = evidenceFor({ ...s, minutes }, rows);
    assert.equal(readings.length, 2);
    for (const r of readings) {
      assert.equal(r.prices.length, 1 + minutes / 5);
      assert.equal(r.firstUTC, time(start - minutes / 5));
      assert.equal(r.prices.at(-1), 74);
    }
  }
  const corr = { ...s, kind: "Correlation", transition: "breaking" };
  assert.deepEqual(
    evidenceFor(corr, rows).map((r) => r.prices.length),
    [25, 25],
  );
  assert.throws(() => evidenceFor(corr, [rows[0], { ...rows[1], bars: bars.slice(1) }]));
});
