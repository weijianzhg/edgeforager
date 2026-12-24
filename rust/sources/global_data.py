"""China prices, GPU rental quotes and language model list prices."""

import json
from statistics import median

from data_core import action, business_days, card, get, number, read, series, stamp
from securities import history


@action("eastmoney.get_quote")
def quote(secid="1.600519"):
    points = bars(secid)
    day = max(points)
    return {"symbol": secid, "last": points[day], "date": day, "kind": "daily close"}


@action("eastmoney.get_history")
def bars(secid="1.600519"):
    # Eastmoney margin-eligible equity reports include the official closing price.
    import re

    if not re.fullmatch(r"[01]\.[0-9]{6}", secid):
        raise ValueError("Expected market.code")
    params = {
        "reportName": "RPTA_WEB_RZRQ_GGMX",
        "columns": "SCODE,SPJ,DATE",
        "pageSize": 90,
        "sortColumns": "DATE",
        "sortTypes": -1,
        "filter": f'(SCODE="{secid[2:]}")',
    }
    data = get("https://datacenter-web.eastmoney.com/api/data/v1/get", params)[
        "result"
    ]["data"]
    return {r["DATE"][:10]: number(r["SPJ"]) for r in data if r["SPJ"] is not None}


def eastmoney_flow(host, path, params, field):
    # The publisher also serves a delayed feed when the main feed is unavailable.
    for source in (host, "push2delay"):
        try:
            data = get(f"https://{source}.eastmoney.com/api/qt/{path}", params)
            result = (data.get("data") or {}).get(field)
            if result:
                return {"feed": source, field: result}
        except OSError:
            if source == "push2delay":
                raise
    raise ValueError("Eastmoney has no flow data for this selection")


@action("eastmoney.get_fund_flow")
def flow(secid="1.600519"):
    return eastmoney_flow(
        "push2his",
        "stock/fflow/daykline/get",
        {
            "secid": secid,
            "klt": 101,
            "lmt": 10,
            "fields1": "f1,f2,f3,f7",
            "fields2": "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61",
        },
        "klines",
    )


@action("eastmoney.list_sector_fund_flow")
def sectors():
    return eastmoney_flow(
        "push2",
        "clist/get",
        {
            "pn": 1,
            "pz": 10,
            "np": 1,
            "invt": 2,
            "fid": "f62",
            "po": 1,
            "fltt": 2,
            "fs": "m:90+t:2",
            "fields": "f3,f12,f14,f62,f184",
        },
        "diff",
    )


@action("china_macro.get_bond_yields")
def bonds():
    return get(
        "https://www.chinamoney.com.cn/ags/ms/cm-u-bk-currency/SddsIntrRateGovYldHis",
        {"pageSize": 30},
    )["records"]


@action("china_macro.get_cny_fixing")
def fix():
    r = get(
        "https://www.chinamoney.com.cn/ags/ms/cm-u-bk-ccpr/CcprHisNew", {"pageSize": 30}
    )
    i = r["data"]["head"].index("USD/CNY")
    return {x["date"]: number(x["values"][i]) for x in r["records"]}


@action("china_macro.get_cnh_spread")
def spread():
    a, b = [history(symbol)["prices"] for symbol in ("CNH=X", "CNY=X")]
    offshore, onshore = [{k[:10]: v for k, v in prices.items()} for prices in (a, b)]
    return {d: offshore[d] - onshore[d] for d in offshore.keys() & onshore.keys()}


@action("china_macro.get_margin_balance")
def margin():
    return get(
        "https://datacenter-web.eastmoney.com/api/data/v1/get",
        {
            "reportName": "RPTA_RZRQ_LSHJ",
            "columns": "ALL",
            "sortColumns": "DIM_DATE",
            "sortTypes": -1,
            "pageSize": 20,
        },
    )["result"]["data"]


@action("china_macro.get_stock_connect")
def connect():
    return get(
        "https://push2delay.eastmoney.com/api/qt/kamt/get",
        {"fields1": "f1,f2,f3,f4", "fields2": "f51,f52,f53,f54,f63"},
    )["data"]


@action("china_macro.get_snapshot")
def macro():
    return {"bond_yields": bonds(), "fixing": fix()}


@action("china_macro.china_macro_signal")
def fix_card():
    return series("cny_fix", "USD/CNY fixing", "ChinaMoney", fix(), "CNY/USD", 10)


CONTRACTS = {
    "EC": (142, "points"),
    "LC": (225, "CNY/t"),
    "LH": (114, "CNY/t"),
    "RB": (113, "CNY/t"),
    "HC": (113, "CNY/t"),
    "I": (114, "CNY/t"),
    "JM": (114, "CNY/t"),
    "CU": (113, "CNY/t"),
    "SC": (142, "CNY/bbl"),
}


@action("china_futures.get_quote")
def contract(symbol="EC"):
    exchange, unit = CONTRACTS[symbol]
    key = f"{exchange}_{symbol.lower()}m"
    q = get(f"https://futsseapi.eastmoney.com/static/{key}_qt")["qt"]
    return {
        "symbol": symbol,
        "unit": unit,
        "price": number(q["p"]),
        "volume": q["vol"],
        "as_of": stamp(q["utime"]),
    }


@action("china_macro.get_futures")
@action("china_futures.get_quotes")
def contracts(symbols=("EC", "LC", "LH", "RB")):
    return [contract(s) for s in symbols]


@action("china_futures.china_futures_signal")
def freight(symbol="EC"):
    r = contract(symbol)
    return card(
        "futures_" + symbol,
        symbol + " active futures",
        "Eastmoney",
        r["price"],
        r["unit"],
        r["as_of"],
    )


@action("sge_gold.get_quote")
def gold():
    import re

    for day in business_days():
        text = read(
            "https://www.sge.com.cn/sjzx/quotation_daily_new",
            {"start_date": day, "end_date": day},
        ).decode("utf-8")
        for tr in re.findall(r"<tr[^>]*>(.*?)</tr>", text, re.DOTALL):
            cells = [
                cell.strip()
                for cell in re.findall(
                    r"<td[^>]*>(.*?)</td>",
                    re.sub("<!--.*?-->", "", tr, flags=re.DOTALL),
                    re.DOTALL,
                )
            ]
            if cells[:2] == [str(day), "Au99.99"]:
                return {"date": str(day), "close": number(cells[5]), "unit": "CNY/g"}
    raise ValueError("No recent Shanghai gold close")


@action("sge_gold.get_premium")
def premium():
    s = gold()

    def close(symbol):
        return {d[:10]: v for d, v in history(symbol)["prices"].items()}[s["date"]]

    usd = s["close"] * 31.1034768 / close("CNY=X")
    future = close("GC=F")
    return {
        "sge_usd": usd,
        "futures_usd": future,
        "spread": usd - future,
        "date": s["date"],
        "basis": "Same calendar date, different market closes",
    }


@action("sge_gold.shanghai_gold_signal")
def shanghai():
    q = gold()
    return card(
        "au9999",
        "Au99.99 close",
        "Shanghai Gold Exchange",
        q["close"],
        "CNY/g",
        q["date"],
    )


@action("gpu_cloud.list_gpus")
def gpus():
    return get("https://unitedcompute.ai/api/v1/gpus")["gpus"]


@action("gpu_cloud.get_quotes")
def cloud(gpu="H100"):
    r = get("https://unitedcompute.ai/api/v1/offers", {"gpu": gpu})
    return [
        x
        for x in r["offers"]
        if gpu.lower() in x["gpu_name"].lower()
        and x["currency"] == "USD"
        and x["pricing"] == "on_demand"
        and x["in_stock"]
        and x["gpu_count"] == 1
    ]


@action("gpu_cloud.get_quote")
def cheapest(gpu="H100"):
    return min(cloud(gpu), key=lambda x: x["price_per_hour"])


@action("gpu_cloud.gpu_cloud_signal")
def rental(gpu="H100"):
    return card(
        "gpu_cloud_" + gpu,
        gpu + " median on demand",
        "United Compute",
        median(x["price_per_hour"] for x in cloud(gpu)),
        "USD/hour",
    )


@action("gpu_spot.get_akash_quote")
def akash(gpu="H100"):
    data = get("https://console-api.akash.network/v1/gpu-prices")
    return [
        x
        for x in data["models"]
        if x["model"].upper() == gpu.upper() and x["price"]["currency"] == "USD"
    ]


@action("gpu_spot.get_vast_quote")
def vast(gpu="H100"):
    q = {
        "limit": 100,
        "rentable": {"eq": True},
        "rented": {"eq": False},
        "gpu_name": {"in": [gpu, gpu + " SXM", gpu + " PCIE", gpu + " NVL"]},
    }
    items = get("https://console.vast.ai/api/v0/bundles/", {"q": json.dumps(q)})[
        "offers"
    ]
    return [
        {"gpu": x["gpu_name"], "usd_per_gpu_hour": x["dph_total"] / x["num_gpus"]}
        for x in items
        if gpu.upper() in x["gpu_name"].upper()
    ]


@action("gpu_spot.get_spot_prices")
def spot(gpu="H100"):
    return {"akash": akash(gpu), "vast": vast(gpu)}


@action("gpu_spot.gpu_spot_signal")
def spot_card(gpu="H100"):
    prices = [
        x["price"]["min"] for x in akash(gpu) if x["availability"]["available"] > 0
    ]
    return card(
        "akash_" + gpu,
        gpu + " lowest available offer",
        "Akash",
        min(prices),
        "USD/hour",
    )


@action("openrouter.list_models")
def models():
    return get("https://openrouter.ai/api/v1/models")["data"]


@action("openrouter.get_token_prices")
def prices():
    return {
        x["id"]: {
            "input": number(x["pricing"]["prompt"]) * 1e6,
            "output": number(x["pricing"]["completion"]) * 1e6,
        }
        for x in models()
        if x.get("pricing", {}).get("prompt")
        and x["pricing"].get("completion")
        and "text" in x["architecture"]["output_modalities"]
        and number(x["pricing"]["prompt"]) > 0
        and number(x["pricing"]["completion"]) >= 0
    }


@action("openrouter.token_price_signal")
def price_card():
    return card(
        "model_input",
        "Median paid text model input price",
        "OpenRouter",
        median(x["input"] for x in prices().values()),
        "USD/million tokens",
    )
