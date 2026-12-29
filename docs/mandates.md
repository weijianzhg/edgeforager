# Share a research mandate

A mandate combines a question with the public data to check it, a schedule and the evidence that would change the answer. You can explore the built-in examples offline, or write your own JSON file. The analyst installation includes the examples.

## Try the library

```sh
edgeforager mandates search
edgeforager mandates search inflation
edgeforager mandates preview inflation-surprises
edgeforager mandates preview inflation-surprises --json
```

Preview validates the template and shows the instructions, schedule, public requests and resource requirements. The JSON view separates the template from the public scan plan. You can save the `template` object as a new local example. Neither search nor preview requires a profile, a gateway or a model. Validation checks the format and feed selection. It cannot verify an author's identity, confirm a ticker exists or judge the quality of a research method.

| Example | Research question | Inputs after activation |
| --- | --- | --- |
| [inflation-surprises](../mandates/inflation-surprises.json) | How did Treasury funds react after an inflation release? | SHY, TLT, BLS CPI releases and the FRED CPI index |
| [semiconductors](../mandates/semiconductors.json) | Is a stock move shared across chipmakers? | NVDA, AMD and QQQ |
| [gold-silver](../mandates/gold-silver.json) | Which metal moved further? | Gold and silver futures |
| [market-insights](../mandates/market-insights.json) | Which 5, 15 or 60-minute moves and hourly correlation changes stand out? | 22 crypto, futures and US equity symbols. Run the [reproducible quote scanner](../market-alerts/README.md) at the mandate interval. The dashboard uses completed five-minute bars and rule summaries. |
| [base-price-gap](../mandates/base-price-gap.json) | Does a quoted price gap cover costs? | WETH and USDC quotes on Base |
| [prediction-prices](../mandates/prediction-prices.json) | Which contracts passed the alert rules? | Polymarket and Kalshi prices and depth, without news |

## Install and review

After [setting up a profile](getting-started.md), run the following.

```sh
edgeforager mandates install inflation-surprises
edgeforager dashboard
```

**Installation creates a paused copy.** In **Mandates**, select **Inflation surprises and bond prices**. Review **Instructions**, **Data feeds** and **Scan schedule**. Check **Profile settings → Alerts** for the destination of any future notifications. Select **Enable mandate** only when ready. A running watcher can start checking it on its next cycle. Otherwise choose **Start research** under **Findings**. Use `edgeforager watch --dry-run` to inspect all enabled public plans without contacting providers.

The question, method and invalidation text become private instructions. Author, licence and example output stay in the template. The example output never goes to the analyst. Your existing model, history retention, working hours and notification settings still apply. Installing a duplicate name fails without replacing the existing research. Edit, pause or remove a copy in the dashboard. Changing its source file has no effect on an installed copy.

Fresh setup offers Market Insights and Polymarket and Kalshi together. To add Market Insights to an older profile, run `edgeforager mandates install market-insights`, enable the copy, then choose **Start research** under **Findings**. Open **Market Insights** and select **Live**.

Live scans use OpenShell. The starter watches run without a model. Other quote and Base research also need a [model](private-model.md). A hosted model can receive your private instructions and evidence and incur charges. Providers can see public inputs, your IP address and request timing. If FRED is disabled, installation of the inflation example stops. Provider access governs connector actions such as FRED. The built-in Yahoo quote feed operates separately and stays available if you disable the Yahoo connector. Review [provider access](sources.md#choose-data-providers) or select another template.

## Optional local review

Write what warrants an interruption, what to keep watching and what would make the finding routine. Choose the feeds and scan interval as usual. For example, “Tell me when activity in bank shares stands out against the same time on prior days, with consistent moves across related shares. Keep isolated volume spikes on watch.” Make a copy to change a built-in mandate. Built-in Market Insights instructions follow the installed version.

Enable review once for the watcher process. Use Node 24 or later and a trusted local OpenAI-compatible chat server that supports JSON responses. Replace the model name with the one your server exposes.

```sh
export EDGEFORAGER_REVIEW_MODEL=my-local-model
export EDGEFORAGER_REVIEW_URL=http://127.0.0.1:18291/v1/chat/completions
edgeforager watch
```

The URL shown is the default. Use a loopback HTTP endpoint without credentials, query parameters or a fragment. The server receives the mandate and selected feed data, including untrusted provider content. Check its logging and forwarding settings. No model credentials or delivery settings are needed in a mandate. Leave the model variable unset for the existing behavior.

- **Market Insights** reviews fresh completed bars across the watch, including readings below the rule thresholds. Select **Live** and switch between **AI alerts**, **Watch** and **Rules**. [Compare a full day locally](../market-alerts/README.md#compare-mandate-review-with-the-rules).
- **Prediction prices** reviews moves after the existing price and depth checks. **Research** reviews validated findings before delivery. The reviewer can narrow either set. Existing validation, expiry and delivery settings still apply.
- **Provider-only mandates** record picks in the local run history. They remain local. Check **Profile settings → Alerts** for the latest evidence references.

The model ranks findings by citing fields from the scan. Code checks references and supplies the values. Another pass by the same model can reject an interruption. This is a judgment call and both passes can be wrong. Watch items stay quiet. Invalid citations are discarded. An unavailable reviewer withholds notifications for that review and surfaces a status in the run history.

## Make a local template

Save this as `bank-watch.json` in a directory called `my-mandates`.

```json
{
  "version": 1,
  "name": "Bank shares versus the market",
  "author": "Example contributor",
  "license": "Apache-2.0",
  "question": "Did the bank ETF fall more than the market today?",
  "method": "Compare KBE and SPY from the previous close. Give both observation times and the difference in percentage points.",
  "invalidation": "Leave the comparison open if the quotes come from different sessions or either price is stale.",
  "example_output": "Illustrative result — KBE fell 0.8% and SPY fell 0.5%. KBE trailed by 0.3 percentage points.",
  "interval_seconds": 3600,
  "feeds": {"kind": "quotes", "stocks": ["KBE"], "benchmark": "SPY"}
}
```

```sh
edgeforager mandates search bank --dir ./my-mandates
edgeforager mandates preview ./my-mandates/bank-watch.json
edgeforager mandates install ./my-mandates/bank-watch.json
```

Use a directory dedicated to templates. Search validates every top-level `.json` file in that directory and stops on a malformed file. Preview and install accept a bundled ID or a local file. They never download a template.

### Version 1 fields

- Supply all fields shown above in a regular UTF-8 JSON file up to 16 KiB. Use a unique name of up to 80 characters. Write each text field on one line. The question, method and invalidation together must fit in 4,096 bytes including two blank lines between sections.
- Set `interval_seconds` to a whole number from 60 through 86,400. For price alerts the minimum is 600. This is the requested scan frequency while research is running. Quote freshness and time spent collecting or analysing data affect when results arrive.
- Choose **one** feed configuration below. Unknown fields, executable hooks, arbitrary URLs, credentials, model choices, alert destinations and activation flags are outside this format. Treat instructions from other authors as untrusted. Read every line before enabling a copy.

| Feed kind | Fields and behaviour |
| --- | --- |
| `quotes` | Include at least one ticker in `stocks` or `commodities`. Each array accepts up to 32 distinct uppercase symbols. With stocks, the optional `benchmark` can be `QQQ`, `SPY`, `DIA` or `IWM`. Quotes come from Yahoo Finance. |
| `price_alerts` | Set `news` to `true` or `false`. The [fixed scanner](operations.md#prediction-market-price-alerts) can make hundreds of requests per scan. Optional news uses fixed Google News topics. The rules run without a model and the written instructions cannot change thresholds. |
| `base` | Supply only the kind. The collector asks the Base RPC service for two standard quote sizes and can [sample again after a gap](operations.md#collection-during-analysis). |

For dashboard alerts, use `"market_insights": true` in the `quotes` feed with supported stock and commodity symbols only. Omit other feeds and benchmarks. The schedule sets the polling interval. The source bars always cover five minutes.

For other `quotes` templates, optionally supply `rss` as an array of [built-in feed IDs](../rust/plan.rs) such as `cpi` or `fed`. Use `fred` for up to 34 distinct series IDs such as `CPIAUCSL` or `DGS10`. Each ID accepts 1–32 uppercase ASCII letters, digits or underscores. Each series becomes a public FRED signal request. The scanner checks provider permissions when saving and enabling the mandate.

## Contribute an example

Start with a public question, a reproducible comparison and one reason to withhold judgment. Label synthetic output. Keep private positions, credentials and unpublished research out of shared files. Choose a licence that permits sharing and credit the original author.

For a bundled example, add its JSON file to [mandates](../mandates/), register the filename without its extension in `BUILTIN` in [templates.rs](../rust/templates.rs) and add it to the table above. Follow [the contributor guide](../CONTRIBUTING.md) and run these offline checks from the repository root.

```sh
cargo test --locked --bin edgeforager templates::
cargo test --locked --test templates
```
