# Give your agent a research mandate

> Check NVDA against QQQ every 15 minutes using Yahoo Finance. Tell me here when NVDA trails QQQ by at least two percentage points since the previous close. Show me the plan first.

Ask in Pi or a private OpenClaw Gateway chat. Your agent drafts the mandate. EdgeForager checks the prices on your computer while you work on something else. When it finds a change worth your attention, you can ask the same agent what it saw.

## Try the workflow

1. **Ask the question** above after connecting your client. Type `/ef review` to see the actual feeds, schedule, model requirements and invalidation conditions. Only the latest preview is valid. It expires after ten minutes.
2. **Try one check** with `/ef once CODE` for a stock versus an ETF. Replace CODE with the code from the preview. This collects a snapshot without scheduling a watch. The example uses a fixed rule. The agent can explain the arithmetic, but the model does not decide whether the threshold was met.
3. **Start monitoring** with `/ef start CODE`. This saves and enables the approved plan and starts the local watcher if needed. Alternatively, `/ef save CODE` saves a paused copy for dashboard review. Either consumes the code.
4. **Ask about the evidence.** Try “Why did I get that alert? What would make the comparison unreliable?” Use `/ef status` for the watcher state and the last check. If the watcher has stopped, run `edgeforager watch` in the same profile.
5. **Stop that watch** with `/ef pause`. This clears pending alerts for that watch. The shared watcher can stay idle. To restart a paused copy, enable it in the dashboard. For a different schedule or rule, pause it and ask for a new plan with a different name.

**Illustrative reading.** NVDA is down 3.1% and QQQ is down 0.8%. The gap is −2.3 percentage points. That meets a two-point underperformance threshold. The prices alone cannot tell you the cause.

The rule checks the previous regular close for each instrument, uses the US session calendar and requires USD quotes no more than five minutes old and no more than two minutes apart. It alerts on the first qualifying reading, then waits for recovery or a new trading session. A price move between scans can be missed. A stale reading cannot rearm the watch.

## Connect a client

Use an analyst build that includes `edgeforager mandates export-agent`. Prepare [OpenShell](getting-started.md#prepare-for-analyst-scans) for live collection. Use a new private directory for each client. The command below exports the bundled adapter code locally. It does not edit either client's configuration.

```sh
export EDGEFORAGER_BIN="$(command -v edgeforager)"
export EDGEFORAGER_HOME="$HOME/.edgeforager-pi"
export EF_ADAPTERS="$HOME/.edgeforager-adapters"
"$EDGEFORAGER_BIN" setup --agent-only
"$EDGEFORAGER_BIN" mandates export-agent "$EF_ADAPTERS"
```

Use absolute paths. Setup refuses an existing profile. The default research mandate is disabled and notifications are local. Export requires a new directory. On upgrade, export to a new path to keep the code and binary in sync. Do not reuse the private analyst skill outside its sandbox.

### Pi

Keep the two EDGEFORAGER variables set in the shell that launches Pi. Start a saved, private session.

```sh
pi -e "$EF_ADAPTERS/pi.mjs"
```

When the session closes, the watcher can keep collecting on the host. Resume that same session with the extension loaded to see pending findings. A new Pi session has a different inbox. No external channel is needed. Use a persistent session if you want to come back to it.

### OpenClaw

For a second client, set `EDGEFORAGER_HOME` to a separate new directory such as `$HOME/.edgeforager-openclaw` and run `"$EDGEFORAGER_BIN" setup --agent-only`. Choose one way to load the plugin.

- **Bundled adapter.** Reuse the exported adapter directory and the `load.paths` line below.
- **Native package.** Install the reviewed archive for your EdgeForager version using the instructions below. Omit the `load` line from this example. Remove any earlier EdgeForager adapter path from your configuration, preserving other paths. Keep the `edgeforager` plugin ID even though the package name is scoped.

Merge the following settings into a **private, single-owner, loopback** gateway. Substitute the actual absolute paths. Preserve your existing plugins, allowlists and tool policy.

```json
{
  "plugins": {
    "allow": ["edgeforager"],
    "load": {"paths": ["/absolute/path/to/.edgeforager-adapters"]},
    "entries": {
      "edgeforager": {
        "enabled": true,
        "config": {
          "binary": "/absolute/path/to/edgeforager",
          "profile": "/absolute/path/to/.edgeforager-openclaw",
          "sessionKey": "agent:main:edgeforager"
        }
      }
    }
  }
}
```

Allow the `edgeforager_preview` and `edgeforager_status` tools in your agent's tool policy. Restart the gateway. Open the configured conversation in WebChat or the TUI, for example `openclaw tui --session agent:main:edgeforager`. The gateway service must be able to run its own authenticated local `openclaw gateway call chat.inject`. Delivery appends an assistant message to that session. It does not forward messages to Telegram, WhatsApp or a group. Keep the session key dedicated to this researcher. It remains the destination across transcript resets. Pause before reusing it.

### Test the native package from source

Use the matching EdgeForager checkout and a clean OpenClaw test profile. From the repository root, build and inspect the package before installing. This route uses a local archive and does not require a registry listing.

```sh
mkdir -p target
npm pack ./integrations/agents --ignore-scripts --pack-destination ./target
archive="$PWD/target/weijianzhg-edgeforager-0.9.0.tgz"
tar -tzf "$archive"
```

The plugin runs your configured EdgeForager executable and invokes the local OpenClaw CLI to post findings in your private Gateway conversation. For a fresh profile, after reviewing the code and archive, install it disabled. OpenClaw 2026.12.24 requires explicit approval of a local archive and its capabilities. The force option can replace an existing installation.

```sh
openclaw plugins install --no-enable --force --accept-capabilities "$archive"
```

Check for the installation confirmation. Configure the binary, profile and session above before enabling and restarting. Run `/ef status` in that session to confirm the plugin responds. The archive includes the adapters only. The analyst, data collection environment and model are separate.

## Scope and limits

- The adapters expose a preview and a status tool. The user submits control commands separately. The client supplies the conversation identity. A digest selects the local inbox. This separates conversations on a trusted machine. A process with arbitrary shell access under the same OS account can access that user's data. Use trusted sessions and restrict unrelated tools.
- **Stock comparisons** support one US stock against QQQ, SPY, DIA or IWM. The fixed underperformance threshold is 1 to 10,000 basis points. A one-off snapshot and a recurring scan use the same rule.
- **Other mandates** support analyst reviews of Yahoo quotes with optional FRED series and supported RSS feeds, Market Insights and the fixed Polymarket and Kalshi price rules. Prediction prices require at least ten minutes between checks. Text instructions cannot change fixed rules. For analyst reviews, configure a [model](private-model.md) before starting. A review notice points to the evidence in Findings. The one-off command is limited to the stock comparison.
- One active mandate per conversation. Keep the host running. The inbox holds the most recent 32 pending alerts and reports overflow. The adapter polls every five seconds and acknowledges after client delivery. If a process exits between posting and acknowledgement, a finding can repeat. Check the finding ID. A pause cannot recall an alert already being delivered.
- Quote requests go to providers through the collector. Your question, preview, results and follow-ups are visible to the client and its model provider. Use a local model for private work. The separate [public-data skill](../skills/edgeforager-sources/SKILL.md) cannot start research.

## Reproduce the client test

On Linux, use a local OpenAI-compatible server with tool calling, Pi or OpenClaw and Python 3.11+. Set `MODEL` to its model ID, `EF_TEST_PORT` to its loopback port and, if required, supply `EF_TEST_KEY` through the environment. Run during US equity hours because the production session filter remains active. Allow several minutes for inference and a full one-minute scan interval.

```sh
cargo build --locked
python3 tests/agent_flow.py pi
python3 tests/agent_flow.py oc
```

The script creates a temporary client home, exports the bundled adapters, asks a real model to draft the plan and submits the confirmation as the test user. A fixture replaces the external OpenShell command and supplies synthetic quotes. The real scheduler first sees a one-point gap, then 2.3 points. The test checks the saved mandate, quiet first scan, alert in the same transcript, follow-up explanation and pause. This exercises the clients and local watcher independently of live data availability. The CLI and model tests require no public post or live messaging account.

To exercise the actual archive instead of the exported adapter, use the archive built above. Supply the matching analyst binary to test a release candidate directly.

```sh
EF_TEST_PLUGIN="$archive" EF_TEST_BINARY="$(command -v edgeforager)" python3 tests/agent_flow.py oc
```

The test compares every archive member with this checkout before it installs the package in a fresh temporary profile. It loads the installed plugin without a development path. A missing or modified file fails the test.
