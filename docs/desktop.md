# Run EdgeForager on your computer

## Install the package

[Check your operating system and processor](../README.md#native-support). The complete private analyst runs on Linux x64, Linux ARM64 and Apple silicon. Intel Macs and Windows are unsupported. One package includes the dashboard, research commands, policies, model catalog, replay data and Telegram integration.

Use the [release installer](../README.md#install-and-get-started) after v0.3.0 or follow the [source instructions](../README.md#build-from-source). The installer verifies the release checksum before replacing the executable. Users testing a trusted build from the `analyst-release` GitHub Actions archive can extract it and run `bash install.sh` in that directory. The script verifies the adjacent binary against the same pinned checksum.

## Run setup

Linux and Apple silicon use the same three steps. After installation, run the following commands or use `./setup.sh` from the package directory.

```bash
export PATH="$HOME/.local/share/edgeforager:$PATH"
edgeforager setup
```

1. **Choose what to watch.** On a fresh profile, press Enter for Polymarket and Kalshi every ten minutes. Each scan can make hundreds of public requests, including Google News searches. Answer **n** or use `edgeforager setup --no-starter` to choose your own markets and research question.
2. **Research model.** The starter watch skips model selection. For custom research, choose an installed model or a [configured local server](private-model.md#set-up-an-operator-endpoint). Setup checks the server’s advertised model ID without sending your question. If it fails, check that the server is running with the right model loaded, then select it again or choose another. Press **a** for local setup help, **r** to refresh, **h** for [Amazon Bedrock](getting-started.md#amazon-bedrock) or **s** to save without a model. You can run setup again later.
3. **Review and save.** New profiles use local notifications. Press **a** in a terminal to change notification settings or Enter to save. Press **q** to cancel before saving. Setup does not start scans. For a dedicated Telegram bot, [pair it separately](telegram.md).

For live research, prepare [OpenShell on Linux](getting-started.md#prepare-for-analyst-scans) or [OpenShell on Apple silicon](macos.md#prepare-for-local-scans). Run `edgeforager dashboard`, keep the terminal open and visit [Findings](http://127.0.0.1:18895/) on this computer. Keep this port private. For remote access use a [private SSH tunnel](getting-started.md#ec2-over-ssh).

### Quote monitor

To analyze a single public ticker with a model from your host OpenClaw installation, run `edgeforager live setup`. This separate wizard lists local and hosted text models. Press **a** to add a model in OpenClaw or **r** to refresh. Approve one analysis to test the chosen model. Hosted inference may incur charges. If the model fails, retry or change models without retyping your ticker. The quote monitor keeps its own settings and private dashboard link.

## Manage the dashboard

Choose **Start research** and check **Activity**. The first prediction-market scan establishes a baseline. [Later scans](operations.md#prediction-market-price-alerts) can send [paired Telegram alerts](telegram.md). Alternatively, use `edgeforager watch` in a terminal. A sleeping computer cannot scan. Use the dashboard controls to pause or stop research before closing your terminal.

Saved research and credentials are under `~/.edgeforager` by default. Set `EDGEFORAGER_HOME` consistently in every terminal to isolate another profile. Keep credentials, owner codes and private dashboard links confidential.

## Upgrade or uninstall

Stop active scans and exit the dashboard before replacing the executable. Run `edgeforager upgrade` for a newer stable release or `edgeforager uninstall` to remove the executable. Both preserve your profile, research and model files. In a checkout, use `./install.sh --upgrade` or `./install.sh --uninstall`.

### Upgrading from the v0.3.0 quote dashboard

Stop the old dashboard with its `live stop` command. Install the current package on a supported host and follow the setup instructions above. Existing quote settings and bookmarks stay in your profile. The old quote tools remain available through `edgeforager live`. Their sign-in entry only starts the quote monitor. Use `edgeforager live autostart off` to disable it. Start private research explicitly in **Findings**.
