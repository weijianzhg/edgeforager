# Use EdgeForager with your existing agent

[Install the CLI](../README.md#install-and-get-started) on the computer that runs your agent. For ongoing alerts, [connect OpenClaw or Pi](agent-workflows.md#connect-a-client). For a single market question, [use the research skill or MCP tools](#check-a-market-once).

## Receive alerts in chat

Watch OpenClaw set up a price check and deliver an alert in the same conversation. The recording uses simulated prices and the real scheduler.

https://github.com/user-attachments/assets/6fc1b3a1-fdba-4ec8-86b5-fe268218c2ba

[Try the alert workflow](agent-workflows.md#try-the-workflow) to review a proposed watch, run one check or start monitoring.

## Check a market once

### OpenClaw

If your agent can run the CLI, install the [EdgeForager Market Research skill on ClawHub](https://clawhub.ai/weijianzhg/skills/edgeforager-sources) to investigate a question and draft a follow-up mandate. The public skill has no permission to start monitoring.

```sh
openclaw skills install @weijianzhg/edgeforager-sources
```

Alternatively, connect the MCP tools directly.

```sh
openclaw mcp add edgeforager --command "$(command -v edgeforager)" --arg sources --arg mcp
openclaw mcp probe edgeforager
```

### Pi

```sh
pi mcp add edgeforager -- "$(command -v edgeforager)" sources mcp
pi mcp list
```

### Other clients

[LangChain and other MCP clients](sources.md#connect-an-agent) can start the same MCP server over stdio.

## Test your connection

Try this question in a fresh session.

> Use EdgeForager to check the US 10-year minus 2-year Treasury spread. Did it widen over the last week and the last 30 days? Show the dates and changes in basis points.

Check the answer against [FRED’s T10Y2Y series](https://fred.stlouisfed.org/series/T10Y2Y). The two periods can point in opposite directions. Providers see public queries and your IP. The MCP server can read saved source history in the selected profile, and your agent’s model can see tool results. [How to isolate your profile](sources.md#connect-an-agent)
