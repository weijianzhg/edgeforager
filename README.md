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

The **private analyst** is the default installation on Linux and Apple silicon. It includes a local research dashboard, OpenShell scans and Telegram alerts. Intel Macs get the **desktop version**, which runs in the background and prints a private dashboard link. Open either dashboard in a browser on the same computer.

This grid covers current builds. The published v0.3.0 installer includes only the desktop watch. The new default takes effect with the next release.

| Operating system | Processor | Browser dashboard and offline tools | OpenShell analyst and Telegram |
|---|---|---|---|
| Linux (Ubuntu 24.04) | Intel or AMD x64 | Yes | Yes |
| Linux (Ubuntu 24.04) | ARM64, including DGX Spark | Yes | Yes |
| macOS | Apple silicon (ARM64) | Yes | [Yes](docs/macos.md) |
| macOS | Intel x64 | Yes | No |

**Windows is currently unsupported.** The [universal Mac download](.github/workflows/release.yml) includes both architectures.

- **All desktops** support [ticker analysis, prediction watches and startup at sign-in](docs/desktop.md). Setup needs OpenClaw and a local or hosted model.
- **Linux and macOS** support [34 public data sources](docs/sources.md), snapshots, MCP, [planning and offline replay](docs/getting-started.md#desktop-and-private-analyst-commands) without a GPU or model.
- **Private analyst** builds on [Linux](docs/getting-started.md#prediction-market-watch) and [Apple silicon](docs/macos.md) add private research cards, scheduled scans, independent sandbox checks and [Telegram alerts](docs/telegram.md). Live research needs a connected OpenShell gateway. On Linux, the [automatic gateway installer](docs/linux-gpu.md) needs KVM and systemd user services.

[Setup](docs/desktop.md#run-setup) checks NVIDIA and AMD GPUs on Linux and unified memory on Apple silicon. It suggests a local model with at least 8 GiB of dedicated GPU memory or 16 GiB of unified memory on Apple silicon or DGX Spark. Actual memory requirements vary by model.

## Commands

After [installation](#install-and-get-started), use the same commands in Bash or zsh. The directory first on your PATH selects the installation. Run setup first. Pair Telegram before sending a test.

| Command | [Private analyst](docs/getting-started.md#prediction-market-watch) | Desktop version |
|---|---|---|
| `edgeforager setup` | Create or edit a private profile | Choose a model, ticker and optional watch |
| `edgeforager dashboard` | Serve the research dashboard | Start the local dashboard if needed and print its private link |
| `edgeforager run` | Analyze one snapshot | Analyze the saved ticker once |
| `edgeforager watch` | Repeat scans on the saved schedule | Start the dashboard with the enabled prediction watch |
| `edgeforager alerts pair` | Pair a private Telegram chat | Unavailable |
| `edgeforager alerts test` | Send one test to the paired chat | Unavailable |

On Linux and Apple silicon, the desktop and analyst are separate installations. Use the [analyst launcher](docs/getting-started.md#desktop-and-private-analyst-commands) for all six commands. Desktop `watch` respects a paused or deleted watch.

## Watch Polymarket and Kalshi

The starter watch checks politics, elections, AI and economic contracts every ten minutes without calling a model. The [desktop dashboard](docs/desktop.md) shows price moves, liquidity on both sides and a related headline or venue rule when available. The [Private analyst](docs/getting-started.md#prediction-market-watch) can also send Telegram alerts.

The watch is available in [desktop releases](https://github.com/weijianzhg/edgeforager/releases) starting with v0.3.0 for Linux and macOS.

<details>
<summary>Watch a 36-second demo with simulated prices</summary>

https://github.com/user-attachments/assets/6c54886a-1bb8-4ebe-921a-019a301535dc

</details>

## What would trigger an alert?

Suppose a contract on a June rate cut goes from **40¢ to 47¢** on Polymarket. That’s a **17.5% relative rise**. EdgeForager compares each contract with its previous price on the same venue, then checks for at least $100 available at both the best YES ask and the best NO ask.

![Illustrative alert for a simulated June rate cut contract showing the price move, liquidity and venue rules](docs/screenshots/prediction-example.jpg)

The first scan records a baseline. [Later scans](docs/operations.md#prediction-market-price-alerts) flag moves strictly over 15% with both prices from 10¢ to below 90¢. A related story gives background. It cannot establish why the price changed.

**On first setup**, press Enter to keep the watch or answer **no** to skip it. You can edit, pause or delete it later. Existing profiles keep their settings.

<details>
<summary>See a stock research card and its Telegram alert</summary>

At 16:51 UTC on 22 December 2026, EdgeForager recorded CoreWeave (CRWV) at **$52.015**, down **5.19%** from the previous close. The Linux analyst flagged the move for review. The Findings card shows an estimated edge of 52.83 basis points before costs and 42.83 after costs.

[![Findings flags CRWV for review at 16:51:03 UTC with a score of 89.3 out of 100 and a cost estimate of 10 basis points.](docs/screenshots/findings.png)](docs/screenshots/findings.png)

Four minutes later, the Linux analyst sent the [Telegram alert](docs/telegram.md) below. It compares CRWV with QQQ and suggests what to check if the price drops below the **$51.70** session low. Beside it, the [live dashboard](docs/desktop.md) for Linux and macOS shows the same saved quote with an example summary.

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

**Private market research with OpenShell and OpenClaw** is the default on Apple silicon and Linux in releases after v0.3.0. The same installer selects the desktop dashboard on Intel Macs. You can install without a GitHub account, Rust or a source checkout.

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
```

**Check the version printed by the installer.** Through v0.3.0, follow the printed desktop setup command. For the new analyst installer, follow the prerequisites for [Apple silicon](docs/macos.md) or [Linux](docs/getting-started.md#prepare-for-analyst-scans). Live scans need a local OpenShell gateway. Then run these commands in your terminal.

```bash
export PATH="$HOME/.local/share/edgeforager-analyst:$PATH"
edgeforager setup
edgeforager dashboard
```

Open [Findings](http://127.0.0.1:18895/) and choose **Start research**. To get phone notifications, [pair Telegram](docs/telegram.md). Run `edgeforager upgrade` or `edgeforager uninstall` to manage the selected installation. Both keep your profile and research.

**Prefer just the desktop dashboard?** Use the [desktop installer option](docs/desktop.md#install-the-package). It installs separately and keeps existing desktop bookmarks and sign-in preferences. Setup uses [OpenClaw](https://docs.openclaw.ai/install) and prints a private browser link.

### Build from source

To build the private analyst before the next release, follow the [Apple silicon](docs/macos.md#install-the-analyst-from-source) or [Linux](docs/getting-started.md#desktop-and-private-analyst-commands) instructions. For the desktop dashboard, use the commands below. Building from source requires stable Rust, Cargo and a C compiler (Xcode Command Line Tools on macOS or CMake and binutils on Linux). Setup requires [OpenClaw](https://docs.openclaw.ai/install).

**macOS and Linux**

For the desktop, use Rust and Cargo 1.89.0 or newer on macOS and 1.94.1 or newer on Linux. If Cargo cannot parse edition 2024, run `rustup update stable` (or `brew upgrade rust` for Homebrew Rust) before installing. The installer can use an installed stable toolchain without changing your default.

```bash
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
./install.sh
export PATH="$HOME/.local/share/edgeforager:$PATH"
edgeforager setup
```

In a new terminal, repeat the PATH line to use the [short commands](#commands). The installers leave your shell settings unchanged.

## How a market scan works

For research cards, scheduled scans and Telegram alerts, see the [private analyst guide](docs/getting-started.md#from-live-quotes-to-a-research-card). OpenClaw investigates your question using saved quotes and news. NVIDIA OpenShell separates collection, analysis and verification so the analyst cannot change the original evidence or grade its own answer.

[![The Rust host saves public data from the collector, gives OpenClaw a copy with private instructions, repeats the verifier’s checks and sends results to the local dashboard and optional Telegram alerts.](docs/market-scan.jpg)](docs/market-scan.jpg)

[Architecture](ARCHITECTURE.md) · [Example reports](docs/reports/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)

## Get involved

- [Share your setup](https://github.com/weijianzhg/edgeforager/discussions/categories/show-and-tell) or [ask a question](https://github.com/weijianzhg/edgeforager/discussions/categories/q-a). Keep private dashboard links, credentials and positions out of public posts.
- [Choose a good first issue](https://github.com/weijianzhg/edgeforager/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) or [test a model or operating system](docs/compatibility-testing.md).
