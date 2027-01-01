<h1 align="center"><img src="src/assets/mo-solo.png" width="84" alt="Mo, the EdgeForager scout" align="middle"> EdgeForager</h1>

<p align="center">
  <a href="https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml/badge.svg?branch=main&amp;event=push" alt="CI on main" /></a>
  <a href="https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml"><img src="https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml/badge.svg" alt="Installer checks" /></a>
  <a href="https://github.com/weijianzhg/edgeforager/releases/latest"><img src="https://img.shields.io/github/v/release/weijianzhg/edgeforager?cacheSeconds=300" alt="Latest release" /></a>
  <a href="https://www.bestpractices.dev/en/projects/18868/baseline-1"><img src="https://www.bestpractices.dev/projects/18868/baseline" alt="OpenSSF Baseline Level 1" /></a>
</p>

<p align="center">
  <strong>Run autonomous market research agents on your own computer.</strong><br>
  <a href="#install-and-get-started">Install</a> · <a href="#try-the-offline-demo">Demo</a> · <a href="#use-with-your-existing-agent">Use with your agent</a> · <a href="#contribute">Contribute</a> · <a href="docs/getting-started.md">Docs</a> · <a href="https://tunedtensor.com/edgeforager">Website</a>
</p>

<a href="#try-the-offline-demo">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/screenshots/offline-demo.png">
    <img src="docs/screenshots/market-insights.gif" alt="Simulated Market Insights dashboard. Lines connect Bitcoin and Ethereum price moves on the left to a joint alert on the right.">
  </picture>
</a>

## Why EdgeForager?

**Autonomous research you can verify.** Give your agents a [research mandate](docs/mandates.md) once. They monitor markets on your schedule, investigate changes and cite the evidence behind each finding. A separate reviewer [checks the analyst’s claims](docs/validation.md) and can block conclusions the evidence doesn’t support. EdgeForager never places trades.

**Reduce alpha leakage.** NVIDIA OpenShell isolates [collection, analysis and verification](#architecture) in three sandboxes. Whether your agents use a local model or [OpenAI’s GPT-OSS on Bedrock](docs/getting-started.md#gpt-oss), only the collector can contact market data providers. They see approved symbols and search terms. Your private thesis and positions stay out of those requests.

**Free, open source and under your control.** Run the dashboard, agents and [model](docs/private-model.md) locally. No EdgeForager account, subscription or connection to our servers is required. You can inspect, modify and share the code under [Apache 2.0](LICENSE).

## Install and get started

**Linux or Apple silicon** — Run these lines in Bash or zsh to install the latest stable release. Repeat the second line in each new terminal.

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
export PATH="$HOME/.local/share/edgeforager:$PATH"
```

**Windows 11** — Download `edgeforager-windows.cmd` from a [release](https://github.com/weijianzhg/edgeforager/releases) that includes it. Double-click it and follow the [experimental WSL 2 setup](docs/wsl.md). The installer configures the watches and opens the dashboard.

### Try the offline demo

```bash
edgeforager demo
```

<details>
<summary>Run the demo from Windows PowerShell</summary>

```powershell
wsl.exe -d EdgeForager -u edgeforager --cd ~ --exec ./.local/share/edgeforager/edgeforager demo
```

</details>

Open [Market Insights](http://127.0.0.1:18896/). After eight seconds, gold and silver jump together. Select **Why &amp; evidence** to pause the replay and compare three time windows. The 22 markets are simulated and the AI explanation is recorded. You don’t need a profile, model, gateway or internet connection. Press Ctrl+C to stop.

### Start a live watch

Live prices come through NVIDIA OpenShell. On [Linux](docs/getting-started.md#prepare-for-analyst-scans) or [Apple silicon](docs/macos.md#prepare-for-local-scans), set up the gateway once. The Windows installer handles this for you. Polymarket and Kalshi price alerts run without a model. Live Market Insights uses your configured [chat model](docs/private-model.md) and Node 24 or later.

- **Linux or Mac** — Run `edgeforager setup`, accept both watches and choose a chat model. Press **s** to leave Market Insights paused. Run `edgeforager dashboard` and leave the terminal open.
- **Windows 11** — The installer opens the dashboard with both watches configured.

Open [Projects](http://127.0.0.1:18895/#/projects) to [ask a question or schedule research](docs/features.md#ask-a-question-or-schedule-a-project). Choose **New project** and enter a title. Work with OpenClaw inside the project to refine instructions, add feeds or test an idea on the full public snapshot. In **Team**, use one shared model or choose local models by role. If the snapshot is missing or older than 30 seconds, chat refreshes it through OpenShell. Try “Give me a market briefing every weekday at 8 am.” Edit the task, days, times or feeds directly in the draft and confirm once.

In [Findings](http://127.0.0.1:18895/#/findings), select **Start research**. After the first scan, open [**Market Insights**](market-alerts/README.md#switch-to-live-readings) to see your readings. If you skipped model selection, rerun `edgeforager setup` to choose a model and enable Market Insights under **Projects**.

[Run Mo on your desktop](docs/mascot.md#desktop-pet) to check activity, start or pause research and open the dashboard on Linux or Apple silicon (experimental).

### Build from source

Clone this repository and follow the build instructions for [Linux](docs/rust-install.md#ubuntu-build-tools) or [Apple silicon](docs/macos.md#install-the-analyst-from-source). Run `./install.sh` from the repository root, then use the PATH line above. On Windows, extract the source ZIP and double-click `Install.cmd`.

To try the demo directly from source on Linux or Apple silicon, run `cargo run --locked -- demo`. The first build may download dependencies.

## Use with your existing agent

https://github.com/user-attachments/assets/6fc1b3a1-fdba-4ec8-86b5-fe268218c2ba

[Set up alerts in OpenClaw or Pi](docs/agent-workflows.md) · [Install the CLI for one-off checks](#install-and-get-started)

**OpenClaw** — If your agent can run the CLI, install the [EdgeForager Market Research skill on ClawHub](https://clawhub.ai/weijianzhg/skills/edgeforager-sources) to investigate a question and draft a follow-up mandate. The public skill has no permission to start monitoring.

```sh
openclaw skills install @weijianzhg/edgeforager-sources
```

Alternatively, connect the MCP tools directly.

```sh
openclaw mcp add edgeforager --command "$(command -v edgeforager)" --arg sources --arg mcp
openclaw mcp probe edgeforager
```

**Pi**

```sh
pi mcp add edgeforager -- "$(command -v edgeforager)" sources mcp
pi mcp list
```

**[LangChain and other MCP clients](docs/sources.md#connect-an-agent)** can start the same MCP server over stdio. After connecting your agent, try this question in a fresh session.

> Use EdgeForager to check the US 10-year minus 2-year Treasury spread. Did it widen over the last week and the last 30 days? Show the dates and changes in basis points.

Check the answer against [FRED’s T10Y2Y series](https://fred.stlouisfed.org/series/T10Y2Y). The two periods can point in opposite directions. Providers see public queries and your IP. The MCP server can read saved source history in the selected profile, and your agent’s model can see tool results. [How to isolate your profile](docs/sources.md#connect-an-agent)

## Contribute

Our [vision](VISION.md) is a research desk that follows a question for months and shows which evidence changed its conclusions. Today it can watch markets and start an investigation. Next on the [roadmap](ROADMAP.md), we want a reviewer to challenge a forecast, record any disagreement and check the outcome without another prompt.

**Start with the offline demo**, then choose a way to contribute.

- **Bring a research question.** [Share a case](https://github.com/weijianzhg/edgeforager/discussions) that could fool the analyst. Describe what was known at the time and what happened next. Use public or invented data, or [turn it into a repeatable watch](docs/mandates.md).
- **Test a setup.** Follow the [compatibility guide](docs/compatibility-testing.md) and [report your results](https://github.com/weijianzhg/edgeforager/issues/new/choose) with your platform, version and steps to reproduce.
- **Change the code.** [Pick a first issue](https://github.com/weijianzhg/edgeforager/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22), [find the relevant files](CONTRIBUTING.md#find-the-right-code), [run the tests](CONTRIBUTING.md#run-the-tests) and [open a pull request](CONTRIBUTING.md#before-opening-a-pull-request).

[Verify a release](SECURITY.md#verify-a-release) · [Report security issues privately](SECURITY.md) · [How decisions are made](GOVERNANCE.md) · [Changelog](CHANGELOG.md)

## Native support

| Platform | Status | What you need for live scans |
| --- | --- | --- |
| Ubuntu 24.04 · Intel or AMD x64 | Supported | [Linux gateway](docs/getting-started.md#prepare-for-analyst-scans) |
| Ubuntu 24.04 · ARM64, including DGX Spark | Supported | [Linux gateway](docs/getting-started.md#prepare-for-analyst-scans) |
| macOS · Apple silicon | Supported | [Local gateway and coreutils](docs/macos.md) |
| macOS · Intel | Unsupported | No installer |
| Windows 11 · WSL 2 | Experimental | [WSL 2 installer](docs/wsl.md) · ARM64 tested, x64 unverified |

- **Offline** — Replay simulated markets and inspect saved research.
- **Live** — Collect from [public sources](docs/sources.md) while the computer is awake and the watcher is running. Use local notifications or [pair Telegram](docs/telegram.md). Automatic spare-capacity studies and systemd timers require Linux.
- **AI research** — Choose a [local model](docs/private-model.md) or [Amazon Bedrock](docs/getting-started.md#amazon-bedrock). If you choose Bedrock, AWS receives your [prompts and evidence](docs/faq.md#who-sees-my-research-question) and charges may apply.

## Architecture

Only OpenShell A can contact market data providers. For custom questions, OpenShell C plans checks before the analyst in B sees the evidence. After B responds, C combines rule checks with an independent OpenClaw review. The Rust host routes model calls for B and C, repeats the calculations and makes the final decision.

[![OpenShell A collects public data. OpenClaw in B investigates a saved copy. OpenClaw reviewers and a rules worker in C check the answer. The host routes model calls for B and C and saves the result.](docs/market-scan.svg)](docs/market-scan.svg)

[Architecture guide](ARCHITECTURE.md) · [Research reports](docs/reports/README.md) · [OpenClaw Challenge](SUBMISSION-DRAFT.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)
