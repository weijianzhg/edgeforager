# EdgeForager

[![CI on main](https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml?query=branch%3Amain)
[![Desktop installer checks](https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml/badge.svg)](https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml)
[![Latest release](https://img.shields.io/github/v/release/weijianzhg/edgeforager)](https://github.com/weijianzhg/edgeforager/releases/latest)
[![Open issues](https://img.shields.io/github/issues/weijianzhg/edgeforager)](https://github.com/weijianzhg/edgeforager/issues)
[![Open bugs](https://img.shields.io/github/issues/weijianzhg/edgeforager/bug?label=bugs)](https://github.com/weijianzhg/edgeforager/issues?q=is%3Aissue+is%3Aopen+label%3Abug)
[![Open pull requests](https://img.shields.io/github/issues-pr/weijianzhg/edgeforager)](https://github.com/weijianzhg/edgeforager/pulls)

<a href="docs/mascot.md"><img align="right" src="src/assets/mo-solo.png" width="104" alt="Mo, the EdgeForager scout"></a>

**EdgeForager is a free, open-source AI market research analyst you run on your own computer.** Choose the markets you follow and the questions you want to investigate. EdgeForager watches for changes, saves the evidence and checks whether the data supports an idea. It has no wallet or signing keys and never places orders.

[Install](#install-and-get-started) · [Native support](#native-support) · [Commands](#commands) · [Health and coverage](#health-and-test-coverage) · [Market data sources](docs/sources.md) · [Example reports](docs/reports/README.md) · [FAQ](docs/faq.md) · [Website](https://tunedtensor.com/edgeforager)

## What can I use it for?

- **Monitor.** Watch Polymarket and Kalshi for price moves and check how much is available at the best YES and NO prices. You can also follow stocks, ETFs, commodities and crypto.
- **Investigate.** Ask a question such as “Did CoreWeave fall more than QQQ today?” The Linux analyst uses OpenClaw to review saved quotes and news. Each research card shows the evidence and what could change the conclusion.
- **Verify.** A separate program checks the original data. For [supported studies and Base price gaps](docs/validation.md), you can also test an idea against historical observations. Too little data is a valid reason to leave a question open.

**An example from our research.** Did prediction markets forecast the direction of silver prices better than the morning trend? In January and February 2026, the market got 18 of 28 days right and the trend got 17. We set aside 12 days in March for testing. Both got five right. [Read the silver study](docs/reports/2026-12-21-muse-vs-inkling.md#what-we-tested).

**Privacy.** With a local model, private research instructions stay on your machine. Data providers can see public requests such as ticker symbols and search terms. Hosted models receive the prompts and evidence you send them. [What leaves your machine](docs/faq.md#who-sees-my-research-question)

## Native support

This grid covers [current builds](#build-from-source). The v0.3.0 installers include the desktop watch and predate the shared commands and offline tools. Only features that run on the listed host count here.

| Operating system | Processor | Desktop and offline tools | OpenShell analyst and Telegram | Desktop installer check |
|---|---|---|---|---|
| Linux (Ubuntu 24.04) | Intel or AMD x64 | Yes | Yes | Passed |
| Linux (Ubuntu 24.04) | ARM64, including DGX Spark | Yes | Yes | Passed on ARM64 |
| macOS | Apple silicon (ARM64) | Yes | No | Passed |
| macOS | Intel x64 | Yes | No | Built only |
| Windows PowerShell | Intel or AMD x64 | Yes | No | Passed |
| Windows PowerShell | ARM64 | Yes | No | Passed |

- **All desktops** support [ticker analysis, prediction watches and startup at sign-in](docs/desktop.md). Setup needs OpenClaw and a local or hosted model.
- **All six targets** support [34 public data sources](docs/sources.md), snapshots, MCP, [planning and offline replay](docs/getting-started.md#desktop-and-linux-analyst-commands) without a GPU or model.
- **Linux analyst** builds add private research cards, scheduled scans, independent sandbox checks and [Telegram alerts](docs/telegram.md). Live research needs a connected OpenShell gateway. The [automatic gateway installer](docs/linux-gpu.md) needs KVM and systemd user services.

[Setup](docs/desktop.md#run-setup) checks NVIDIA and AMD GPUs on Linux and Windows, plus Intel Arc on Windows. It suggests a local model with at least 8 GiB of dedicated GPU memory or 16 GiB of unified memory on Apple silicon or DGX Spark. Actual memory requirements vary by model.

## Commands

After [installing a current build](#build-from-source), use the same commands in Bash, zsh and PowerShell. Choose the column for the program on your PATH. Run setup first. Pair Telegram before sending a test.

| Command | Installed desktop on all six targets | [Linux analyst](docs/getting-started.md#prediction-market-watch) |
|---|---|---|
| `edgeforager setup` | Choose a model, ticker and optional watch | Create or edit a private profile |
| `edgeforager dashboard` | Start the dashboard or show its private link | Serve the research dashboard |
| `edgeforager run` | Analyze the saved ticker once | Analyze one snapshot |
| `edgeforager watch` | Start the dashboard with the enabled prediction watch | Repeat scans on the saved schedule |
| `edgeforager alerts pair` | Unavailable | Pair a private Telegram chat |
| `edgeforager alerts test` | Unavailable | Send one test to the paired chat |

On Linux, the desktop and analyst are separate installations. Use the [analyst launcher](docs/getting-started.md#desktop-and-linux-analyst-commands) for all six commands. Desktop `watch` respects a paused or deleted watch.

## Watch Polymarket and Kalshi

The starter watch checks politics, elections, AI and economic contracts every ten minutes without calling a model. The [desktop dashboard](docs/desktop.md) shows price moves, liquidity on both sides and a related headline or venue rule when available. The [Linux analyst](docs/getting-started.md#prediction-market-watch) can also send Telegram alerts.

The watch is available in [desktop releases](https://github.com/weijianzhg/edgeforager/releases) starting with v0.3.0 for Linux, macOS and Windows.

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

Four minutes later, the Linux analyst sent the [Telegram alert](docs/telegram.md) below. It compares CRWV with QQQ and suggests what to check if the price drops below the **$51.70** session low. Beside it, the [live dashboard](docs/desktop.md) for Linux, macOS and Windows shows the same saved quote with an example summary.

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
<summary>See how to limit Linux research scans and Telegram alerts to working hours</summary>

[![Settings → Working hours lets you set a daily start and end time for research and automatic alerts.](docs/screenshots/working-hours.png)](docs/screenshots/working-hours.png)

</details>

## Explore more market data

Open **Data providers** on your local dashboard to choose from [34 public data sources](docs/sources.md). Check interest rates, company filings or energy prices alongside prediction markets. Save a snapshot to compare readings over time.

EdgeForager connects directly to the providers using native Rust connectors built into the binary — no Python, API keys, or extra packages required. Available in [source builds](#build-from-source) (the v0.3.0 installers include the prediction market watch and predate these tools).

## Install and get started

[Installation by environment](docs/getting-started.md) · [Features and dashboard](docs/features.md) · [Run autonomous scans](#how-a-market-scan-works)

For **desktop monitoring and analysis on demand**, install the [latest public GitHub release](https://github.com/weijianzhg/edgeforager/releases/latest), then run the setup command printed by the installer. Installation needs no GitHub account, CLI or source checkout. Setup requires [OpenClaw](https://docs.openclaw.ai/install).

For **offline replay, validation and planning** on all three platforms, see [desktop and Linux analyst commands](docs/getting-started.md#desktop-and-linux-analyst-commands). These commands require a current source build.

For **scheduled scans and Telegram alerts**, go directly to the [Linux analyst guide](docs/getting-started.md#prediction-market-watch). This workflow uses OpenClaw and a connected NVIDIA OpenShell gateway.

**macOS** (Apple Silicon and Intel) **and Linux** (x64 and ARM64)

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
```

Current installers print a PATH command followed by `edgeforager setup`. Releases through v0.3.0 print `~/.local/share/edgeforager-live/edgeforager live --setup`.

**Windows** (PowerShell, x64 & ARM64)

```powershell
Invoke-RestMethod https://github.com/weijianzhg/edgeforager/releases/latest/download/install.ps1 | Invoke-Expression
```

The [installer](docs/desktop.md) automatically detects your operating system and processor architecture, verifies the SHA-256 checksum and installs EdgeForager under your account.

The [setup wizard](docs/desktop.md#run-setup) checks your hardware and recommends a local or hosted model. You can choose either. Hosted calls may incur charges. Approve the first ticker analysis, then press Enter at the watch prompt to enable prediction market scans on a new profile. Each scan can make hundreds of public requests, including Google News searches.

**[Upgrade or uninstall](docs/desktop.md#upgrade-or-uninstall)** with the installed desktop app's `upgrade` or `uninstall` command. Both keep your settings. On v0.3.0 and earlier, run `live stop`, repeat the installer command, then run `live start`. To try the watch without changing an existing profile, [use a separate profile](docs/desktop.md#try-the-watch-after-upgrading).

**Bookmark the private dashboard link** on the completion screen. It stays the same after a restart. You can close the terminal. The [live dashboard](docs/desktop.md#manage-the-dashboard) refreshes the quote every five minutes and only calls a model when you ask.

### Build from source

To try changes on `main` before the next tagged release, clone the repository and run the commands for your platform. Building from source requires stable Rust, Cargo and a C compiler (Xcode Command Line Tools on macOS, Visual Studio C++ Build Tools on Windows, or CMake and binutils on Linux). Setup requires [OpenClaw](https://docs.openclaw.ai/install).

**macOS and Linux**

Use Rust and Cargo 1.89.0 or newer on macOS and 1.94.1 or newer on Linux. If Cargo cannot parse edition 2024, run `rustup update stable` (or `brew upgrade rust` for Homebrew Rust) before installing. The installer can use an installed stable toolchain without changing your default.

```bash
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
./install.sh
export PATH="$HOME/.local/share/edgeforager:$PATH"
edgeforager setup
```

**Windows PowerShell**

```powershell
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
.\Install.cmd
$env:Path = "$env:LOCALAPPDATA\Programs\EdgeForager;$env:Path"
edgeforager setup
```

In a new terminal, repeat the PATH line to use the [short commands](#commands). The installers leave your shell settings unchanged. You can also download a prebuilt artifact from the latest [CI workflow run](docs/desktop.md#development-builds) instead of compiling locally.

## How a market scan works

For research cards, scheduled scans and Telegram alerts, see the [Linux analyst guide](docs/getting-started.md#from-live-quotes-to-a-research-card). OpenClaw investigates your question using saved quotes and news. NVIDIA OpenShell separates collection, analysis and verification so the analyst cannot change the original evidence or grade its own answer.

[![The Rust host saves public data from the collector, gives OpenClaw a copy with private instructions, repeats the verifier’s checks and sends results to the local dashboard and optional Telegram alerts.](docs/market-scan.jpg)](docs/market-scan.jpg)

[Architecture](ARCHITECTURE.md) · [Example reports](docs/reports/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)

## Health and test coverage

The CI badge tracks `main`. We measured [line coverage](CONTRIBUTING.md#measure-test-coverage) on Linux x64 on 25 December 2026 at [3be686a](https://github.com/weijianzhg/edgeforager/commit/3be686ad5eddd9357ee315c5e90b73be1ca1b8ff).

| Test suite | Passed | Line coverage |
|---|---:|---:|
| Rust under `rust/` including inline tests | 275 | 62.11% (15,935 / 25,658) |
| Dashboard JavaScript under `rust/web/` | 17 | 7.59% (187 / 2,463) |
| EC2 launcher | 2 | Unmeasured |

The standard run skipped two opt-in tests. OpenClaw memory passed separately. The live OpenShell gateway test remains unverified. The JavaScript suite leaves `app.js`, `reports.js` and `validation.js` uncovered.

At [7ad3ad7](https://github.com/weijianzhg/edgeforager/commit/7ad3ad798c13b1d414484b1c8f588372fdb6aa43), [Windows x64 CI](https://github.com/weijianzhg/edgeforager/actions/runs/51790856934) passed 129 Rust tests and checked the four desktop commands and offline replay in PowerShell. The [installer checks in the grid](https://github.com/weijianzhg/edgeforager/actions/runs/51790856908) exercised five native targets and verified the Intel slice of the universal Mac binary. These checks do not cover physical GPUs, sign-in after reboot, live inference or Telegram delivery.

## Get involved

- [Share your setup](https://github.com/weijianzhg/edgeforager/discussions/categories/show-and-tell) or [ask a question](https://github.com/weijianzhg/edgeforager/discussions/categories/q-a). Keep private dashboard links, credentials and positions out of public posts.
- [Choose a good first issue](https://github.com/weijianzhg/edgeforager/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) or [test a model or operating system](docs/compatibility-testing.md).
