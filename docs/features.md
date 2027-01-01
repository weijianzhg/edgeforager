# Features and dashboard

[README](../README.md) · [Installation](getting-started.md) · [FAQ](faq.md)

The [starter mandate](operations.md#prediction-market-price-alerts) tracks Polymarket and Kalshi. Choose **Start research** and look under **Alerts** for the baseline and subsequent price changes. To customize it, select the watch in **Projects → Instructions** or **Projects → Data feeds**.

For a separate research question, suppose you want to know whether a move in AMD is part of a wider shift in technology stocks. Give the analyst that question privately, choose AMD and a benchmark for the public scan, then open the saved comparison to check whether the quotes were close enough in time.

Run `./edgeforager dashboard` if the dashboard is not already running. Open [the local dashboard](http://127.0.0.1:18895/) or [forward it over SSH](getting-started.md#ec2-over-ssh).

[![A saved finding with the analyst’s reasoning and evidence on the local dashboard](dashboard.png)](dashboard.png)

[Mobile view](dashboard-mobile.png) · [Collection settings](collection.png) · [Public market data](sources.md) · [Example reports](reports/README.md)

## Ask a question or schedule a project

Choose a project under **My projects** in the sidebar. Click the EdgeForager logo to see the full list. Each existing mandate appears as a project. Choose **New project**, enter a title and select **Create project**. It starts paused with no inherited feeds. Open it to work with Mo or add instructions, feeds and files yourself. The command line and saved files still use `mandate`.

![Project chat with links to instructions, feeds, schedule and findings](screenshots/project-chat.png)

[Mobile view](screenshots/project-mobile.png) · [Schedule settings](screenshots/project-schedule.png)

Open **Instructions** below **Workflow** to read or edit the full text. **Data feeds** and **Private files** show the number of saved feeds and attachments. Open **Schedule** for the next run, working hours and exact times.

The number beside **Findings** counts this project’s items for review, including recent alerts. Click the row to see those items, newest first. The header shows the project name. The link keeps the same project when you refresh. Use **Findings** in the sidebar to see all projects.

Use **Delete project** to remove any project, including Main research. Confirming removes its schedule and uploads. Saved reports remain. The next project opens, or the one above if you removed the last entry. Only an empty list takes you back to **Projects**.

Open **Profile settings → Default projects** to reset Polymarket & Kalshi and Market Insights. Reset replaces their names, instructions, feeds and schedules. Existing projects keep their enabled or paused state. Missing defaults return paused. Your custom projects, uploads and reports stay intact.

Editing a project linked to an external conversation asks you to confirm that it will pause and disconnect. This removes any linked comparison rule. You can still pause or resume it without disconnecting.

### See how a project runs

Open **Workflow** from the project or from an active chat. **Plan** shows the saved instructions, public data feeds and any private files available to scheduled research. A research project passes your instructions to the researcher and to an independent planner. The planner sets review questions before the researcher starts and keeps them separate from the research task. If a model has saved instructions for writing alerts, you can inspect them here too.

Use **Enable schedule** or **Pause schedule** for this project. The shared research service and working hours still apply. During a scan, the workflow shows the active role for the selected project.

Choose **Latest run** to see the recorded questions, answer, rule checks, each reviewer’s feedback and the final decision. Expand the tasks to read the actual instructions when available. Older reports may lack reviewer task text. Briefings, rule-based monitors and Market Insights show their own steps and results.

[Example plan](screenshots/project-workflow.png) · [Example run with two reviewers](screenshots/project-review.png) · [Mobile run](screenshots/project-review-mobile.png). The examples use a synthetic AMD project and sample data.

### Work with Mo inside a project

- **Describe the idea.** Try “Compare NVDA and QQQ. Flag a difference of two percentage points. Add the feeds and keep this paused.” Check the proposed instructions and symbols and choose **Save changes**. You can also write instructions yourself and accept the suggested feeds.
- **Ask now.** Ask “What’s happening with NVIDIA right now?” Enter sends a message. Shift+Enter adds a line. With a managed local model, typing can start an empty, single-use OpenClaw workspace. Your draft stays in the browser until you send it. Public observations appear as soon as they are available. Local answers can appear as drafts while Mo writes. Proposed changes appear only after validation. For configured projects the host reuses a full matching public snapshot up to 30 seconds old, or refreshes it through OpenShell. A recent collection can still contain a dated close. Check the provider’s observation times below each answer.
- **Try it once.** Ask “Test this rule once. Show the math. Would weekly checks make sense?” Mo can calculate on the current snapshot and point out missing evidence. This doesn’t run the scheduled review team, send alerts, access private files or establish historical performance.
- **Schedule it.** Choose **Schedule this** after an answer or ask “Give me a market briefing every weekday at 8 am.” Mo shows what will change in this project. Use **Edit proposal** to adjust the draft. After you approve it, check the next run and expected output. Interval times are estimates and a busy worker can start later. The clock follows the research machine. The shared working window applies.
- **Read a briefing.** With **Write a market briefing** selected, OpenClaw summarizes public readings in **Findings**. This mode skips independent review, private files and alerts.
- **Review the impact.** Scheduling keeps the same project and its attachments. If the shared service needs to start, the card lists the other enabled projects affected. **Cancel** discards the proposal.
- **Change a schedule.** Open the project and ask “Move the morning briefing to 9 am.” Check the revised card and save. Editing a paused project leaves it paused. You can edit Polymarket & Kalshi and Market Insights directly.
- **Return to a conversation.** Use **Project overview** for a fresh question or choose a thread under **Project chats**. Threads stay in this tab’s memory. Reloading clears them.

![Editable project schedule with weekdays selected](screenshots/chat-schedule.png)

[Edit a schedule in chat](screenshots/chat-edit-schedule.png) · [One-time test](screenshots/project-trial.png)

### Choose the team’s models

Open **Team** from the sidebar or click the model below the composer. The four OpenClaw roles share one model by default. Change the team default, or select an installed local model for project chat, planning, research or independent review. **Use default for all** removes overrides when you save. These settings apply across projects. A running check keeps its model choices through completion. The next check picks up the new choices.

The host keeps model routing separate from agent instructions. With a shared model the worker can reuse the loaded server while isolating each agent’s inputs. Changing models between roles can increase run time. Bedrock remains an explicit setup choice with regional approval. Chat asks for confirmation before sending project context to AWS.

![Shared team model and optional role overrides](screenshots/project-team.png)

The watcher runs saved project settings during working hours while the host is awake. Closing the browser leaves the watcher running. Price alerts use fixed rules and provider-only projects save readings. Choose market feeds for analyst review. Check **Activity** for run status and **Findings** for results.

## Choose what to collect

Select a project and open its settings.

| Tab | What you control |
| --- | --- |
| [Instructions](screenshots/mandate-instructions.png) | Name the project and describe what the analyst should investigate. Review [suggested feeds](operations.md#plan-from-a-private-question) before saving any public terms. |
| [Data feeds](collection.png) | Search the catalog, browse by topic or filter to **Data providers**. Open **Selected** to review your choices. Check the public request preview, then select **Save feeds**. |
| [Private files](private-files.md) | Upload files to any project. The file panel shows whether scheduled research can read them. Chat cannot open uploads. Only a managed local model can receive the saved finding summary in chat. |
| Scan schedule | Switching projects highlights the saved preset, such as [weekdays at 09:00](screenshots/project-schedule.png). You can also enter exact intervals in seconds. **Save schedule** leaves pending feed edits untouched. |

For the AMD example, choose **Stocks & ETFs**, enter `AMD` and add **Market benchmark**. Select QQQ, SPY, DIA or IWM. To include economic data, open **FRED** and [configure an action](screenshots/mandate-provider.png). Providers see public inputs, IP address and timing.

For prediction markets, **Event prices** tracks Polymarket events alongside other feeds. **Price alerts** uses a dedicated Polymarket and Kalshi mandate. Open **How alerts work** to see the fixed thresholds. **Switch feeds** lets you edit a regular watch. Use **Reset** before saving to undo the switch.

New projects start paused. Open **Data feeds** to [choose data providers](sources.md#schedule-a-provider). Check the schedule and feeds before choosing **Enable schedule**. Pausing or deleting a mandate preserves its saved findings.

**Profile settings** contains working hours, alerts and [provider access](sources.md#choose-data-providers). These apply across mandates, as do the portfolio, model and history retention.

## Run a live scan

With a local model configured, select **Start research** in **Activity**. Use the same page to check progress and see the latest result for each enabled mandate. **Pause research** lets the current task finish. **Stop** requests cancellation. [Restart research](getting-started.md#research-controls) starts a new scan with the saved settings.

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

- **Findings** lists items for review, newest first. Open a row to see the saved decision or market report. Price alerts expand in place. A historical replay is labelled separately. Choose a project to narrow the list and see its latest briefing or provider readings.
- **Latest run** and decision reports show the conclusion, any reviewer objections and the age of the evidence at decision time. Expand the evidence to inspect the underlying observations and checks.
- **Findings → Saved reports** lists saved decisions and completed studies. Each report stays tied to the original observation. Expand the timeline to inspect the evidence and any gaps. Reports can contain private research text.

For the AMD example, [check the timestamps](operations.md#reading-recorded-comparisons). A tech benchmark comparison requires USD returns from the same UTC day, recorded no more than five minutes apart. A missing comparison can mean the observations did not line up.

## Test a finding against historical data

In a saved Base WETH/USDC decision report, select **Test this finding against historical data**. The same button appears in its decision report and beside replay rules in saved studies. Review the proposed test and dates, then select **Run historical test**. Close the window to return to the finding. Reopen it and expand **Validation history** to see previous results.

The test uses saved Uniswap and PancakeSwap quotes. For example, did price gaps at the recorded size still cover costs one minute later? You can select **Use a question instead** to ask about a different rule. See [validation examples and limits](validation.md).

Run `./edgeforager swarm --register` to inspect [research history and coverage](research-vault.md#research-register-and-experiment-selection). Automatic studies wait until an eligible question has enough evidence.

## Get alerts

On Linux, [Polymarket and Kalshi movement alerts](operations.md#prediction-market-price-alerts) track changes between consecutive YES trade price observations. View qualifying moves with venue details in the dashboard. The starter enables **Include related news** for a dated headline and article link when a match is available.

[Pair a Telegram bot](telegram.md) to receive qualifying findings in a private chat. In **Profile settings → Alerts**, choose immediate delivery, a daily digest or muted alerts. Choose **Send a private reminder only** to omit market details and counts. The dashboard works without Telegram.
