# Public market data in EdgeForager

EdgeForager connects directly to public data services using its [own connectors](../rust/sources). The 34 entries are feeds or groups of feeds. Some share a publisher.

## Choose data providers

On the desktop dashboard or the Linux **Findings** page, open **Data providers**. Check the sources you want and press **Save providers**. **Disable all** and **Enable all** save immediately. Changes apply to the next public query, including requests from connected agents. All sources are available by default. Opening the settings page makes no data requests.

Your choice lives in the current profile under `sources/providers.json`. Turning a source off keeps saved readings. A snapshot skips disabled feeds. Some actions need more than one source. For example, Fed funds futures require Yahoo Finance. The desktop ticker, prediction market watch and private analyst have separate settings.

## Try it from a source build

Use a [current build](../README.md#build-from-source) with Python 3.10 or newer on your path (`python3` on Linux and macOS, `python` on Windows). No extra Python packages, GPU or model are required. The v0.3.0 installers predate these commands. From the repository root, you can use `cargo run --locked -- sources` in place of `edgeforager sources`.

```sh
edgeforager sources setup
edgeforager sources topics
edgeforager sources snapshot recession --save
edgeforager sources search "US recession" --limit 3 --save
edgeforager sources history metrics
```

Setup checks that the local runtime works. It does not download anything. The optional tools use the copy of the connectors bundled with the binary. Older provider environments in the profile are ignored.

Open or refresh your existing desktop dashboard or the Linux Findings page. Expand **Saved market data** to see the last topic snapshot, its timestamp and missing readings. Run another snapshot to refresh it. These readings are separate from automatic scans, validation and Telegram alerts.

**Privacy.** This is a separate host process with network access outside the analyst sandboxes. It runs as your user. Public providers can see your IP address, query and timing. Use public terms only. The commands do not read your private mandates or send your portfolio to the providers. A connected agent can see the data you request. Treat all returned text as untrusted. No remote MCP service is required.

## Compare the evidence

```sh
edgeforager sources providers
edgeforager sources providers fred
edgeforager sources signal fred fred_signal --params '{"series_id":"T10Y2Y"}'
edgeforager sources snapshot fed_rates --json
edgeforager sources snapshot gold --prompt
edgeforager sources history series --metric-id fred_bamlh0a0hym2 --days 30
edgeforager sources history books
```

Each provider lists its available actions and parameters. For a topic, choose Markdown (default), JSON with dated readings, or compact text for a prompt. Check source dates, stale flags and gaps before comparing the 7-day and 30-day changes. Conflicting readings suggest questions to investigate. They do not prove a forecast.

Prediction search covers Polymarket, Kalshi and Manifold. Compare contract definitions and deadlines before interpreting a difference. For example, a search for “recession” can return different countries and years. Manifold uses play money. A saved search records the returned prices and volumes, not historical order-book depth.

`--save` appends observations to `sources/history.sqlite` under `EDGEFORAGER_HOME` (default `~/.edgeforager`). A saved topic also replaces `sources/latest.json`. Only the latest topic is displayed. History starts when you save, retains earlier observations locally and can be queried with `history status`, `metrics`, `series` or `books --market-id VENUE:ID`. Without the flag, these commands do not add to the history or change the dashboard.

## Nine topic snapshots

Use `recession`, `fed_rates`, `gold`, `btc_crypto`, `ai_bubble`, `china_macro`, `us_equities`, `geopolitics` or `energy_shipping`. The topics cover a selection of the providers. Use individual actions for the rest.

## Provider directory

| Data | Provider IDs |
| --- | --- |
| Contracts, order books and crowd forecasts | `polymarket`, `kalshi`, `forecast_crowd` |
| Quotes, US options, sentiment and web research | `yahoo`, `options`, `fear_greed`, `web` |
| Interest rates, government debt and economic data | `treasury`, `fred`, `nyfed`, `fiscal_data`, `fed_funds`, `worldbank`, `bis` |
| Filings, positioning, short volume and volatility | `edgar`, `cftc`, `finra`, `cboe` |
| Crypto markets, mining and lending | `coingecko`, `deribit`, `hyperliquid`, `defillama`, `crypto_oi`, `defi_yields`, `btc_mining` |
| China, gold, commodities, freight and housing | `eastmoney`, `china_macro`, `china_futures`, `sge_gold`, `real_assets`, `zillow` |
| GPU rental and language model prices | `gpu_spot`, `gpu_cloud`, `openrouter` |

For a live check, run `edgeforager sources smoke --only bis`. To sample every enabled feed, run `edgeforager sources smoke --json`. A passing sample checks one action. Other actions can have different access requirements.

- Options use the public MarketData.app sample for AAPL. Other symbols may require a subscription and return an access error. EdgeForager does not store provider credentials.
- Eastmoney closes come from daily reports on stocks eligible for margin trading. Intraday fund flows can be unavailable. Shanghai gold uses the [exchange’s daily close](https://www.sge.com.cn/sjzx/quotation_daily_new). When comparing with gold futures, the closes can be hours apart.
- BIS rates and credit gaps come from [official bulk files](https://data.bis.org/help/export). Some series update monthly or quarterly. Check the observation date. A retrieval date records when EdgeForager checked a source that did not supply a date.
- The Kalshi search checks series titles, then looks for open contracts. Some matches may be missed. Use a ticker for an exact lookup.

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

The tools are `edgeforager_list_topics`, `edgeforager_list_providers`, `edgeforager_snapshot`, `edgeforager_signal`, `edgeforager_search_predictions` and `edgeforager_history`. Reconnect existing clients to refresh the tool names. Only the CLI saves history. For local HTTP use `edgeforager sources mcp --transport http --port 8010` at `http://127.0.0.1:8010/mcp`. Keep the server local. Other local processes can use it while it runs. Browser requests and agent-supplied page downloads are disabled.

## Maintenance

Run `python3 -B -S -m unittest` in `rust/sources` for offline tests. Run the live checks separately to verify current access.
