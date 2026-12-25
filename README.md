# EdgeForager

[![CI on main](https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml?query=branch%3Amain)
[![Installer checks](https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml/badge.svg)](https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml)
[![Latest release](https://img.shields.io/github/v/release/weijianzhg/edgeforager)](https://github.com/weijianzhg/edgeforager/releases/latest)

<a href="docs/mascot.md"><img align="right" src="src/assets/mo-solo.png" width="104" alt="Mo, the EdgeForager scout"></a>

**EdgeForager is a free, open-source AI market research analyst you run on your own computer.** Choose the markets you follow and the questions you want to investigate. EdgeForager watches for changes, saves the evidence and checks whether the data supports an idea. It has no wallet or signing keys and never places orders.

[Install](#install-and-get-started) · [Native support](#native-support) · [Commands](#commands) · [Market data sources](docs/sources.md) · [Example reports](docs/reports/README.md) · [FAQ](docs/faq.md) · [Website](https://tunedtensor.com/edgeforager)

## What can I use it for?

- **Monitor.** Watch Polymarket and Kalshi for price moves and check how much is available at the best YES and NO prices. You can also follow stocks, ETFs, commodities and crypto.
- **Investigate.** Ask a question such as “Did CoreWeave fall more than QQQ today?” The private analyst uses OpenClaw to review saved quotes and news. Each research card shows the evidence and what could change the conclusion.
- **Verify.** A separate program checks the original data. For [supported studies and Base price gaps](docs/validation.md), you can also test an idea against historical observations. Too little data is a valid reason to leave a question open.

**An example from our research.** Did prediction markets forecast the direction of silver prices better than the morning trend? In January and February 2026, the market got 18 of 28 days right and the trend got 17. We set aside 12 days in March for testing. Both got five right. [Read the silver study](docs/reports/2026-12-21-muse-vs-inkling.md#what-we-tested).

**Privacy.** With a local model, private research instructions stay on your machine. Data providers can see public requests such as ticker symbols and search terms. Hosted models receive the prompts and evidence you send them. [What leaves your machine](docs/faq.md#who-sees-my-research-question)

## Native support

**One installation includes the private analyst, browser dashboard, OpenShell worker, offline tools and Telegram alerts.** The table describes the complete package. The published v0.3.0 installer predates this package.

| Operating system | Processor | Full package | Host requirements |
|---|---|---|---|
| Linux (Ubuntu 24.04) | Intel or AMD x64 | Supported | [Linux gateway](docs/getting-started.md#prepare-for-analyst-scans) |
| Linux (Ubuntu 24.04) | ARM64, including DGX Spark | Supported | [Linux gateway](docs/getting-started.md#prepare-for-analyst-scans) |
| macOS | Apple silicon (ARM64) | Supported | [Local Mac gateway and coreutils](docs/macos.md) |
| macOS | Intel x64 | Unsupported | No installer |
| Windows | All processors | Unsupported | No installer |

- **Works offline** with the bundled replay data, planning tools and saved research. [34 public data sources](docs/sources.md) need network access.
- **Live scans** need a connected OpenShell gateway. Apple silicon runs the sandboxes locally without a separate Linux computer. Model-backed research also needs a [configured model](docs/private-model.md). The starter price watch needs no model.
- **Telegram** requires [pairing a bot](docs/telegram.md). Sending a test contacts Telegram. Local notifications work without a bot.
- **Background scans** run while the computer is awake and the watcher is running. The optional systemd timers and automatic spare-capacity studies require Linux.

## Commands

Use the same commands in Bash or zsh on every supported host. Run setup first.

| Command | What it does |
|---|---|
| `edgeforager setup` | Create or edit your private profile |
| `edgeforager dashboard` | Serve the local research dashboard at [127.0.0.1:18895](http://127.0.0.1:18895/) |
| `edgeforager run` | Analyze one snapshot |
| `edgeforager watch` | Repeat scans on the saved schedule |
| `edgeforager alerts pair` | Pair a private Telegram chat |
| `edgeforager alerts test` | Send one test to the paired chat |

## Watch Polymarket and Kalshi

The starter watch checks politics, elections, AI and economic contracts every ten minutes without calling a model. Review price moves, liquidity and related headlines in [Alerts](docs/operations.md#prediction-market-price-alerts). You can also receive [Telegram notifications](docs/telegram.md).

<details>
<summary>Watch a 36-second demo with simulated prices</summary>

https://github.com/user-attachments/assets/6c54886a-1bb8-4ebe-921a-019a301535dc

</details>

## What would trigger an alert?

Suppose a contract on a June rate cut goes from **40¢ to 47¢** on Polymarket. That’s a **17.5% relative rise**. EdgeForager compares each contract with its previous price on the same venue, then checks for at least $100 available at both the best YES ask and the best NO ask.

![Illustrative alert for a simulated June rate cut contract showing the price move, liquidity and venue rules](docs/screenshots/prediction-example.jpg)

The first scan records a baseline. [Later scans](docs/operations.md#prediction-market-price-alerts) flag moves strictly over 15% with both prices from 10¢ to below 90¢. A related story gives background. It cannot establish why the price changed.

**On first setup**, press Enter to accept the watch and Enter again to save with local notifications. You can edit, pause or delete it later. For model-backed research, answer **no** to choose your markets and model in the [setup wizard](docs/desktop.md#run-setup).

<details>
<summary>See a stock research card and its Telegram alert</summary>

At 16:51 UTC on 22 December 2026, EdgeForager recorded CoreWeave (CRWV) at **$52.015**, down **5.19%** from the previous close. The analyst flagged the move for review. The Findings card shows an estimated edge of 52.83 basis points before costs and 42.83 after costs.

[![Findings flags CRWV for review at 16:51:03 UTC with a score of 89.3 out of 100 and a cost estimate of 10 basis points.](docs/screenshots/findings.png)](docs/screenshots/findings.png)

Four minutes later, the analyst sent the [Telegram alert](docs/telegram.md) below. It compares CRWV with QQQ and suggests what to check if the price drops below the **$51.70** session low. Beside it, the [dashboard](docs/desktop.md) shows the same saved quote with an example summary.

<table>
  <tr>
    <th width="38%">Live dashboard</th>
    <th width="62%">Alert received in Telegram</th>
  </tr>
  <tr>
    <td valign="top"><a href="docs/screenshots/quote.png"><img src="docs/screenshots/quote.png" alt="Live dashboard showing CRWV at $52.015, down 5.19% from the $54.86 previous close at 16:51 UTC."></a></td>
    <td valign="top"><a href="docs/screenshots/telegram-alert.jpg"><img src="docs/screenshots/telegram-alert.jpg" alt="EdgeForager alert in Telegram showing CRWV down 5.19%, 3.52 percentage points behind QQQ, and suggesting a check near the $51.70 session low."></a></td>
  </tr>
</table>

</details>

<details>
<summary>See how to limit research scans and Telegram alerts to working hours</summary>

[![Settings → Working hours lets you set a daily start and end time for research and automatic alerts.](docs/screenshots/working-hours.png)](docs/screenshots/working-hours.png)

</details>

## Explore more market data

Open **Data providers** on your local dashboard to choose from [34 public data sources](docs/sources.md). Check interest rates, company filings or energy prices alongside prediction markets. Save a snapshot to compare readings over time.

EdgeForager connects directly to the providers using native Rust connectors built into the binary — no Python, API keys, or extra packages required. Available in [source builds](#build-from-source) (the v0.3.0 installers include the prediction market watch and predate these tools).

## Install and get started

[Installation by environment](docs/getting-started.md) · [Features and dashboard](docs/features.md) · [Run autonomous scans](#how-a-market-scan-works)

**Private market research with OpenShell and OpenClaw**

The full installer ships with the first release after v0.3.0. If [the latest release](https://github.com/weijianzhg/edgeforager/releases/latest) is still v0.3.0, use a [current build](#build-from-source). The older installer only provides the original quote dashboard.

For the new release, run this on a supported host. The installer checks the download and installs it in your account. It needs no Rust toolchain or source checkout.

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
```

Follow the [Apple silicon](docs/macos.md) or [Linux](docs/getting-started.md#prepare-for-analyst-scans) prerequisites for live research. Then run these commands.

```bash
export PATH="$HOME/.local/share/edgeforager:$PATH"
edgeforager setup
edgeforager dashboard
```

Keep the terminal open. In a browser on the same computer, open [Findings](http://127.0.0.1:18895/) and choose **Start research**. Check **Alerts** after the first scan. [Pair Telegram](docs/telegram.md) for phone notifications.

Repeat the PATH line in new terminals. [Upgrade or uninstall](docs/desktop.md#upgrade-or-uninstall) keeps your profile and research.

### Build from source

Clone this repository and enter the checkout. On [Apple silicon](docs/macos.md#install-the-analyst-from-source), prepare the worker build tools first. On [Linux](docs/rust-install.md#ubuntu-build-tools), install the Rust build tools. Run `./install.sh` and use the same setup and dashboard commands above.

## How a market scan works

For research cards, scheduled scans and Telegram alerts, see the [private analyst guide](docs/getting-started.md#from-live-quotes-to-a-research-card). OpenClaw investigates your question using saved quotes and news. NVIDIA OpenShell separates collection, analysis and verification so the analyst cannot change the original evidence or grade its own answer.

[![The Rust host saves public data from the collector, gives OpenClaw a copy with private instructions, repeats the verifier’s checks and sends results to the local dashboard and optional Telegram alerts.](docs/market-scan.jpg)](docs/market-scan.jpg)

[Architecture](ARCHITECTURE.md) · [Example reports](docs/reports/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)

## Get involved

- [Share your setup](https://github.com/weijianzhg/edgeforager/discussions/categories/show-and-tell) or [ask a question](https://github.com/weijianzhg/edgeforager/discussions/categories/q-a). Keep private dashboard links, credentials and positions out of public posts.
- [Choose a good first issue](https://github.com/weijianzhg/edgeforager/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) or [test a model or operating system](docs/compatibility-testing.md).
