"""Digital assets, derivatives, mining, lending rates and on-chain balances."""

from data_core import action, bound, card, get, number, series, stamp, token

CG = "https://api.coingecko.com/api/v3/"


@action("coingecko.get_prices")
def quotes(ids=("bitcoin", "ethereum"), currency="usd"):
    return get(
        CG + "simple/price",
        {
            "ids": ",".join(ids),
            "vs_currencies": currency,
            "include_last_updated_at": "true",
            "include_24hr_change": "true",
        },
    )


@action("coingecko.get_global")
def global_data():
    return get(CG + "global")["data"]


@action("coingecko.list_markets")
def markets(limit=10, currency="usd"):
    return get(
        CG + "coins/markets", {"vs_currency": currency, "per_page": bound(limit)}
    )


def deribit(method, **params):
    return get("https://www.deribit.com/api/v2/public/" + method, params)["result"]


@action("deribit.list_instruments")
def instruments(currency="BTC", kind="future"):
    return deribit("get_instruments", currency=currency, kind=kind)


@action("deribit.get_order_book")
def book(instrument="BTC-PERPETUAL", depth=10):
    return deribit("get_order_book", instrument_name=instrument, depth=bound(depth))


@action("deribit.get_option_chain")
def options(currency="BTC"):
    return deribit("get_book_summary_by_currency", currency=currency, kind="option")


@action("deribit.get_futures_term_structure")
def futures(currency="BTC"):
    by_name = {
        x["instrument_name"]: x["expiration_timestamp"]
        for x in instruments(currency)
        if x["settlement_period"] != "perpetual"
    }
    return sorted(
        [
            dict(x, expiry=by_name[x["instrument_name"]])
            for x in deribit(
                "get_book_summary_by_currency", currency=currency, kind="future"
            )
            if x["instrument_name"] in by_name
        ],
        key=lambda r: r["expiry"],
    )


def hyper(request):
    return get("https://api.hyperliquid.xyz/info", body={"type": request})


@action("hyperliquid.list_assets")
def assets():
    return [x["name"] for x in hyper("meta")["universe"] if not x.get("isDelisted")]


@action("hyperliquid.get_assets")
def contexts():
    meta, data = hyper("metaAndAssetCtxs")
    return {
        x["name"]: row
        for x, row in zip(meta["universe"], data, strict=True)
        if not x.get("isDelisted")
    }


@action("hyperliquid.get_asset")
def asset(symbol="BTC"):
    return contexts()[symbol]


@action("hyperliquid.get_predicted_fundings")
def predicted():
    return dict(hyper("predictedFundings"))


@action("hyperliquid.hyperliquid_funding_signal")
def hourly(symbol="BTC"):
    return card(
        "funding_" + symbol,
        symbol + " hourly funding",
        "Hyperliquid",
        number(asset(symbol)["funding"]) * 100,
        "%",
    )


@action("hyperliquid.hyperliquid_perp_signal")
def perp(symbol="BTC"):
    return card(
        "perp_" + symbol,
        symbol + " perpetual mark",
        "Hyperliquid",
        asset(symbol)["markPx"],
        "USD",
    )


@action("crypto_oi.get_venue")
def venue(symbol="BTC", exchange="okx"):
    pair = symbol.upper() + "USDT"
    if exchange == "okx":
        url = "https://www.okx.com/api/v5/public/"
        p = {"instId": symbol.upper() + "-USDT-SWAP"}
        oi = get(url + "open-interest", dict(p, instType="SWAP"))["data"][0]
        funding = get(url + "funding-rate", p)["data"][0]
        usd, rate, ts = oi["oiUsd"], funding["fundingRate"], oi["ts"]
    elif exchange == "bybit":
        payload = get(
            "https://api.bybit.com/v5/market/tickers",
            {"category": "linear", "symbol": pair},
        )
        row = payload["result"]["list"][0]
        usd, rate, ts = row["openInterestValue"], row["fundingRate"], payload["time"]
    elif exchange == "binance":
        url = "https://fapi.binance.com/fapi/v1/"
        oi = get(url + "openInterest", {"symbol": pair})
        mark = get(url + "premiumIndex", {"symbol": pair})
        usd, rate, ts = (
            number(oi["openInterest"]) * number(mark["markPrice"]),
            mark["lastFundingRate"],
            oi["time"],
        )
    else:
        raise ValueError("Unknown exchange")
    return {
        "exchange": exchange,
        "usd": number(usd),
        "funding_rate": number(rate),
        "as_of": stamp(number(ts) / 1000),
    }


@action("crypto_oi.get_open_interest")
def oi(symbol="BTC"):
    parts = []
    missing = {}
    for name in ("okx", "bybit", "binance"):
        try:
            parts.append(venue(symbol, name))
        except (OSError, KeyError, ValueError, IndexError, TypeError) as e:
            missing[name] = str(e)
    if not parts:
        raise ValueError("No exchange returned open interest")
    return {
        "total_usd": sum(x["usd"] for x in parts),
        "exchanges": parts,
        "missing": missing,
    }


@action("crypto_oi.get_many")
def interests(symbols=("BTC", "ETH")):
    return {k: oi(k) for k in symbols}


@action("crypto_oi.crypto_oi_signal")
def oi_card(symbol="BTC"):
    data = oi(symbol)
    names = ",".join(x["exchange"] for x in data["exchanges"])
    return card(
        "oi_" + symbol + "_" + names,
        symbol + " open interest",
        names,
        data["total_usd"],
        "USD",
        min(x["as_of"] for x in data["exchanges"]),
    )


@action("defillama.list_chains")
def chains():
    return get("https://api.llama.fi/v2/chains")


@action("defillama.get_chain_tvl")
def tvl(chain="Ethereum"):
    return {
        stamp(r["date"]): r["tvl"]
        for r in get("https://api.llama.fi/v2/historicalChainTvl/" + token(chain))
        if r["tvl"] is not None
    }


@action("defillama.get_stablecoin_supply")
def stable():
    return {
        stamp(r["date"]): r["totalCirculatingUSD"]["peggedUSD"]
        for r in get("https://stablecoins.llama.fi/stablecoincharts/all")
        if r.get("totalCirculatingUSD", {}).get("peggedUSD")
    }


@action("defillama.stablecoin_signal")
def supply():
    return series("stable_usd", "Dollar stablecoins", "DefiLlama", stable(), "USD")


@action("defillama.defi_tvl_signal")
def locked(chain="Ethereum"):
    return series(
        "tvl_" + chain, chain + " value locked", "DefiLlama", tvl(chain), "USD"
    )


@action("defi_yields.get_stablecoin_lending_rates")
def pools(symbol="USDC", chain="Ethereum"):
    rows = get("https://yields.llama.fi/pools", limit=48_000_000)["data"]
    return sorted(
        [
            x
            for x in rows
            if x["symbol"] == symbol
            and x["chain"] == chain
            and x["project"] in ("aave-v3", "compound-v3")
            and x["apy"] is not None
        ],
        key=lambda x: -x["tvlUsd"],
    )


@action("defi_yields.defi_yield_signal")
def lending(symbol="USDC", chain="Ethereum"):
    p = pools(symbol, chain)[0]
    return card(
        "yield_" + p["pool"],
        chain + " " + symbol + " supply APY",
        p["project"],
        p["apy"],
        "%",
    )


MEM = "https://mempool.space/api/v1/"


@action("btc_mining.get_hashrate")
def hash_rate():
    return {
        stamp(x["timestamp"]): x["avgHashrate"] / 1e18
        for x in get(MEM + "mining/hashrate/1m")["hashrates"]
    }


@action("btc_mining.get_fees")
def fees():
    return get(MEM + "fees/recommended")


@action("btc_mining.get_difficulty_adjustment")
def difficulty():
    return get(MEM + "difficulty-adjustment")


@action("btc_mining.get_snapshot")
def mining():
    return {"hashrate": hash_rate(), "fees": fees(), "difficulty": difficulty()}


@action("btc_mining.btc_mining_signal")
def mining_card():
    return series("btc_hash", "Bitcoin hash rate", "mempool.space", hash_rate(), "EH/s")
