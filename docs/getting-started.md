# Installation by environment

[README](../README.md) · [Features and dashboard](features.md) · [FAQ](faq.md) · [Troubleshooting](#troubleshooting)

Start with Market Insights and a Polymarket and Kalshi watch on your own computer. On Windows 11, follow the [experimental WSL 2 instructions](wsl.md). On Linux and [Apple silicon Macs](macos.md), the [standard installer](../README.md#install-and-get-started) provides the complete package. Intel Macs are unsupported. Use the PATH command printed by the installer. For a checkout or extracted package, replace `edgeforager` with `./edgeforager` from its root.

| Your environment | Where to start | What to look for |
|---|---|---|
| Apple silicon with a local OpenShell gateway | [Install the Mac analyst and pair Telegram](macos.md) | A private scan on your Mac |
| Linux with a connected OpenShell gateway | [Start the Linux analyst](#from-live-quotes-to-a-research-card) | A timestamped quote in **Activity** |
| Linux GPU or DGX Spark | [Check the GPU, model and gateway](linux-gpu.md), then run `./install.sh --gpu` with an installed catalog model | A baseline on **Alerts** after you start research |
| Existing Ubuntu EC2 instance | [Use the prebuilt package](ec2-developer.md#first-login-on-a-fresh-host) with a connected gateway, or [build from source](#prepare-a-fresh-ubuntu-ec2-instance) | A quote on the [forwarded dashboard](ec2-developer.md#open-the-dashboard) |
| New Amazon EC2 workspace | [Launch a temporary trial](ec2-launch.md) with your team’s launcher | A private dashboard and a live NVDA quote |
| Linux or Apple silicon (offline replay) | [Replay the bundled quotes](#first-replay) without a GPU, model or gateway | One signal with a one-minute follow-up |
| Linux or Apple silicon (public market data) | [Connect 34 public financial data sources](sources.md) without API keys, Python or a model | A saved topic snapshot in **Saved market data** on your dashboard |

For private research, choose a [local model or endpoint](#local-inference) or [Amazon Bedrock](#amazon-bedrock). EC2 resources and Bedrock calls can incur charges. Hosted inference sends prompts and tool results to AWS, including any private data they contain.

## Check your setup

Use `edgeforager --help` to see the commands in your installed build. For a first look without a gateway, [try the offline demo](../README.md#try-the-offline-demo). Use `edgeforager demo --port 0` for a free local port and open the printed address.

The dashboard replays simulated markets by default. To watch real quotes on your computer, see [live mode and the optional standalone scanner](../market-alerts/README.md).

For live research, run `edgeforager doctor` with the same profile and environment you use for scans. It checks the installation, available resources, profile, gateway and relevant model and alert settings. It can query gateway status and the configured local model list. It sends no research prompt, market request or test notification.

- `edgeforager doctor --json` reports the checks for scripts. A failed check gives a nonzero exit status.
- `edgeforager doctor --sandbox` also asks the gateway to create and remove a temporary collector sandbox. This can pull an image. A successful probe tests the collector environment only. It does not test market feeds or model inference.
- If your release lacks `doctor`, run `openshell status -o json` to check connectivity. For a sandbox test, use a [full source build](../README.md#build-from-source) of this checkout. See [Mac VM troubleshooting](macos.md#if-the-local-gateway-cannot-start-a-sandbox) for filesystem tools.

## Prediction market watch

Prepare [Linux](#prepare-for-analyst-scans) or [Apple silicon](macos.md) with a connected OpenShell gateway. Run the following in a terminal.

```bash
edgeforager setup
edgeforager dashboard
```

Accept both starter watches, choose a chat model for Market Insights and press Enter to save. Press **s** at model selection to start with Polymarket and Kalshi alone. In [Activity](http://127.0.0.1:18895/#/system), choose **Start research**. Open **Market Insights** and select **Live** for five-minute readings. Look in **Findings** for the last 24 hours of alerts. Polymarket and Kalshi check prices every ten minutes without a model. For an existing profile, see the [manual setup instructions](operations.md#prediction-market-price-alerts).

## From live quotes to a research card

The private analyst needs a [connected OpenShell gateway](#prepare-for-analyst-scans). With the [private analyst](../README.md#install-and-get-started) on your PATH, run `edgeforager dashboard --preview`. Keep the terminal open and visit [Activity](http://127.0.0.1:18895/#/system). The public preview needs no GPU, model or AWS account.

1. In **Activity**, look for **Latest public snapshot**. The first image download can take a few minutes. Open **Choose data feeds**, pick your markets and review the public request preview. Providers can see symbols, search terms and timing. Click **Save feeds**, return to **Activity** and select **Refresh quotes**.
2. For a new profile, expand **Add research and phone alerts**. Choose an [installed local model](linux-gpu.md) or [configure Bedrock access](#amazon-bedrock). Click **Copy · Create profile** and run the command in a second terminal in the same checkout. Keep both terminals on the same host and profile.
3. In **Projects → Instructions**, enter a question about your selected markets. Save it and return to **Activity**.
4. For a local model, copy **Run one scan** and run it in the second terminal. For Bedrock, enter your authorized region and [test model access](#amazon-bedrock) before running the scan. Check **Activity** for progress, then [read the research card](features.md#read-the-evidence) in **Findings → Saved reports**.

## Choose a host

### Local DGX Spark

Open a terminal as your normal Linux user. Keep local weights in `~/Models`. Check `~/Models/README.md` and `~/Models/catalog.json` before adding models. The installer leaves model files untouched.

### EC2 over SSH

Use a Linux instance with a writable home directory and an approved SSH connection. The OpenShell microVM configuration requires usable KVM. Check [AWS nested virtualization support](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html) with your administrator when choosing a virtual host. Historical replay and a standalone Bedrock probe can run without KVM.

From your laptop, use your assigned SSH alias or adapt the [AWS SSH example](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/connect-linux-inst-ssh.html). Verify the host fingerprint and keep the private key on your laptop.

```bash
chmod 400 ~/.ssh/research.pem
ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 \
  -i ~/.ssh/research.pem ubuntu@YOUR_EC2_HOST
```

This SSH command forwards the dashboard to your laptop. Keep the session open. Run the remaining host commands **inside the SSH session**. The instance stores your profile and cards even when inference is local. Use a dedicated account and encrypted storage for sensitive work. Keep the dashboard port private. Compute and storage charges can continue after disconnection.

### Prepare a fresh Ubuntu EC2 instance

The test host was an Ubuntu 24.04 x86_64 `m8i.2xlarge` in Ireland with nested virtualization enabled, 50 GiB of encrypted storage and an instance role. This is a tested configuration, not a minimum. We used SSH over Systems Manager with no security group ingress. Use an approved private connection and outbound access for the package registries, sandbox images, market feeds and AWS APIs. The [AWS nested virtualization guide](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html) covers supported instance families.

**For a source build with sudo.** Without sudo, use the [prebuilt package](ec2-developer.md#first-login-on-a-fresh-host) on a host with a connected gateway. On a dedicated new instance, sign in as the regular Ubuntu user who will run the app. Open this checkout and review the [host preparation script](../deploy/ec2/prepare-ubuntu.sh). It uses sudo for build packages, OpenShell and KVM group membership. It installs Rust if needed, sets up a local VM gateway on loopback and starts its systemd user service. It creates no AWS resources. Public quotes need no instance role. Systems Manager access has separate requirements.

```bash
./deploy/ec2/prepare-ubuntu.sh --install --preview
./install.sh --preview
```

To prepare for research too, use `./deploy/ec2/prepare-ubuntu.sh --install` without the preview flag. This installs missing AWS CLI v2 and Node tools and pins OpenClaw to 2026.12.27 under `$HOME/.local`. On this dedicated host, rerunning the full installer replaces a different OpenClaw version in that prefix. Keep any [chat plugin](agent-workflows.md#openclaw) on a separate installation with its own compatible CLI. Preview mode skips OpenClaw. The script checks the public preview prerequisites. [Bedrock access](ec2-developer.md#add-amazon-ergo) is optional and separate.

If the gateway cannot use KVM after the group change, sign out of all sessions, sign back in and repeat the first command before continuing. A lingering systemd user manager may also need a fresh session. After a reboot, use `systemctl --user start openshell-gateway`. For the [Bedrock probe and live scan](#first-look-with-amazon-ergo), open a second session in the checkout using the same profile. Stop the instance when finished to avoid idle compute charges. Storage can still cost money.

## First replay

To try an example without a live feed, replay a recorded WETH/USDC quote on Base. Would the price gap between two exchanges still cover costs a minute later?

From a checkout of this version with the [build tools](../README.md#build-from-source), run the same command in Bash or zsh. The first build downloads uncached Rust dependencies. Replay needs no GPU, model, profile, cloud account or live data.

```sh
cargo run --locked -- backtest --idea config/ideas/small-gap.json --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

In the JSON output, `strategy` should show one signal, one observed follow-up and zero positive follow-ups. The [same route](base-calibration.md#a-real-example) no longer covered costs a minute later. Add `--engine parallel` for a batch. To use the Linux launcher and check its prerequisites, see [replay with the bundled data](rust-install.md#replay-with-the-bundled-data).

## Analyst commands

Use `edgeforager --help` to check which [commands](#command-reference) your package includes. Run `export PATH="$HOME/.local/share/edgeforager:$PATH"` in each terminal. Check `command -v edgeforager` before starting a scan. In a checkout or extracted Ubuntu package you can use `./edgeforager` from the project directory.

| Task | Commands and requirements |
|---|---|
| Monitoring | `setup`, `dashboard`, `watch` and [Telegram alerts](telegram.md) |
| Public data | [Sources](sources.md), snapshots, MCP and OpenShell collection |
| Planning | `evidence --question "Compare NVDA and QQQ"`, `collection` and `collect --dry-run` |
| Historical analysis | `backtest`, `score-panel`, `validate --offline --idea` and sandbox verification |

An offline validation saves a **host-only** record with no sandbox attestation. The installed executable uses its own model catalog, policies, public defaults and small replay archive. Supply your own UTF-8 idea file or use [the example](../config/ideas/small-gap.json). Use the checkout launcher to work with a modified configuration. Set `EDGEFORAGER_HOME` separately to select a profile and its saved history.

To access the full analyst from any desktop with OpenSSH, replace `research-host` with your [configured Linux host](#ec2-over-ssh) and run this in a terminal.

```sh
ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 research-host
```

Inside the SSH session, open the Linux checkout and follow [the analyst setup](#from-live-quotes-to-a-research-card). Keep the connection open for the [private dashboard](http://127.0.0.1:18895/). The Linux host runs the analyst and stores its profile and research.

### Command reference

These commands describe the current checkout. Packaged releases may differ.

| Command | What it does |
|---|---|
| `edgeforager demo` | Explore the interactive market dashboard offline |
| `edgeforager doctor` | Check the installation and see suggested fixes |
| `edgeforager status --json` | Inspect watch activity and saved checks |
| `edgeforager why --last-scan` | [Explain the latest watch check](history.md) |
| `edgeforager history CRWV` | List saved CoreWeave decisions |
| `edgeforager diff CRWV` | Compare two [research snapshots](history.md) |
| `edgeforager mandates search` | Find [research templates](mandates.md) to preview and install paused |
| `edgeforager backup` | [Save or recover a profile](recovery.md) |
| `edgeforager watch --dry-run` | Preview enabled watches before contacting market providers |
| `edgeforager setup` | Create or edit your private profile |
| `edgeforager dashboard` | Serve the local research dashboard at [127.0.0.1:18895](http://127.0.0.1:18895/) |
| `edgeforager run` | Analyze one snapshot |
| `edgeforager watch --cycles 1` | Check all enabled mandates once |
| `edgeforager watch` | Repeat scans on the saved schedule |
| `edgeforager alerts pair --qr` | [Pair a private Telegram chat](telegram.md) |
| `edgeforager alerts test` | Send one test to the paired chat |

## Collection controls

To explore a new plan without changing an existing installation, use a separate directory. Set the same environment variable in each terminal you use for this example.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-demo"
./edgeforager dashboard
```

Open [the dashboard](http://127.0.0.1:18895/), then select **Projects → Data feeds**. Choose markets and instruments, enter any public search terms and review the public request preview before saving. Saving does not contact the feeds. Use **Projects → Instructions** after profile setup for the analyst’s research question. A provider can observe requested symbols, keywords, IP address and timing.

The CLI edits the same `collection.json` file. Run these commands in a second terminal to save a plan and inspect it locally.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-demo"
./edgeforager collection --markets stocks,commodities \
  --stocks NVDA,AMD,TSLA --commodities CL=F,GC=F \
  --topics "semiconductors,oil supply" --hacker-news true --rss fed,hn \
  --interval 300 --news-interval 1800
./edgeforager collection
./edgeforager collect --dry-run
```

Use `collection --dry-run` with proposed changes to see the settings without saving. Use `watch --dry-run` to preview the distinct public plans for enabled mandates, including both starter watches. The preview includes news even if it is not due yet. Use `collect --dry-run` for one collection from Main research, even when that mandate is paused. Once OpenShell is ready, `./edgeforager collect` fetches one live snapshot without running the analyst.

| Control | Behavior |
|---|---|
| `--markets` | Comma-separated `stocks`, `commodities`, `prediction-markets`, `crypto` or `all`. Use `--venues` to narrow the selection to matching providers. |
| `--venues` | Available values are `equities-public`, `futures-energy`, `polymarket` and `base-dex`. Specifying only venues selects their markets. |
| `--stocks`, `--commodities` | Up to 32 distinct uppercase symbols per market. Use Yahoo Finance ticker conventions. |
| `--event-ids`, `--event-limit` | Up to 30 distinct numeric Polymarket event IDs. Leave IDs empty to request active events. The limit ranges from 1 to 30. |
| `--topics`, `--hacker-news` | Up to 12 comma-separated public search terms. An empty list uses [market defaults](../config/sources.json). Use `--hacker-news false` to stop searches. |
| `--rss`, `--base-status` | Approved news feeds are `fed`, `markets`, `cpi`, `jobs` and `hn`. Pass `--rss ""` to clear them. Base status can be disabled with `--base-status false`. |
| `--extras` | Optional `macro,releases,books,execution,reference` measurements. [See coverage and limitations](operations.md#plan-from-a-private-question). |
| `--interval`, `--news-interval` | Target intervals in seconds. A persistent watcher checks news and status on the first eligible market cycle. A slow cycle can delay the next one. |
| `--retention-days` | Zero retains history. A positive value of up to 3,650 deletes eligible older Rust snapshots and public news after successful scans. Cards and lessons remain. |

An active watcher reloads collection settings between cycles. **Restart the watcher after changing the private mandate or model.** A command-line `--asset-class` overrides the saved markets for that command. The `all` override selects every market. Omit it to use your chosen subset.

The Base pair, pools and both WETH quote sizes are fixed. Dedicated live `crypto` scans recheck the original route and size after the decision, at least a minute after the first quote and within five minutes. Combined scans rank the general market instruments. [Collection continues during analysis](operations.md#collection-during-analysis). Public price gaps can trigger up to five extra observations. A finite live Base command can stay open for nearly five minutes after the last primary capture to finish scheduled checks. The [local history tool](operations.md#searching-local-history) lets the live researcher look for prior evidence privately.

### Research controls

Check the status badge at the bottom of the sidebar. **Running** shows the current task, including collection, scan analysis, historical research or an idea test. **Monitoring** means the watcher or schedule is on between scans. **Paused** and **Stopped** describe the research controls. An independent idea test can still run while research is paused. **Status unavailable** means the dashboard could not refresh its status. Click the badge to open **Activity** and check collections and feed errors.


Open **Findings** on the dashboard for the same data directory as the workers. Pause and stop persist across reloads and dashboard restarts.

* **Pause research** lets an active scan or study finish. A continuous watcher releases its managed model between cycles and waits for **Resume research**. The watcher keeps its command-line options and remaining cycle count.
* **Stop** requests cancellation at the next safe point. An outstanding request or sandbox cleanup can take time. **Restart research** becomes available once the workers exit. Saved findings, reports, collection settings and private instructions stay in place.
* **Start research** and **Restart research** use the saved local profile and its alert settings. With the default profile and an active `edgeforager-scan.timer`, the dashboard requests a scan now and keeps the timer schedule. Otherwise it starts a continuous watcher. Restart uses saved settings and starts a fresh scan even if the previous task was a one-off study.

While paused or stopped, scheduled `watch` and `swarm --once` invocations skip their work. The timers stay installed. Manual `run` and `research` commands report the hold. Standalone `collect` and offline backtests remain available. With a Bedrock profile, **Enable research** clears the hold so you can launch a new hosted run from the CLI with an explicit region.

### Working hours

To run only from 8 a.m. to 8 p.m., open **Profile settings → Working hours**, check **Limit research to these hours**, leave **Start** at **08:00** and **End** at **20:00**, then select **Save working hours**. The limit is off by default. Times follow the research machine’s local clock, including daylight saving changes. An end time earlier than the start runs overnight.

The limit applies to every mandate in this profile. At 20:00 EdgeForager stops admitting work, requests cancellation at the next safe point and pauses automatic alerts. An outstanding request or cleanup can take time. A continuous watcher starts fresh at 08:00. Timers resume on their next eligible tick. Manual **Pause** and **Stop** stay in effect. Saving hours alone does not start research.

To remove the limit, uncheck the box and save. You can also [manage working hours from the terminal](operations.md#daily-working-hours).

## Prepare for analyst scans

1. Install [OpenClaw](https://docs.openclaw.ai/install) and [OpenShell](https://github.com/ai-openshell/openshell) on the host. Start the OpenShell gateway and check the tools below. On Linux, microVMs need access to `/dev/kvm`. On [Apple silicon](macos.md), use the local Mac gateway.
2. Allow the gateway to pull `docker.io/library/debian:trixie-slim` for the public collector and `ghcr.io/openclaw/openclaw:2026.12.27` for the analyst and verifier. The [collector policy](../policies/collector.yaml) lists approved endpoints. The [analyst policy](../policies/agent.yaml) has no public network destinations.
3. Choose local inference or Bedrock. The host relays model requests from the sandbox. OpenClaw and the analyst’s tools run inside OpenShell B.

```bash
openclaw --version
openshell --version
openshell status
./install.sh --check
```

## Local inference

Use `./edgeforager models list` to see the available models. For managed models, compare [models.json](../config/models.json) with the paths in your library. A **READY** label indicates that the GGUF files, including all expected shards, exist and are nonempty. Install a compatible [llama.cpp server](https://github.com/ggml-org/llama.cpp/tree/master/tools/server) on your path or set `EDGEFORAGER_LLAMA_SERVER` to its absolute path.

For an existing local server, use the [operator endpoint configuration](private-model.md#set-up-an-operator-endpoint). The server must advertise its alias at `/v1/models` and support streaming tool calls at `/v1/chat/completions`. An **ENDPOINT** label indicates a configured server. The operator controls its logs and data handling.

Create a [custom profile](desktop.md#run-setup). Select an installed chat model or configured local endpoint and keep local notifications. A new profile can leave the paper USDC balance blank. On Linux, if you use `./install.sh --analyst` instead, it creates missing command links, starts setup only for new profiles and preserves existing profiles.

```bash
./edgeforager setup --no-starter
./edgeforager resources
./edgeforager collect --dry-run
./edgeforager run --live
```

For an archive-based analyst test, run `./edgeforager run --asset-class crypto --strategy test-local`. It still needs an analyst model, a configured WETH size and the OpenShell gateway. To monitor the saved markets for five live cycles, run `./edgeforager watch --cycles 5 --no-live-decision`. Omit the cycle limit for continuous monitoring. The optional specialist is a separate service.

## Amazon Bedrock

**Each hosted scan sends prompts and tool results to AWS.** These may include portfolio details, research instructions, positions and previous lessons. Use synthetic data first. Each scan can make several billable requests. Local model failures never trigger automatic cloud inference.

Install AWS CLI v2 with support for `aws configure export-credentials`. Use an authorized instance role or a named profile on the execution host, such as `export AWS_PROFILE=my-profile`. Keep credentials out of EdgeForager settings and Git. Choose a region with access to the selected model and [Bedrock Runtime](https://docs.aws.amazon.com/bedrock/latest/userguide/inference-chat-completions.html). The host signs each request using temporary or configured credentials.

### First look with Amazon Ergo

Use `./install.sh --check --ergo` for a preflight that includes AWS identity. For an isolated trial, set the same new data directory in both host terminals.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-ergo-demo"
./install.sh --ergo --preview
```

Open [Activity](http://127.0.0.1:18895/#/system). The preview collects the saved public feeds once. A timestamp identifies when each quote was observed. It starts no watcher and sends no prompts. If the port is in use, choose another with `--preview=18918` and forward that port instead. If AWS identity verification fails, the preview remains available. Review the instance role or refresh your named SSO session before attempting inference.

| CLI choice | Bedrock identifier | Setup |
|---|---|---|
| `bedrock-ergo` | `global.amazon.ergo-1.0` | `./install.sh --ergo` for new profiles |
| `bedrock-oss-20b` | `openai.gpt-oss-20b-1:0` | `./install.sh --bedrock` for new profiles |
| `bedrock-oss-120b` | `openai.gpt-oss-120b-1:0` | `./edgeforager models use bedrock-oss-120b` after setup |

The catalog lists integrated models. **Only a successful probe verifies streaming tool access for the current identity and region.** [Amazon Ergo 1.0](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-amazon-ergo-1-0.html) is open-weight. This integration uses global cross-region inference, including from Ireland. Requests can be processed worldwide. Do not use this profile for region-restricted data.

In a second host terminal, run the billable synthetic probe. Only proceed to the separate live command if you accept the charges and data transfer. Use your authorized source region.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-ergo-demo"
./edgeforager models probe bedrock-ergo --bedrock-region eu-west-1
# Optional paid scan after tool_call_verified is true
./edgeforager run --live --model bedrock-ergo --bedrock-region eu-west-1
```

For [private phone alerts](telegram.md#pair-a-dedicated-bot), run `./edgeforager alerts pair --qr` on the host. Phone delivery is optional.

### GPT-OSS

The following **billable synthetic probe** checks for a streamed tool call without sending a portfolio or executing the returned tool. Replace the example region with your authorized region.

```bash
./edgeforager models probe bedrock-oss-20b --bedrock-region eu-west-1
```

Look for `"tool_call_verified": true`. For a full scan, complete the [sandbox prerequisites](#prepare-for-analyst-scans) first. The following creates a separate paper profile, then analyzes a historical Base quote using hosted inference.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-bedrock-demo"
./install.sh --bedrock
./edgeforager config show
./edgeforager run --asset-class crypto --strategy test-bedrock --bedrock-region eu-west-1
```

A fresh Bedrock installation selects `bedrock-oss-20b`, local delivery and no local specialist. Existing profiles keep their model. Use `./edgeforager models use bedrock-oss-20b` or select `bedrock-oss-120b` if authorized. **Every hosted run or watch requires an explicit region.** For one paid live cycle, run `./edgeforager watch --asset-class crypto --cycles 1 --bedrock-region eu-west-1`. The included systemd services do not opt in to AWS.

Use `unset EDGEFORAGER_HOME` to return to your default data directory. Historical research studies, automatic studies and sandbox verification use local models.

## Parallel backtests

The Rust engine shares the same historical data across worker threads. Repeat `--idea` to evaluate a batch.

```bash
./edgeforager backtest --engine parallel \
  --idea config/ideas/small-gap.json --idea config/ideas/news.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Two ideas produce a JSON array in command-line order. One idea produces one object. Omit `--engine parallel` to run serially.

## View results over SSH

Run `./edgeforager dashboard --terminal` on the host. For a browser view, start `./edgeforager dashboard` on the same host with the same data directory. In a second terminal on your laptop, forward the dashboard over SSH.

```bash
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 \
  -i ~/.ssh/research.pem ubuntu@YOUR_EC2_HOST
```

Open [the dashboard](http://127.0.0.1:18895/) on your laptop. The dashboard has no user login. Keep it on loopback, avoid shared hosts and stop both processes with Ctrl+C when finished.

## Troubleshooting

| Symptom | Check |
|---|---|
| Build fails | Check Rust and Cargo versions, CMake, C compiler, writable checkout and access to missing crates. |
| OpenShell disconnected | Check `openshell status`, VM driver availability and KVM access on microVM hosts. |
| Missing weights | Verify model paths, split GGUF files and the server executable. |
| AWS credential or HTTP 403 error | Verify the active identity, region and model permissions before retrying a billable probe. |
| Different markets than expected | Run `./edgeforager watch --dry-run` in the same data directory as the watcher. Check for an explicit market override. |

The [Rust install guide](rust-install.md) describes offline tests, upgrades and the native replay benchmark. Historical Python benchmark reports apply to earlier versions. Verify your own gateway, model and permissions before relying on a live deployment.
