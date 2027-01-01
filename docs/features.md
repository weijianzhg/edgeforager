# Features and dashboard

[README](../README.md) · [Installation](getting-started.md) · [FAQ](faq.md)

The [starter mandate](operations.md#prediction-market-price-alerts) tracks Polymarket and Kalshi. Choose **Start research** and look under **Alerts** for the baseline and subsequent price changes. To customize it, select the watch in **Projects → Instructions** or **Projects → Data feeds**.

For a separate research question, suppose you want to know whether a move in AMD is part of a wider shift in technology stocks. Give the analyst that question privately, choose AMD and a benchmark for the public scan, then open the saved comparison to check whether the quotes were close enough in time.

Run `./edgeforager dashboard` if the dashboard is not already running. Open [the local dashboard](http://127.0.0.1:18895/) or [forward it over SSH](getting-started.md#ec2-over-ssh).

[![A saved finding with the analyst’s reasoning and evidence on the local dashboard](dashboard.png)](dashboard.png)

[Mobile view](dashboard-mobile.png) · [Collection settings](collection.png) · [Public market data](sources.md) · [Example reports](reports/README.md)

## Ask a question or schedule a project

Open **Projects** in the sidebar. Each existing mandate appears as a project. Choose **New project** to create one with just a name. The command line and saved files still use `mandate`.

![Project chat with links to instructions, feeds, schedule and findings](screenshots/project-chat.png)

[Mobile view](screenshots/project-mobile.png) · [Schedule settings](screenshots/project-schedule.png)

### See how a project runs

Open **Workflow** from the project or from an active chat. **Plan** shows the saved instructions, public data feeds and any private files available to scheduled research. A research project passes your instructions to the researcher and to an independent planner. The planner sets review questions before the researcher starts and keeps them separate from the research task. If a model has saved instructions for writing alerts, you can inspect them here too.

Use **Enable schedule** or **Pause schedule** for this project. The shared research service and working hours still apply. During a scan, the workflow shows the active role for the selected project.

Choose **Latest run** to see the recorded questions, answer, rule checks, each reviewer’s feedback and the final decision. Expand the tasks to read the actual instructions when available. Older reports may lack reviewer task text. Briefings, rule-based monitors and Market Insights show their own steps and results.

[Example plan](screenshots/project-workflow.png) · [Example run with two reviewers](screenshots/project-review.png) · [Mobile run](screenshots/project-review-mobile.png). The examples use a synthetic AMD project and sample data.

### Ask or schedule in chat

- **Ask now.** In a project that tracks NVDA, type “What’s happening with NVIDIA right now?” and press Enter. Shift+Enter adds a line. Chat checks the latest snapshot of all saved project feeds, even with the schedule paused. It reuses a matching snapshot from chat or a scheduled run for up to 30 seconds. If none is fresh, it refreshes the full set through NVIDIA OpenShell. Change **Data feeds** to add a symbol.
- **Check the answer.** The snapshot time tells you when EdgeForager collected the data. Individual quotes can be older. Check the observation times and warnings about delayed, stale or missing prices below the answer. Chat leaves schedules and alert baselines unchanged and sends no alerts.
- **Follow up.** Choose **New chat** for a clean conversation or reopen a thread under **Recent chats**. The dashboard keeps conversations in the open page's memory. Reloading or closing it clears them. A managed local model may need time to load on the first question and stays warm for about two idle minutes. Bedrock asks for a region and confirmation before each message. AWS receives the question and context and may charge for inference.
- **Schedule in chat.** Ask “Check NVIDIA every ten minutes and flag moves over 3%” or say “Can you schedule this for me?” after an answer. You can also choose **Schedule this** below an answer. Mo drafts the recurring task, suggests feeds and picks an interval if you omit it. Review the proposed public inputs, interval and shared hours in chat. The draft does not collect data or start any jobs.
- **Pick days and times.** Try “Give me a market briefing every weekday at 8 am.” Mo selects Monday through Friday and 08:00 on the research machine’s clock. The draft shows its UTC offset and shared working hours. To change it, edit the name or instructions, toggle individual days, adjust a time, or choose **+ Time** for another run on the same days. Choose **Edit feeds** to change symbols, futures or market headlines. Check that these match the instructions you edited.
- **Read a briefing.** With **Write a market briefing** checked, the model summarizes each scheduled snapshot using the same evidence as chat, including dated closes when markets are shut. **Findings** keeps the latest local summary and its sources. Briefings use public feeds only and send no alerts. Clear the checkbox for the usual alert checks.
- **Confirm once.** **Schedule** adds an independent project without changing the original. If research is idle, the confirmation also identifies the other enabled projects that will start. Cancel to discard the draft. A manual pause or stop requires explicit approval to resume or restart. Choose a fixed interval of 1 to 1,440 minutes or up to 12 clock times on selected days. Times must fall inside shared hours. The start is included and the end is excluded. The clock follows the host’s local time through daylight saving changes. A skipped minute has no run and a repeated minute runs once.
- **Edit through chat.** Say “Move my morning briefing to 9 am” or “Change my AMD watch to every five minutes.” Chat looks up the saved project locally, shows its current schedule and fills the card with the proposed change. If several projects match, pick one by name. **Save changes** updates that project in place and preserves its enabled or paused state. **Cancel** discards the draft. To move just one of several times, specify both times, as in “Move my briefing from 8 am to 9 am.”
- **Adjust later.** Choose **View schedule** to pause the new project or change its frequency. **New project** creates a paused project. Built-in projects keep their fixed settings. Choose **Make a copy** to customize one.

![Editable market briefing with Monday through Friday selected at 08:00](screenshots/chat-schedule.png)

[See an existing schedule open for editing in chat](screenshots/chat-edit-schedule.png)

The watcher runs saved project settings during working hours while the host is awake. Closing the browser leaves the watcher running. Price alerts use fixed rules and provider-only projects save readings. Choose market feeds for analyst review. Check **Activity** for run status and **Findings** for results.

## Choose what to collect

Select a project and open its settings.

| Tab | What you control |
| --- | --- |
| [Instructions](screenshots/mandate-instructions.png) | Name the project and describe what the analyst should investigate. Review [suggested feeds](operations.md#plan-from-a-private-question) before saving any public terms. |
| [Data feeds](collection.png) | Search the catalog, browse by topic or filter to **Data providers**. Open **Selected** to review your choices. Check the public request preview, then select **Save feeds**. |
| [Private files](private-files.md) | Attach files to an eligible project for its scheduled analyst. Chat cannot open uploads. Only a managed local model can receive the saved finding summary in chat. |
| Scan schedule | Switching projects highlights the saved preset, such as [10 minutes](screenshots/project-schedule.png). You can also enter exact intervals in seconds. **Save schedule** leaves pending feed edits untouched. |

For the AMD example, choose **Stocks & ETFs**, enter `AMD` and add **Market benchmark**. Select QQQ, SPY, DIA or IWM. To include economic data, open **FRED** and [configure an action](screenshots/mandate-provider.png). Providers see public inputs, IP address and timing.

For prediction markets, **Event prices** tracks Polymarket events alongside other feeds. **Price alerts** uses a dedicated Polymarket and Kalshi mandate. Open **How alerts work** to see the fixed thresholds. **Switch feeds** lets you edit a regular watch. Use **Reset** before saving to undo the switch.

New projects start paused. You can [choose data providers](sources.md#schedule-a-provider) during creation. Check the schedule and feeds before choosing **Enable schedule**. Pausing or deleting a mandate preserves its saved findings.

**Profile settings** contains working hours, alerts and [provider access](sources.md#choose-data-providers). These apply across mandates, as do the portfolio, model and history retention.

## Run a live scan

With a local model configured, select **Start research** in **Findings**. Open **Activity** to check progress and see the latest result for each enabled mandate. **Pause research** lets the current task finish. **Stop** requests cancellation. [Restart research](getting-started.md#research-controls) starts a new scan with the saved settings.

Public collection can continue while the model works. Mandates with identical public requests share a snapshot and receive separate analyses. The local model reviews them in turn. Check the [collection schedule](operations.md#collection-during-analysis) if new quotes arrive faster than research cards.

For command-line use, run these from the checkout after [local setup](getting-started.md#local-inference). For hosted scans, follow the [Bedrock instructions](getting-started.md#amazon-bedrock) for model selection, region and charges. Hosted prompts and tool results can contain private data.

| Command | Result |
|---|---|
| `./edgeforager collect --dry-run` | Inspect the public request plan without contacting providers |
| `./edgeforager collect` | Save one public snapshot without running the analyst |
| `./edgeforager run --live` | Collect and analyze one snapshot |
| `./edgeforager run --asset-class crypto --live` | Run a dedicated Base scan |
| `./edgeforager watch --dry-run` | Preview public plans for enabled mandates without contacting providers |
| `./edgeforager watch --cycles 5` | Monitor enabled mandates for five cycles |
| `./edgeforager dashboard --terminal` | Read ranked findings over SSH |

The single-plan commands `collection`, `collect` and `run` start from the first mandate. So does `watch` with an explicit `--asset-class`. See [collection controls](getting-started.md#collection-controls) for filters and overrides.

## Check research activity

**Activity → Agent map** shows which collectors, research agents and market checks are working. Open a branch for details or choose **Working only** to hide idle roles. The map refreshes about every two seconds while the dashboard is visible. A short task can finish between updates. If the connection drops, the map hides until a fresh update arrives.

![Simulated activity showing Agent 2 working while the collector fetches quotes and the analyst checks a separate mandate](agent-map.png)

In a [multi-agent study](research-vault.md#start-a-study), agents take turns within each round. **Done** means the agent posted its contribution for this round. The reviewer takes a separate turn after the last round when time allows. Helper numbers identify local model requests within a lead’s turn. The map shows no prompts or responses. Completed studies appear under **Findings → Saved reports**.

**Activity → Latest checks** lists each enabled mandate once, most recent check first. Each entry shows the interval or selected weekdays and times. Collection, model availability and working hours can affect when the next check finishes. Check and collection times use your browser’s local time. Working hours follow the research host’s clock.

- **View decision** opens the report for that check. The row explains alert delivery when a matching record is available.
- **Waiting for market** means fresh quotes are needed. **Previous decision** opens the last saved decision with fresh quotes when available.
- For missing prices or failed checks, look for affected symbols, repeated failures and any retry time. Check **Projects → Data feeds** if a source keeps failing.
- Expand **Technical details** for watch cycles, automatic research, host resources, the selected model and the model catalog.

## Read the evidence

- **Findings → Ranked findings** shows the latest decision for each enabled mandate at its current revision. When no current decisions are available, **All projects** shows the [latest saved review](screenshots/latest-saved-review.png) separately, if one exists. It may come from an earlier configuration or a replay. Filter by **Project** to see more decisions. Open **View decision report** for the saved snapshot, the analyst’s reasoning, independent checks and any later paper outcome.
- **Findings → For review** keeps every `REVIEW` decision, newest first, including historical replays. The same market can appear more than once. **Observed** dates the quote and **Decision** dates the review, when recorded. **Review priority** rounds the ranking to a whole number. Expand **Evidence and checks** for its original value and scoring method. The ranking does not predict returns.
- **Findings → Saved reports** lists saved decisions and completed studies. Each report stays tied to the original observation. Expand the timeline to inspect the evidence and any gaps. Reports can contain private research text.

For the AMD example, [check the timestamps](operations.md#reading-recorded-comparisons). A tech benchmark comparison requires USD returns from the same UTC day, recorded no more than five minutes apart. A missing comparison can mean the observations did not line up.

## Test a finding against historical data

On a Base WETH/USDC finding, select **Test this finding against historical data**. The same button appears in its decision report and beside replay rules in saved studies. Review the proposed test and dates, then select **Run historical test**. Close the window to return to the finding. Reopen it and expand **Validation history** to see previous results.

The test uses saved Uniswap and PancakeSwap quotes. For example, did price gaps at the recorded size still cover costs one minute later? You can select **Use a question instead** to ask about a different rule. See [validation examples and limits](validation.md).

Run `./edgeforager swarm --register` to inspect [research history and coverage](research-vault.md#research-register-and-experiment-selection). Automatic studies wait until an eligible question has enough evidence.

## Get alerts

On Linux, [Polymarket and Kalshi movement alerts](operations.md#prediction-market-price-alerts) track changes between consecutive YES trade price observations. View qualifying moves with venue details in the dashboard. The starter enables **Include related news** for a dated headline and article link when a match is available.

[Pair a Telegram bot](telegram.md) to receive qualifying findings in a private chat. In **Profile settings → Alerts**, choose immediate delivery, a daily digest or muted alerts. Choose **Send a private reminder only** to omit market details and counts. The dashboard works without Telegram.
