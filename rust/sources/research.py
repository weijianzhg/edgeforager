"""Public reports and checks. All entry points consult the same profile permissions."""

import inspect
from concurrent import futures

# Import each connector once to register its actions.
import crypto  # noqa: F401
import economy  # noqa: F401
import global_data  # noqa: F401
import predictions  # noqa: F401
import securities  # noqa: F401
from data_core import ACTIONS, PROVIDERS, bound, call, enabled, now

TOPICS = {
    "recession": [
        "fred.fred_signal",
        "fred.fred_signal:BAMLH0A0HYM2",
        "fred.fred_signal:UNRATE",
        "cboe.cboe_volatility_signal",
        "nyfed.nyfed_liquidity_signal",
        "zillow.zillow_signal",
    ],
    "fed_rates": [
        "fed_funds.fed_path_signal",
        "fred.fred_signal:DFF",
        "fred.fred_signal:DGS2",
        "nyfed.nyfed_liquidity_signal:SOFR",
        "fiscal_data.tga_signal",
        "fiscal_data.auction_signal",
    ],
    "gold": [
        "yahoo.yahoo_signal:GC=F",
        "yahoo.yahoo_signal:SI=F",
        "sge_gold.shanghai_gold_signal",
        "cftc.cftc_cot_signal",
        "fred.fred_signal:DGS10",
    ],
    "btc_crypto": [
        "yahoo.yahoo_signal:BTC-USD",
        "crypto_oi.crypto_oi_signal",
        "hyperliquid.hyperliquid_funding_signal",
        "defillama.stablecoin_signal",
        "defi_yields.defi_yield_signal",
        "btc_mining.btc_mining_signal",
    ],
    "ai_bubble": [
        "gpu_cloud.gpu_cloud_signal",
        "gpu_spot.gpu_spot_signal",
        "openrouter.token_price_signal",
        "yahoo.yahoo_signal:NVDA",
        "finra.finra_short_signal",
        "yahoo.yahoo_signal:QQQ",
    ],
    "china_macro": [
        "china_macro.china_macro_signal",
        "china_futures.china_futures_signal:RB",
        "sge_gold.shanghai_gold_signal",
        "yahoo.yahoo_signal:FXI",
    ],
    "us_equities": [
        "yahoo.yahoo_signal",
        "yahoo.yahoo_signal:QQQ",
        "cboe.cboe_volatility_signal",
        "cboe.cboe_put_call_signal",
        "fear_greed.fear_greed_signal",
        "cftc.cftc_tff_signal",
    ],
    "geopolitics": [
        "yahoo.yahoo_signal:BZ=F",
        "yahoo.yahoo_signal:GC=F",
        "real_assets.real_asset_signal",
        "china_futures.china_futures_signal",
        "cboe.cboe_volatility_signal",
    ],
    "energy_shipping": [
        "real_assets.real_asset_signal",
        "real_assets.real_asset_signal:BDRY",
        "china_futures.china_futures_signal",
        "yahoo.yahoo_signal:CL=F",
        "yahoo.yahoo_signal:BZ=F",
    ],
}

# One inexpensive public request per source where possible.
CHECKS = {
    "polymarket": "list_events",
    "kalshi": "list_markets",
    "forecast_crowd": "search_manifold",
    "web": "fetch_page",
    "yahoo": "get_history",
    "options": "get_expirations",
    "cftc": "list_reports",
    "cboe": "cboe_volatility_signal",
    "edgar": "get_insider_transactions",
    "finra": "get_short_volume",
    "fear_greed": "get_index",
    "treasury": "latest_yield_curve",
    "fred": "fred_signal",
    "bis": "get_credit_to_gdp",
    "worldbank": "get_indicator",
    "fiscal_data": "tga_signal",
    "nyfed": "get_reference_rates",
    "fed_funds": "fed_path_signal",
    "zillow": "zillow_signal",
    "real_assets": "get_series",
    "eastmoney": "get_history",
    "china_macro": "get_cny_fixing",
    "china_futures": "get_quote",
    "sge_gold": "get_quote",
    "coingecko": "get_prices",
    "deribit": "get_order_book",
    "hyperliquid": "list_assets",
    "crypto_oi": "get_venue",
    "defillama": "list_chains",
    "defi_yields": "defi_yield_signal",
    "btc_mining": "get_fees",
    "gpu_spot": "get_akash_quote",
    "gpu_cloud": "get_quote",
    "openrouter": "token_price_signal",
}


def catalogue(folder, provider=""):
    allow = enabled(folder)
    out = []
    for key, label in PROVIDERS.items():
        if provider and key != provider:
            continue
        methods = {
            name.split(".")[1]: str(inspect.signature(fn))
            for name, fn in ACTIONS.items()
            if name.startswith(key + ".")
        }
        out.append(
            {"id": key, "label": label, "enabled": key in allow, "actions": methods}
        )
    if not out:
        raise ValueError("Unknown source")
    return {"providers": out}


def required_providers(provider, action):
    required = {provider}
    if provider in {"real_assets", "fed_funds"} or (provider, action) in {
        ("sge_gold", "get_premium"),
        ("china_macro", "get_cnh_spread"),
    }:
        required.add("yahoo")
    if (provider, action) == ("china_macro", "get_futures"):
        required.add("china_futures")
    if provider == "china_macro" and action in {
        "get_stock_connect",
        "get_margin_balance",
    }:
        required.add("eastmoney")
    return required


def signal(folder, provider, action, params=None, max_items=30):
    allow = enabled(folder)
    missing = required_providers(provider, action) - allow
    if missing:
        raise ValueError(
            ", ".join(sorted(missing))
            + " disabled or unknown. Check Data providers."
        )
    size = bound(max_items, 1000)
    result = call(provider, action, {} if params is None else params)
    if isinstance(result, list):
        return result[:size]
    return result


def batch(folder, specs, jobs=4, timeout=75):
    def load(spec):
        key, _, arg = spec.partition(":")
        p, a = key.split(".")
        params = (
            {next(iter(inspect.signature(ACTIONS[key]).parameters)): arg} if arg else {}
        )
        return signal(folder, p, a, params)

    if not 1 <= jobs <= 8 or not 1 <= timeout <= 600:
        raise ValueError("Invalid job count or timeout")
    with futures.ThreadPoolExecutor(jobs) as pool:
        tasks = {pool.submit(load, s): s for s in specs}
        done, _ = futures.wait(tasks, timeout=timeout)
        values = {}
        errors = {}
        for task, spec in tasks.items():
            if task not in done:
                task.cancel()
                errors[spec] = "Timeout"
            else:
                try:
                    values[spec] = task.result()
                except Exception as exc:  # noqa: BLE001 - isolate individual tool and data source failures
                    errors[spec] = str(exc)[:180] or type(exc).__name__
    return values, errors


def snapshot(folder, topic, timeout=75):
    if topic not in TOPICS:
        raise ValueError(
            f"Unknown topic '{topic}'. Run 'edgeforager sources topics' to list available topics."
        )
    specs = TOPICS[topic]
    allow = enabled(folder)
    runnable = []
    skipped = set()
    for spec in specs:
        p, a = spec.partition(":")[0].split(".")
        missing = required_providers(p, a) - allow
        if missing:
            skipped.update(missing)
        else:
            runnable.append(spec)
    skipped = sorted(skipped)
    values, missing = batch(folder, runnable, timeout=timeout)
    cards = list(values.values())
    notes = []
    if topic == "us_equities":
        changes = [
            values.get("yahoo.yahoo_signal" + k, {}).get("delta_7d")
            for k in ("", ":QQQ")
        ]
        if None not in changes and changes[0] * changes[1] < 0:
            notes.append("SPY and QQQ moved in opposite directions over the past week.")
    return {
        "topic": topic,
        "generated_at": now(),
        "cards": cards,
        "unavailable": missing,
        "skipped": skipped,
        "divergences": notes,
    }


def smoke(folder, only=None, jobs=4, check_timeout=75):
    providers = only or list(CHECKS)
    allow = enabled(folder)
    eligible = {p for p in providers if required_providers(p, CHECKS[p]) <= allow}
    specs = [p + "." + CHECKS[p] for p in providers if p in eligible]
    _, errors = batch(folder, specs, jobs, check_timeout)
    return {
        "providers": [
            {
                "provider": p,
                "action": CHECKS[p],
                "status": "SKIP"
                if p not in eligible
                else "FAIL"
                if p + "." + CHECKS[p] in errors
                else "PASS",
                "error": errors.get(p + "." + CHECKS[p]),
            }
            for p in providers
        ]
    }


def render(payload):
    lines = [
        "# "
        + payload["topic"].replace("_", " ").title()
        + " · "
        + payload["generated_at"]
    ]
    for c in payload["cards"]:
        text = ("- Older reading · " if c["stale"] else "- ") + c["summary_line"]
        for days in (7, 30):
            if f"delta_{days}d" in c:
                text += f" · {days}d change {c[f'delta_{days}d']:+.5g}"
        lines.append(text)
    if payload["skipped"]:
        lines.append("Disabled: " + ", ".join(payload["skipped"]))
    if payload["unavailable"]:
        lines.append("Unavailable: " + ", ".join(payload["unavailable"]))
    return "\n".join(lines + payload["divergences"])
