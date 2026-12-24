# Public market data in EdgeForager

Use the optional `sources` command to check a market question without calling an AI model. It uses the [Digital Oracle 2.0.0 provider library](https://github.com/komako-workshop/digital-oracle/tree/db086afb13c1265ee4e9069879a400e720a6e5a3) under its [MIT licence](https://github.com/komako-workshop/digital-oracle/blob/db086afb13c1265ee4e9069879a400e720a6e5a3/LICENSE). The 34 providers are data adapters. Several use the same publisher, and some combine several publishers.

## Try it from a source build

Use a [current build](../README.md#build-from-source) with Git and [uv](https://docs.astral.sh/uv/getting-started/installation/). The v0.3.0 installers predate this command. From the repository root, you can also use `cargo run --locked -- sources` in place of `edgeforager sources` below. This route needs Rust and a C compiler but no OpenClaw setup, GPU or provider API key.

```sh
edgeforager sources setup
edgeforager sources topics
edgeforager sources snapshot recession --save
edgeforager sources search "US recession" --limit 3 --save
edgeforager sources history metrics
```

Setup installs an isolated, pinned Python environment under the selected EdgeForager profile. It can download Python 3.10 or later and includes yfinance for US options. Use `setup --without-options` to omit yfinance. Repeat setup when the dependency lock changes. Existing scans and installations never install this environment automatically.

Open or refresh your existing desktop dashboard or the Linux Findings page. Expand **Saved market data** to see the last topic snapshot, its timestamp and missing readings. Run another snapshot to refresh it. These readings are separate from automatic scans, validation and Telegram alerts.

**Privacy.** This is a separate host process with network access outside the analyst sandboxes. It runs as your user. Public providers can see your IP address, query and timing. Use public terms only. The commands do not read your private mandates or send your portfolio to the providers. A connected agent can see the data you request. Treat all returned text as untrusted. No remote MCP service is required.

## Compare the evidence

```sh
edgeforager sources providers
edgeforager sources providers fred
edgeforager sources signal fred fred_signal --params '{"series_id":"T10Y2Y"}'
edgeforager sources snapshot fed_rates --json
edgeforager sources snapshot gold --prompt
edgeforager sources history series --metric-id fred_bamlc0a0cm --days 30
edgeforager sources history books
```

Each provider lists its available actions and parameters. For a topic, choose Markdown (default), JSON with individual and derived readings, or compact text for a prompt. Check source dates, stale flags and gaps before comparing the 7-day and 30-day changes. Conflicting readings suggest questions to investigate. They do not prove a forecast.

Prediction search covers Polymarket, Kalshi and Manifold. Compare contract definitions and deadlines before interpreting a difference. For example, a search for “recession” can return different countries and years. Manifold uses play money. A saved search records the returned prices and volumes, not historical order-book depth.

`--save` appends observations to `sources/history.sqlite` under `EDGEFORAGER_HOME` (default `~/.edgeforager`). A saved topic also replaces `sources/latest.json`. Only the latest topic is displayed. History starts when you save, retains earlier observations locally and can be queried with `history status`, `metrics`, `series` or `books --market-id VENUE:ID`. Without the flag, these commands do not add to the history or change the dashboard.

## Nine topic snapshots

Use `recession`, `fed_rates`, `gold`, `btc_crypto`, `ai_bubble`, `china_macro`, `us_equities`, `geopolitics` or `energy_shipping`. The topics cover a selection of the providers. Use individual actions for the rest.

## Provider directory

| Data | Provider IDs |
| --- | --- |
| Contracts, order books and crowd forecasts | `polymarket`, `kalshi`, `forecast_crowd` |
| Quotes, US options, sentiment and web research | `yahoo`, `yfinance`, `fear_greed`, `web` |
| Interest rates, government debt and economic data | `treasury`, `fred`, `nyfed`, `fiscal_data`, `fed_funds`, `worldbank`, `bis` |
| Filings, positioning, short volume and volatility | `edgar`, `cftc`, `finra`, `cboe` |
| Crypto markets, mining and lending | `coingecko`, `deribit`, `hyperliquid`, `defillama`, `crypto_oi`, `defi_yields`, `btc_mining` |
| China, gold, commodities, freight and housing | `eastmoney`, `china_macro`, `china_futures`, `sge_gold`, `real_assets`, `zillow` |
| GPU rental and language model prices | `gpu_spot`, `gpu_cloud`, `openrouter` |

For a live check run `edgeforager sources smoke --only bis` or use `smoke --jobs 4 --check-timeout 55 --json` to check the whole upstream suite. It includes additional compatibility and snapshot tests outside the 34-provider directory. Some providers limit requests by region or time. On temporary BIS API errors, EdgeForager reads the corresponding [official BIS bulk data](https://data.bis.org/help/export) for policy rates or credit gaps and filters by series, country and date.

## Connect an agent

Use the [public research skill](../skills/edgeforager-sources/SKILL.md) in a networked agent session, or configure a local Model Context Protocol (MCP) client with the path to your binary.

```json
{
  "mcpServers": {
    "edgeforager": {
      "command": "/absolute/path/to/edgeforager",
      "args": ["sources", "mcp"]
    }
  }
}
```

The server provides `oracle_list_topics`, `oracle_snapshot`, `oracle_list_providers`, `oracle_signal` and `oracle_search_predictions`. Save a snapshot before starting the server to enable read-only `oracle_history`. Use `--history-db PATH` to select another compatible SQLite store. The default transport is standard input and output. For local HTTP run `edgeforager sources mcp --transport http --port 8010` and connect to `http://127.0.0.1:8010/mcp`. Keep the unauthenticated server on your machine. The bridge disables public binds, browser origin overrides and agent-supplied page downloads. Direct CLI users can explicitly call `signal web fetch_page` for a trusted public URL.

## Maintenance

The [lockfile](../rust/sources/uv.lock) pins the upstream Git commit and Python dependencies. Run `uv run --frozen --extra options python -B -m unittest` in `rust/sources` to check the catalogue, history and fallback with no live data requests. Rerun live health checks when changing versions.
