# Reproducible market alerts

## Open the dashboard

Run `edgeforager demo` and open the address it prints. Each launch starts with 22 **Simulated** markets. Eight seconds advances the clock by five minutes. Open **Why & evidence** to pause and inspect the readings and a recorded AI explanation. The replay works without setup, a model, Node or internet access.

## Switch to live readings

1. Accept both starter watches during `edgeforager setup`. Existing profiles keep their current mandates. To add the new watch manually, run `edgeforager mandates install market-insights` and enable the paused copy under **Mandates**.
2. With OpenShell connected, run `edgeforager dashboard` and choose **Start research** in **Findings**. The watch requests 22 symbols from Yahoo Finance every five minutes. Pause or enable each built-in separately. Choose **Make a copy** to change the schedule or feeds on a paused copy.
3. Choose **Open Market Insights** in Findings or use `edgeforager demo` with the same profile. Select **Live** to view the latest scan. Switch back to **Simulated** at any time. The switch never starts another scan.

Within one profile, the watcher collects each matching public plan once per turn. The local `state/watch-snapshots.sqlite3` database stores each distinct snapshot once. A Market Insights snapshot contains up to 24 hours of completed bars. Each mandate points to its own last scan. For example, a five-minute watch and an hourly watch can share the 10:00 reading. At 10:05 only the faster watch advances. At 11:00 they can share again.

A stopped watcher leaves the last snapshot on disk. The dashboard rejects expired or mismatched snapshots and marks late scans. With multiple enabled Market Insights watches, the demo uses the first one. The link in Findings opens the selected mandate.

The browser checks and groups the bars using the same rules as the replay. Live alerts appear in the dashboard with rule summaries. The browser never sends notifications or calls a model. The watcher can send [optional Telegram alerts](../docs/telegram.md#market-insights-delivery). Live quotes can lag. Keep the data private and use the simulated replay in public recordings.

## Run the scanner separately

Use Node 24 or later. The scanner runs independently of the website and uses no npm packages. For live quotes, use the matching EdgeForager build with five-minute Yahoo history and volume support. A live run requests public symbols from Yahoo through EdgeForager. Keep snapshots local.

## Start from a mandate

From the EdgeForager checkout, preview the public feeds and run one scan.

```sh
export EDGEFORAGER_BIN="$PWD/edgeforager"
"$EDGEFORAGER_BIN" mandates preview market-insights
node market-alerts/run.mjs --mandate market-insights --out alerts.json
```

For continuous monitoring, add `--watch`. To customize the symbols or frequency, copy `mandates/market-insights.json`, edit its quote feeds and `interval_seconds`, then pass the file path to `--mandate`. This runs the template directly, independently of installed mandates. To follow an installed mandate's enabled state, choose it explicitly in the profile containing its mandates.json file.

```sh
export EDGEFORAGER_HOME="$HOME/.edgeforager"
node market-alerts/run.mjs --installed "Market Insights · Five-minute cross-market watch" --watch --out alerts.json
```

A name or ID works. Multiple mandates may coexist. Run one scanner per selected mandate with its own output path. The scanner starts immediately, then reads the current plan on each requested interval, aligned to UTC plus 15 seconds. It skips missed slots during a long run. A paused mandate writes an empty snapshot. Stopping the scanner leaves its last file. The standard EdgeForager research watch is separate. Installing a template alone does not launch this scanner.

The interval controls polling from 60 to 86400 seconds. The observations are always completed five-minute bars. This scanner uses only the quote symbols and interval. Free text, news feeds and model instructions cannot change the rules. Supported instruments are US shares using the NYSE calendar, USD crypto pairs and the seven futures in the template. Use distinct base tickers. Session tables cover 2026–28. The eight related pairs are listed in rules.ts. Other shares receive single-market checks.

## Compare mandate review with the rules

Market Insights uses your profile's configured chat model during `edgeforager watch` ([mandate review](../docs/mandates.md#mandate-guided-market-insights-review)). To test the same reviewer offline against a local OpenAI-compatible server without changing a running watch or sending messages, run the following from the checkout.

```sh
node market-alerts/run.mjs --mandate market-insights --review-history --out day.json
node market-alerts/compare.mjs --replay day.json --model my-local-model
```

Use `--mandate path/to/template.json` on both commands for a custom five-minute watch. Custom templates are validated by the local `edgeforager mandates preview` command. Set `EDGEFORAGER_BIN` if the executable is outside your path. The default replay uses the bundled template directly. The snapshot fixes the symbols and times. The second command takes the question, method and invalidation text from the selected template, defaulting to Market Insights. It ignores saved answers, prints a summary and lists the exact references per close. Keep this output and the snapshot private. Sampling settings are fixed, but model results may vary.

With review enabled, the collector requests a month of five-minute history for non-crypto instruments. Each retained bar can carry the median volume and sample count from up to 20 earlier dates at that UTC time in the preceding 30 days. The rolling snapshot keeps only one day of bars. This comparison may mix session times around daylight saving changes. No rule blocks a particular trading hour.

The replay steps through 288 closes with only the history available up to each close. It cannot reconstruct actual feed arrival delays or earlier warm-up data. Live scans review newly available closes up to 15 minutes late. The first scan is silent. Consecutive findings about the same set of instruments update one card. The summary also applies that same grouping to the rule windows in `ruleCardsWithAiGrouping` and counts distinct five-minute closes for each approach. Overlap means at least one shared ticker at the same five-minute close anywhere in either card. A single card can match multiple cards, even when the reasons differ. These counts precede delivery settings and cooldowns.

## Replay or compare models

```sh
node market-alerts/run.mjs --replay alerts.json --out verified.json
node market-alerts/run.mjs --replay alerts.json --model my-local-model \
  --url http://127.0.0.1:18291/v1/chat/completions --out explained.json
node --test market-alerts/*.test.mjs
```

Save a copy before the next scan if you need that precise window. A replay needs only the version, intervalSeconds, ordered universe, end and rows. It discards all previous decisions and notes. The cutoff and bar times are UTC close indices in units of 300,000 milliseconds. Compare `alertHash` for the exact ordered alert payload including windows, values and priorities. Replays use the same rule version and saved observations. Provider delays, revisions and gaps can change fresh scans. Missing symbols appear in `missing`.

The separate `run.mjs --model` option only explains rule results. With this option, the scanner sends qualitative observations to a loopback chat-completions server, with temperature zero and a fixed seed. It publishes the numerical result first. A text filter rejects long answers, figures and some unsupported claims or advice. A rejected sentence gets one shorter retry. It cannot guarantee the correctness of prose. Without a usable response the note contains a rule summary and has no model field. Model output never controls eligibility, ordering or identity. Archive the original file to retain the exact wording.

## What qualifies in market-alerts-v1

- Retain up to 288 closes per instrument. Wait for provider time and wall time. Gaps or scheduled breaks invalidate a window. Recompute each candidate independently from its required bars. This verifies arithmetic within one source.
- Check absolute changes over 5, 15 and 60 minutes. Require 1.5% alone or 1% with a matching paired move over the same horizon or a confirmed volume or spread spike at that close.
- Check volume against 3× the mean of 12 previous positive consecutive readings. Exclude crypto volume. The spread rule needs actual bid–ask observations at 2.5× their prior average. This Yahoo history feed supplies no spreads.
- For related markets compare two adjacent hours with 12 matched five-minute returns each. Require an absolute change of at least 0.65 in Pearson correlation and a transition into or out of absolute correlation of 0.85 or higher, or a reversal between strong signs. Suppress repeats of the same transition for that pair for an hour.
- Score the largest threshold multiple (absolute price change divided by 1%, volume ratio divided by 3, spread ratio divided by 2.5 or correlation change divided by 0.65). Multiply by 10, double for corroborated price moves, round and cap at 100. This is a ranking heuristic. Recent alerts within 15 minutes come first, then age in whole hours, score and latest time.
- Merge overlapping same-direction returns, pair simultaneous related volume spikes and group repeated spikes with overlapping baselines. A group keeps the earliest constituent key within the retained day, the newest readings and highest score. Its windows preserve the evidence. A rolling day can drop an old key as its first readings expire.
