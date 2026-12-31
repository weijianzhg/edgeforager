<h1 align="center"><img src="src/assets/mo-solo.png" width="84" alt="Mo, the EdgeForager scout" align="middle"> EdgeForager</h1>

<p align="center">
  <a href="https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml/badge.svg?branch=main&amp;event=push" alt="CI on main" /></a>
  <a href="https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml"><img src="https://github.com/weijianzhg/edgeforager/actions/workflows/release.yml/badge.svg" alt="Installer checks" /></a>
  <a href="https://github.com/weijianzhg/edgeforager/releases/latest"><img src="https://img.shields.io/github/v/release/weijianzhg/edgeforager?cacheSeconds=300" alt="Latest release" /></a>
  <a href="https://www.bestpractices.dev/en/projects/18868/baseline-1"><img src="https://www.bestpractices.dev/projects/18868/baseline" alt="OpenSSF Baseline Level 1" /></a>
</p>

<p align="center">
  <strong>Run autonomous market research agents on your own computer.</strong><br>
  <a href="#install-and-get-started">Try the demo</a> · <a href="#use-with-your-existing-agent">OpenClaw and Pi</a> · <a href="docs/getting-started.md">Docs</a> · <a href="#contribute">Contribute</a>
</p>

<a name="why-edgeforager"></a>

Tell EdgeForager what to watch. It investigates market moves and shows you the evidence. A separate reviewer can flag unsupported conclusions. EdgeForager never places trades.

<a href="#try-the-offline-demo">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/screenshots/offline-demo.png">
    <img src="docs/screenshots/market-insights.gif" alt="Simulated Market Insights dashboard. Lines connect Bitcoin and Ethereum price moves on the left to a joint alert on the right.">
  </picture>
</a>

## Install and get started

On Linux or Apple silicon, run these commands in Bash or zsh. [Windows 11 setup](docs/wsl.md) is experimental.

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
export PATH="$HOME/.local/share/edgeforager:$PATH"
```

### Try the offline demo

```bash
edgeforager demo
```

Open [Market Insights](http://127.0.0.1:18896/). When gold and silver jump together, select **Why &amp; evidence**. The prices are simulated and the explanation is recorded. No account or model needed. Press Ctrl+C to stop.

### Start a live watch

[Set up OpenShell](docs/getting-started.md#prediction-market-watch), then run `edgeforager setup` and `edgeforager dashboard`. Select **Start research** in [Findings](http://127.0.0.1:18895/). The Polymarket and Kalshi price watch works without a model.

## Use with your existing agent

> Check NVDA against QQQ every minute. Alert me if NVDA trails QQQ by at least two percentage points since the previous close.

- **Get alerts in the same chat.** [Connect OpenClaw or Pi](docs/agent-workflows.md), review the plan with `/ef review` and decide when to start. [OpenClaw plugin](https://clawhub.ai/weijianzhg/plugins/edgeforager)
- **Ask a question once.** Use the [OpenClaw skill](https://clawhub.ai/weijianzhg/skills/edgeforager-sources) or [MCP tools](docs/sources.md#connect-an-agent) for read-only checks.

<details>
<summary>Watch the OpenClaw demo · 38 seconds · Simulated prices</summary>

https://github.com/user-attachments/assets/6fc1b3a1-fdba-4ec8-86b5-fe268218c2ba

</details>

## Contribute

We’re building an [autonomous research desk](VISION.md). Our next goal is to [follow up on a forecast](ROADMAP.md) and check it against what happened.

[Repeat the silver study](https://github.com/weijianzhg/edgeforager/issues/133) · [Pick a first issue](https://github.com/weijianzhg/edgeforager/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) · [Contributing guide](CONTRIBUTING.md)

<details>
<summary>Platforms, source builds and privacy</summary>

### Native support

Ubuntu 24.04 on x64 or ARM64, including DGX Spark, and [Apple silicon Macs](docs/macos.md). [Windows 11 via WSL 2](docs/wsl.md) is experimental. Intel Macs are unsupported.

### Build from source

Follow the [Linux](docs/rust-install.md#ubuntu-build-tools) or [Mac](docs/macos.md#install-the-analyst-from-source) guide. Run `cargo run --locked -- demo` to try the demo from source.

### Architecture

OpenShell separates collection, analysis and review. Providers see public queries. Choose a [local model](docs/private-model.md) to keep analysis on your computer. Hosted models can receive prompts and evidence and may charge for requests. [Architecture](ARCHITECTURE.md) · [Privacy](docs/faq.md#who-sees-my-research-question)

</details>

[Website](https://tunedtensor.com/edgeforager) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)
