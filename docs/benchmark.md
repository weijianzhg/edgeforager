# Local benchmark and live audit

EdgeForager includes a local, read-only benchmark command (`edgeforager benchmark`) so you can measure end-user research quality, swarm verification, and throughput directly on your own machine before and after changes—without waiting on CI runners or external networks.

## Subcommands

| Command | What it does |
|---|---|
| `edgeforager benchmark inspect` | Lists all cases in the embedded versioned dataset (`benchmarks/dataset-v1/cases.json`), their gold answers, and why each matters to the end user. |
| `edgeforager benchmark eval --engine replay` | Fast (`<2s`), deterministic offline check validating monitor rules, Point-in-Time (PiT) SQLite warehouse slicing, and host rule checks on planted faults. |
| `edgeforager benchmark eval --engine live` | Runs the real local OpenShell B + OpenShell C pipeline against an isolated temporary `EDGEFORAGER_HOME` seeded from `dataset-v1` (never touches `~/.edgeforager` or sends alerts). |
| `edgeforager benchmark audit` | Audits live `~/.edgeforager/state` runs across active mandates, showing 5-stage decision waterfalls, ranked bottlenecks, and 100-mandate scaling projections. |

## North Star score (`benchmark eval --engine live`)

`NorthStar = 0.45 * BetterResults + 0.35 * SmarterSwarms + 0.20 * Efficiency`

- **Better Results (45%):** verdict accuracy against gold labels (`REVIEW`, `REJECT`, `INSUFFICIENT_EVIDENCE`), required fact grounding, confounder trap resistance, `1 - false_abstention_rate`, and deterministic monitor accuracy (`0` LLM calls).
- **Smarter Swarms (35%):** OpenShell C fault-catch rate on planted-fault drafts (reversed symbols, fabricated numbers, lazy abstentions), `1 - false_block_rate` on the valid control draft, PiT warehouse usage when required, and clean verifier challenge read rate (`review_input == "complete"`).
- **Efficiency & Scale (20%):** mean latency per case and projected hourly capacity toward `--scale` (default `100` mandates/hr).

## Live operational telemetry (`benchmark audit`)

`benchmark audit` evaluates recorded local runs across 4 operational pillars (`P1` reliability, `P2` data utilization, `P3` swarm activation & verifier integrity, `P4` efficiency). Deterministic price monitors (`PRICE_CHECK`) set `P3 = N/A` so they are never penalized for skipping LLM swarms.

> [!NOTE]
> `benchmark audit` uses deterministic heuristics (such as keyword checks for evidence coverage and lazy-abstention flags) over live runs where no ground-truth label exists. Use `benchmark eval --engine live` for ground-truth accuracy and verifier catch rate.

## Typical laptop workflow

```bash
# 1. Inspect the 12-case local dataset
./edgeforager benchmark inspect --suite full

# 2. Instant offline sanity check (<2s, zero LLM)
./edgeforager benchmark eval --suite full --engine replay

# 3. Capture a local North Star baseline on the 6 smoke cases
./edgeforager benchmark eval --suite smoke --engine live \
  --save-baseline ../baseline-live-v1.json

# 4. After a change, compare deltas and PASS/FAIL transitions
./edgeforager benchmark eval --suite smoke --engine live \
  --compare ../baseline-live-v1.json
```
