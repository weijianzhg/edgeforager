# Diagnosing missing prediction market alerts

Start with **Activity** for the affected mandate. Match the time and revision to the run in `state/audit/mandate_runs.jsonl`. A completed price check can include missing books, skipped trades or incomplete news. A single Telegram message can contain several qualifying moves.

## Follow a scan from start to finish

| Stage | What to check | Response |
| --- | --- | --- |
| Scheduling | Compare the latest run time to the configured interval. Check that research and the mandate are enabled. | If overdue on Linux, check both user timers and the active scan service. The health timer watches for a stalled scan independently. |
| Catalogue | Look at the two venue counts, `feed_errors`, `partial_prices` and the snapshot ID. | Inspect the matching collector receipt. A first observation after a reset or a long gap establishes a baseline. |
| Price comparison | Check `compared` and `price_moves`. | Both YES prices must be at least 10¢ and below 90¢. Exactly 15% stays quiet in either direction. |
| Best asks | Check `thin` and `depth_unavailable`. | Each fresh best ask must have at least $100 before fees. Missing or stale evidence blocks that candidate. Check the depth receipt before interpreting a quiet scan. |
| Kalshi verification | Inspect `trade_gaps` for missing history, stale executions or a price mismatch. | Check the latest execution at each observation. Keep every distinct price tied at the exact latest instant. The second execution must follow the previous observation. The last 1,000 trades may not span both observations. |
| Related news | Check `news_coverage` in the run or collector receipt. | Failed and empty topics get one retry after the first pass, subject to cancellation and a 75-second limit on starting requests. Other topics remain usable. A complete search can still have no relevant article. |
| Delivery | Compare `triggered`, `sent`, and `delivery`. | Check the selected mode and recipient if delivery is incomplete. Verify ambiguous receipts with the destination before resending anything. A later successful scan cannot prove that an earlier message arrived. |

For a completed comparison, the following totals should reconcile inside `event_moves`.

```text
price_moves = thin + depth_unavailable + unverified_trades + triggered
unverified_trades = trade_gaps.missing_history + trade_gaps.stale + trade_gaps.price_mismatch
```

Each Kalshi rejection records the first failed check. Older receipts may lack the breakdown. News error counters count attempts. The missing count measures topics still unavailable after retries. Missing coverage metadata counts as unavailable. A check with news disabled has no coverage field.

## Recovery and remaining risks

- **News and prices share a worker.** Ordinary RSS failures leave price decisions intact. An in-flight request can still delay the worker up to its outer timeout on Linux. If slow feeds repeatedly delay price checks, isolate news in a separately timed job and join only results available before the price decision. Keep publication and observation cutoffs intact.
- **Delivery and baseline writes are separate.** The sender reserves a batch before dispatch. A crash can leave a reservation with an unknown outcome or a baseline that predates an attempted send. A future durable outbox should persist each transition with its baseline and expiry, then reconcile uncertain sends before any retry. Test process termination on both sides of the gateway call.
- **A local monitor shares the machine and notification route.** It cannot report a host outage or a broken Telegram route through that route. For unattended operation, monitor the timestamp of the last successful check from another host and use an independent notification path. Only a timestamp and a health indicator are needed.
- **Time limits apply at different levels.** The user service allows a variable roster to finish. Check for a stuck worker or lock before restarting an overdue service. A future watchdog should use progress per stage so a long but healthy roster can keep running.

## Verify a change without sending real alerts

Run `cargo test --locked --all-targets` and `node --test tests/*.test.cjs`. The Linux watcher tests use temporary profiles and substitute both the public collector and message gateway. They exercise process restarts, failed delivery, missing diagnostics, partial and full news outages, recovery and duplicate health polls. Use `edgeforager alerts health` without `--notify` to preview new health transitions locally. The dashboard shows coverage even between transitions.
