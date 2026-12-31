# EdgeForager for Pi

Ask Pi to watch a market and bring the evidence back to your private session.

> Check NVDA against QQQ every 15 minutes. Tell me here if NVDA trails by at least two percentage points since the previous close. Show me the plan first.

The fixed rule compares the percentage returns since each instrument’s previous regular close. It stays quiet outside US market hours and when quotes are stale or too far apart. After an alert, a recovery or a new session resets the rule.

## Connect Pi

Install the [EdgeForager analyst CLI](https://github.com/weijianzhg/edgeforager/releases/tag/v0.8.0) on the same host. Use a tool-calling model in Pi. Start with a **new** private profile and keep these two variables set in the shell that runs Pi.

```sh
export EDGEFORAGER_BIN="$(command -v edgeforager)"
export EDGEFORAGER_HOME="$HOME/.edgeforager-pi"
"$EDGEFORAGER_BIN" setup --agent-only
pi install npm:edgeforager@0.8.0
pi
```

Run setup once. Skip it if you already have a dedicated profile. Do not load the exported `pi.mjs` alongside this package. The extension runs your configured local CLI and polls that session’s inbox. Configure [OpenShell](https://github.com/weijianzhg/edgeforager/blob/v0.8.0/docs/getting-started.md#prepare-for-analyst-scans) before collecting live data.

## Try a watch

1. Ask the question above in a saved, private Pi session. Run `/ef review` to inspect the sources, rule and frequency.
2. Try `/ef once CODE` for one stock comparison, using your preview code. Request another preview if it expires.
3. Run `/ef start CODE` only when you want the schedule to begin. Use `/ef save CODE` instead to save a paused copy.
4. Ask how the gap was calculated. Check `/ef status` and use `/ef pause` to stop this watch.

Keep the host running. Resume the same Pi session to see pending findings. Each session has one active watch. Data providers see the public requests and your IP. Your model provider can see the conversation and tool results. Use a local model for private work.

[Setup, limits and troubleshooting](https://github.com/weijianzhg/edgeforager/blob/v0.8.0/docs/agent-workflows.md) · [Report a problem](https://github.com/weijianzhg/edgeforager/issues)
