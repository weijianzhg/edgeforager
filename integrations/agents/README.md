# EdgeForager for OpenClaw

Ask a local research agent to watch a market and send findings to your private OpenClaw conversation.

> Watch NVDA against QQQ every minute. Tell me here if NVDA trails by at least two percentage points since the previous close. Show me the plan first.

Review the proposed rule with `/ef review`. Try `/ef once CODE` to check the figures before scheduling anything. Use the code from your own preview. Only `/ef start CODE` starts the watch. Ask why an alert fired, inspect the last check with `/ef status`, or pause with `/ef pause`.

## Before enabling

- Requires an EdgeForager 0.9.0 analyst build, a dedicated profile, a private single-owner OpenClaw Gateway on loopback and a model with tool calling. Live public data collection requires OpenShell. Tested with OpenClaw 2026.12.24 on Linux ARM64.
- Follow the [setup guide](https://github.com/weijianzhg/edgeforager/blob/main/docs/agent-workflows.md). Configure absolute paths to the binary and profile, and a dedicated session key. Do not load an exported copy alongside this plugin.
- The plugin executes the configured local EdgeForager binary. It invokes the local OpenClaw CLI to deliver findings. Keep the Gateway and watcher running. Anyone with access to that session, host or model provider may see the results.
- The model can preview and inspect. A user confirms a plan before saving or starting it. Prices can be delayed. A price gap measures relative performance and cannot establish its cause.

[Source and issues](https://github.com/weijianzhg/edgeforager) · [Research vision](https://github.com/weijianzhg/edgeforager/blob/main/VISION.md)
