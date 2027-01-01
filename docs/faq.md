# Frequently asked questions

[README](../README.md) · [Installation](getting-started.md) · [Features and dashboard](features.md)

## Do I need a GPU or an AWS account?

The [private analyst guide](getting-started.md#from-live-quotes-to-a-research-card) fetches live quotes without a GPU or AWS account. If you don’t have access to a gateway, you can still [replay bundled quotes](getting-started.md#first-replay). For analysis, choose a [local model or endpoint](getting-started.md#local-inference) or [Amazon Bedrock](getting-started.md#amazon-bedrock).

## Do I need API keys or Python for the 34 financial data sources?

No. EdgeForager connects directly to 34 public financial data providers using native Rust connectors compiled into the binary — no API keys, accounts, Python, or extra packages are needed. Run `edgeforager sources setup` to verify your profile and open **Data providers** on either dashboard to choose which feeds are enabled. See [Public market data in EdgeForager](sources.md).

## Can EdgeForager trade for me?

No. It has no wallet or signing keys and places no orders. A `REVIEW` card flags a question worth investigating. A simulated quote cannot establish whether an order would have filled.

## Who sees my research question?

The collector sends the public plan to approved feeds. Providers can see symbols, search terms, your IP address and timing. Keep private details in **Projects → Instructions**. Run `./edgeforager collect --dry-run` to inspect the first mandate’s public plan.

Mo runs in a fresh OpenClaw workspace with the selected project’s instructions, recent conversation, pending edits and run context. Only the managed local model can receive a matching saved finding. Chat cannot open private uploads. For configured projects, every question checks the latest matching snapshot and refreshes all those feeds if the snapshot is missing or older than 30 seconds. The collector receives no chat text. Public snapshots and request receipts can remain in local research storage after you close the conversation.

The selected model receives your question. Local scans have no automatic cloud fallback. An operator endpoint follows its operator’s data practices. If you choose Bedrock, AWS receives prompts and tool results that can include holdings and instructions. Calls can incur charges. Amazon Ergo can route data globally. See [how model requests travel](../ARCHITECTURE.md#where-openclaw-sends-questions).

## Why do I see quotes but no research cards?

The public preview stops after collection. For local analysis, [configure a model](getting-started.md#local-inference) and select **Start research** in **Findings**. For Bedrock, [run a hosted scan](getting-started.md#amazon-bedrock) with an explicit region. Check **Activity** for the last result and any [scan errors](operations.md#diagnosing-incomplete-scans).

## Why does a test say “insufficient evidence”?

A recorded follow-up can answer what happened once. The verifier needs enough eligible outcomes to evaluate the rule. In the [four-week example](validation.md#what-the-recorded-data-showed), nine quotes qualified and the minimum was ten. Missing follow-ups stay unknown.

## Can I open the dashboard from another computer?

For local private research, [set up the Apple silicon analyst](macos.md) or [use Linux](getting-started.md#prediction-market-watch). For a separate Linux host, use a [private SSH tunnel](getting-started.md#ec2-over-ssh) and open [Findings](http://127.0.0.1:18895/) on your own computer. Keep the SSH session open and the dashboard port private. If the gateway fails to start, check [KVM and session access](ec2-developer.md#if-the-host-isnt-ready).

## Can research continue after I close my laptop?

Yes, if research is scheduled on a separate Linux host that stays awake and has its gateway and model available. The [Linux timer](operations.md#linux-timers) runs independently of the browser and uses the default local profile. Check whether user services stay active after logout. Reconnect and check **Activity** for a completed scan during the gap. If the laptop itself hosts EdgeForager, scans stop while it sleeps.

To help test your preferred model or operating system, follow the [compatibility testing guide](compatibility-testing.md).

## Where are my settings and results stored?

The default data directory is `~/.edgeforager/` on the host running EdgeForager. To [try a separate profile](rust-install.md#keep-an-existing-installation-separate), set `EDGEFORAGER_HOME` to an unused absolute directory in every terminal before setup. Keep profiles, private reports and raw logs out of public issues.

## Why didn’t a finding trigger a Telegram alert?

Check [pairing and delivery](telegram.md) first. Immediate alerts also depend on freshness, validation, portfolio limits, score and cooldown. A Base alert needs a second qualifying quote. Inspect **Evidence and checks** on the card and the [alert rules](operations.md#why-was-an-alert-withheld).

## Why was there no prediction market alert after I enabled the watch?

The first scan only saves a baseline price for each contract on its own venue, so nothing can alert yet. Later scans compare each price with the previous one on the same venue. Starting from 40¢, a move to 46¢ stays quiet, while 47¢ passes the price test at +17.5%. Both best asks also need enough liquidity before an alert is sent. See the [full rules](operations.md#prediction-market-price-alerts).
