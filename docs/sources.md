# Public market data in EdgeForager

EdgeForager connects directly to 34 public financial data services using native Rust [connectors](../rust/sources) compiled into the binary — **no API keys, paid accounts, Python, or extra packages are required**. The 34 entries are feeds or groups of feeds, and all of them are enabled by default.

## Quick setup (2 minutes)

1. **Install EdgeForager.** Use the [standard installer](../README.md#install-and-get-started) or a [source build](../README.md#build-from-source). No Python, GPU, or model is needed. From a repository checkout, you can use `cargo run --locked -- sources` in place of `edgeforager sources`.
2. **Verify your local profile.**

```sh
edgeforager sources setup
```

3. **Test one live feed and save your first snapshot.**

```sh
edgeforager sources smoke --only fred
edgeforager sources snapshot recession --save
```

4. **View it on the dashboard and customize providers.** Open or refresh the analyst’s **Findings** page:
   - Expand **Saved market data** to see the last saved snapshot, its timestamp, and any missing readings.
   - Open **Data providers** to turn individual sources on or off.

## Schedule a provider

Open **Projects → + New project → Choose data providers**, or select an existing mandate and open **Data feeds → Data providers**. These cards use the built-in connectors exposed by the Model Context Protocol server. Scheduling does not require an MCP client or a running server.

1. Select a provider, choose an action and enter public parameters. For example, select **FRED → FRED signal** and enter `DGS10` for the series ID. Use **Add another** to request another series or action.
2. Review the public preview and save the feeds. **Scan schedule** sets the interval. New mandates start paused. Enable the mandate and start research when ready.
3. Open **Findings** for the latest readings. A provider-only mandate stores observations without analyst scoring. Add a market to include the readings as evidence for analysis. Standalone price alerts use a separate mandate.

You can schedule up to 34 actions with 12 KB of public settings per mandate. Readings are bounded samples. The dashboard indicates unavailable or shortened responses. Public page fetching and the static FRED directory are excluded. A provider can still reject or rate-limit a request.

The CLI accepts the same settings for the main mandate. This example previews a plan after saving it.

```sh
edgeforager collection --markets '' --hacker-news false --rss '' --extras '' \
  --plugins '[{"provider":"fred","action":"fred_signal","params":{"series_id":"DGS10"}}]'
edgeforager collect --dry-run
```

## Choose data providers

Open **Profile settings → Provider access** or **Findings → Data providers**. Expand **Available tools and snapshot topics** for the six read-only tools and nine topic IDs. **Connect an agent via MCP** shows the local setup. Expand a provider to see its action names, parameters and any disabled dependencies.

Check the sources you want and press **Save providers**. **Disable all** and **Enable all** save immediately. Changes apply to the next public query, including requests from connected agents. All sources are available by default. Opening the settings page makes no data requests.

Your choice lives in the current profile under `sources/providers.json`. Turning a source off keeps saved readings. A snapshot or smoke check skips disabled feeds (including feeds whose required dependency is turned off). A scheduled plan using a disabled provider or dependency is blocked until you restore access or remove that action. Built-in market feeds keep their existing permissions.

Some feeds share a publisher or depend on another provider being enabled:

| Feed / action | Also requires |
| --- | --- |
| `fed_funds` (all actions) | `yahoo` |
| `real_assets` (all actions) | `yahoo` |
| `sge_gold.get_premium` | `yahoo` |
| `china_macro.get_cnh_spread` | `yahoo` |
| `china_macro.get_futures` | `china_futures` |
| `china_macro.get_stock_connect`, `china_macro.get_margin_balance` | `eastmoney` |

## Try more commands

```sh
edgeforager sources topics
edgeforager sources search "US recession" --limit 3 --save
edgeforager sources history metrics
```

Setup validates your profile's `providers.json` and reports how many providers are enabled. It does not download anything. Older provider environments in the profile are ignored.

Run another snapshot with `--save` to refresh **Saved market data** on your dashboard. These readings are separate from automatic scans, validation and Telegram alerts.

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

To read parameters from a file, use `--params-file` with a UTF-8 JSON object containing only public parameters.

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

For OpenClaw or Pi, follow the [quick setup](../README.md#use-with-your-existing-agent). An agent with shell access can also use the [public research skill](../skills/edgeforager-sources/SKILL.md). Keep the private analyst skill inside its sandbox.

**Choose a profile first.** The MCP server can read locally saved source history. For an agent that should start with empty history, set `EDGEFORAGER_HOME` in the server’s environment to a new, dedicated directory. A fresh profile enables all public providers by default. Check provider settings before sharing results. A separate profile does not restrict other tools that already have filesystem access.

### LangChain

Install [langchain-mcp-adapters](https://docs.langchain.com/oss/python/langchain/mcp) in your Python environment. With `edgeforager` on your PATH, run this example to query FRED before connecting a model. The temporary profile lasts only for this check.

```python
import asyncio
import shutil
import tempfile

from langchain_mcp_adapters.client import MultiServerMCPClient


async def main():
    binary = shutil.which("edgeforager")
    if not binary:
        raise SystemExit("Install EdgeForager and add it to PATH first.")
    with tempfile.TemporaryDirectory() as profile:
        client = MultiServerMCPClient({
            "edgeforager": {
                "transport": "stdio",
                "command": binary,
                "args": ["sources", "mcp"],
                "env": {"EDGEFORAGER_HOME": profile},
            }
        })
        tools = await client.get_tools()
        signal = next(t for t in tools if t.name == "edgeforager_signal")
        print(await signal.ainvoke({
            "provider": "fred",
            "action": "fred_signal",
            "params": {"series_id": "T10Y2Y"},
        }))


asyncio.run(main())
```

Pass `[signal]` as the tools list when creating an agent inside the same context to give it just the signal tool. Compare the observation date and units with [FRED](https://fred.stlouisfed.org/series/T10Y2Y). Multiply a change in percentage points by 100 to get basis points.

### Other MCP clients

Replace the command below with the absolute path printed by `command -v edgeforager` on Linux or macOS. If you want an isolated profile, also add an `env` entry alongside `args`, such as `"env": {"EDGEFORAGER_HOME": "/absolute/path/to/new-profile"}`.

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

## Troubleshooting

| Symptom | Check |
| --- | --- |
| `<provider> disabled or unknown. Check Data providers.` | Open **Data providers** on your dashboard and enable both the provider and any shared dependency listed above (for example, `yahoo` for `fed_funds`). |
| `Invalid provider settings` | Re-save your selection in **Data providers** or remove a corrupted `sources/providers.json` in your profile directory. |
| Single feed times out or returns 403/429 | Public endpoints can rate-limit or geo-restrict requests (for example, `crypto_oi` automatically falls back across OKX, Bybit and Binance, and `options` only includes the public AAPL sample). Re-run or disable that provider in **Data providers**. |
| MCP client cannot find tools or uses the wrong profile | Pass the absolute path to the `edgeforager` binary in your MCP config, and set `EDGEFORAGER_HOME` in the MCP client environment if you use a non-default profile. |

## Maintenance

Run `cargo test --locked sources::` for offline tests. Run the live smoke checks separately to verify current access.
