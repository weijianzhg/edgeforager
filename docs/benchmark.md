# Local benchmark and live audit

EdgeForager includes a local, read-only benchmark command (`edgeforager benchmark`) so you can measure end-user research quality, autonomy, swarm verification, and throughput directly on your own machine before and after changes—without waiting on CI runners or external networks.

## Subcommands

| Command | What it does |
|---|---|
| `edgeforager benchmark inspect` | Lists all cases in the embedded versioned dataset (`benchmarks/dataset-v1/cases.json`), their gold answers, and why each matters to the end user. |
| `edgeforager benchmark eval --engine replay` | Fast (`<2s`), deterministic offline check validating monitor rules, Point-in-Time (PiT) SQLite warehouse slicing, and host rule checks on planted faults. |
| `edgeforager benchmark eval --engine live` | Runs the real local OpenShell B + OpenShell C pipeline against an isolated temporary `EDGEFORAGER_HOME` seeded from `dataset-v1` (reads the configured model unless overridden and sends no alerts). |
| `edgeforager benchmark consistency a.json b.json c.json` | Measures the share of cases that passed autonomously on every trial using saved live reports. |
| `edgeforager benchmark audit` | Audits live `~/.edgeforager/state` runs across active mandates, showing 5-stage decision waterfalls, ranked bottlenecks, and 100-mandate scaling projections. |

## North Star score (`benchmark eval --engine live`)

`NorthStar = 0.45 * BetterResults + 0.35 * SmarterSwarms + 0.20 * Efficiency`

- **Better Results (45%):** verdict accuracy against gold labels (`REVIEW`, `REJECT`, `INSUFFICIENT_EVIDENCE`), required fact grounding, confounder trap resistance, `1 - false_abstention_rate`, and deterministic monitor accuracy (`0` LLM calls).
- **Smarter Swarms (35%):** Combined host and OpenShell C fault-catch rate on planted-fault drafts (reversed symbols, fabricated numbers, lazy abstentions), `1 - false_block_rate` on the valid control draft, PiT warehouse usage when required, and clean verifier challenge read rate (`review_input == "complete"`).
- **Efficiency & Scale (20%):** mean latency per case and projected hourly capacity toward `--scale` (default `100` mandates/hr).

## How much work do the agents complete on their own?

Run `./edgeforager benchmark eval --engine live --suite full`. The runner gives the agents a fixed assignment and no channel for human hints, corrections or approvals during the attempt. It measures **unattended success under these conditions**. A `REVIEW` ends at a research recommendation for a person to consider. Trading and approval authority stay outside the benchmark.

Read three rates alongside the North Star score. Keeping them separate preserves existing comparisons and avoids counting verdict quality twice.

| Rate | Eligible cases in the full suite | What earns credit |
|---|---|---|
| Research B | Six research mandates | B's own verdict matches the label, the sandbox checks agree with the host and have no flags, the tool trace is complete, and the answer passes every evidence check. |
| Verification C | Three flawed drafts and one valid control | At least one reviewer explicitly contradicts a faulty draft. Every reviewer must support the control. All required reviewers must return valid opinions citing available evidence for the right snapshot. |
| End to end | The same six research mandates | B succeeds, C freezes a valid plan when required and supports the draft, verification passes and the final verdict is correct. |

For example, if B recommends review and the host correctly rejects it, the case can show `PASS` while B and the end-to-end workflow both score zero. A rule that blocks a faulty draft earns C no credit on its own. A correct `INSUFFICIENT_EVIDENCE` can earn full credit on a genuine data gap. An inconclusive verifier reply cannot earn a catch.

Evidence checks use the dataset's case-insensitive required and forbidden phrases. When a warehouse lookup is required, the trace must show use and the verifier packet must have no recorded warehouse omission. If `used_warehouse` and `autonomy.warehouse_omitted` are both true, B attempted a lookup but C lacked the result. The packet can omit a lookup that failed replay or exceeded the evidence size limit. Phrase matches and tool traces cannot prove that every claim follows from the evidence. Inspect a sample of answers when revising the labels.

Each rate divides successful cases by eligible cases, including case errors. A run that fails to start produces no score. Replay, deterministic monitors and empty groups supply no autonomy evidence. The JSON report exposes `autonomy`, with `num`, `den`, `errors` and `rate` per measure. Missing rates are `null` (N/A). `--compare` gives percentage-point changes under `comparison.delta_autonomy_pp` only for live baselines with matching metric version, dataset ID and ordered case contents. Older reports lack the evidence for this comparison.

### What did the teams choose to do?

`autonomy.workflow` shows how often B went beyond the initial evidence round and C produced a frozen plan on research cases. A round is one model request containing newly observed tool results. Several tools batched together count once. A second round can be useful or redundant, so extra calls earn no points. Each case also records automatic planner retries and restored challenge reads where applicable. Automatic recovery still counts as unattended.

`./edgeforager benchmark audit --hours 24` reports observed activity per research mandate under `workflow`. Check follow-ups against complete traces, then check frozen plans, valid review teams and explicit contradictions against unique saved cards. Check run failures separately. These counts describe what happened on recorded work. Production logs lack gold labels and a record of human interventions, so they cannot establish an autonomous success rate.

### Comparing releases

- Start with the full suite and keep the model, resource budget and cases fixed when changing prompts. Report counts alongside percentages. One control is too little evidence to estimate a stable false-block rate.
- For reliability, save three fresh live trials of the same configuration with `--save-baseline` and run `./edgeforager benchmark consistency a.json b.json c.json`. The command counts cases that pass all three, separately for each rate. It checks model ID, dataset, ordered cases and metric version, and rejects repeated timestamps. For a fair comparison, use the same build and settings for each trial. Errors count once per affected case. This follows the all-trials criterion of [τ-bench's pass^k](https://arxiv.org/abs/2406.12045). A single report measures one attempt.
- For production oversight, record human corrections, approvals and agent requests for clarification separately, following [Anthropic's deployment study](https://www.anthropic.com/research/measuring-agent-autonomy). Keep required safety stops visible.
- To measure the difficulty of work agents can handle, first time human analysts on these cases. [METR's time horizon](https://metr.org/time-horizons/) relates reliability to human task duration. Agent runtime alone cannot supply that calibration.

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
