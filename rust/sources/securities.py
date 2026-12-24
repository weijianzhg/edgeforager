"""Equity, futures, options, volatility, filings and short volume."""

import re
import xml.etree.ElementTree as ET
from datetime import datetime
from urllib.error import HTTPError

from data_core import (
    BROWSER,
    CLIENT,
    action,
    bound,
    business_days,
    card,
    get,
    number,
    read,
    rows,
    series,
    stamp,
    today,
    token,
)


@action("yahoo.get_history")
def history(symbol="SPY", period="3mo", interval="1d"):
    data = get(
        "https://query1.finance.yahoo.com/v8/finance/chart/" + token(symbol),
        {"range": period, "interval": interval},
        headers={"User-Agent": CLIENT},
    )
    result = data["chart"]["result"][0]
    quotes = result["indicators"]["quote"][0]
    return {
        "symbol": result["meta"]["symbol"],
        "currency": result["meta"]["currency"],
        "prices": {
            stamp(t): v
            for t, v in zip(result["timestamp"], quotes["close"])
            if v is not None
        },
    }


@action("yahoo.yahoo_signal")
def price(symbol="SPY"):
    h = history(symbol)
    return series(
        "yahoo_" + symbol, h["symbol"], "Yahoo Finance", h["prices"], h["currency"]
    )


@action("real_assets.get_series")
def physical(symbol="TTF=F"):
    return history(symbol)


@action("real_assets.get_many")
def assets(symbols=("TTF=F", "BDRY", "SRUUF", "^SKEW")):
    return [physical(s) for s in symbols]


@action("real_assets.real_asset_signal")
def asset_card(symbol="TTF=F"):
    c = price(symbol)
    c["id"] = "asset_" + symbol
    return c


@action("fed_funds.get_fed_rate_path")
def path(count=3):
    result = []
    t = today()
    for offset in range(bound(count, 12)):
        year, month = divmod(t.month - 1 + offset, 12)
        year += t.year
        contract = "ZQ" + "FGHJKMNQUVXZ"[month] + str(year)[-2:] + ".CBT"
        q = price(contract)
        result.append(
            {
                "delivery": f"{year}-{month + 1:02}",
                "contract": contract,
                "as_of": q["as_of"],
                "implied_monthly_average": 100 - q["latest"],
            }
        )
    return result


@action("fed_funds.fed_path_signal")
def fed(months_ahead=1):
    row = path(int(months_ahead) + 1)[-1]
    return card(
        "fed_" + row["delivery"],
        row["delivery"] + " implied average Fed funds rate",
        row["contract"],
        row["implied_monthly_average"],
        "%",
        row["as_of"],
    )


@action("options.get_expirations")
def expirations(symbol="AAPL"):
    return get(f"https://api.marketdata.app/v1/options/expirations/{token(symbol)}/")[
        "expirations"
    ]


@action("options.get_chain")
def options(symbol="AAPL", expiration=None):
    chain = get(
        f"https://api.marketdata.app/v1/options/chain/{token(symbol)}/",
        {"expiration": expiration},
    )
    return [
        {k: v[i] for k, v in chain.items() if isinstance(v, list)}
        for i in range(len(chain["optionSymbol"]))
    ]


@action("cftc.list_reports")
def positions(contract="088691", limit=8, financial=False):
    source = "gpe5-46if" if financial else "72hh-3qpy"
    return get(
        f"https://publicreporting.cftc.gov/resource/{source}.json",
        {
            "cftc_contract_market_code": contract,
            "$limit": bound(limit),
            "$order": "report_date_as_yyyy_mm_dd DESC",
        },
    )


@action("cftc.get_financial_positioning")
def financial(contract="13874A"):
    return positions(contract, financial=True)


def net_positions(contract, financial):
    long, short = (
        ("lev_money_positions_long", "lev_money_positions_short")
        if financial
        else ("m_money_positions_long_all", "m_money_positions_short_all")
    )
    data = positions(contract, financial=financial)
    return series(
        "cftc_" + contract,
        data[0]["contract_market_name"]
        + (" leveraged funds" if financial else " managed money"),
        "CFTC",
        {
            r["report_date_as_yyyy_mm_dd"][:10]: number(r[long]) - number(r[short])
            for r in data
        },
        "net contracts",
        14,
    )


@action("cftc.cftc_cot_signal")
def cot(contract="088691"):
    return net_positions(contract, False)


@action("cftc.cftc_tff_signal")
def tff(contract="13874A"):
    return net_positions(contract, True)


SEC = {"User-Agent": "EdgeForager/0.3 (support@tunedtensor.com)"}


@action("edgar.search_filings")
def filings(query="semiconductor", form="10-K", limit=10):
    return get(
        "https://efts.sec.gov/LATEST/search-index",
        {"q": query, "forms": form},
        headers=SEC,
    )["hits"]["hits"][: bound(limit)]


@action("edgar.get_insider_transactions")
def insider(cik="1045810", limit=10):
    data = get(f"https://data.sec.gov/submissions/CIK{int(cik):010}.json", headers=SEC)
    table = data["filings"]["recent"]
    return [
        {
            k: table[k][i]
            for k in ("filingDate", "accessionNumber", "primaryDocument", "form")
        }
        for i, f in enumerate(table["form"])
        if f == "4"
    ][: bound(limit)]


@action("edgar.get_form4_trades")
def trades(cik="1045810", limit=1):
    result = []
    for file in insider(cik, bound(limit, 5)):
        accession = token(file["accessionNumber"].replace("-", ""))
        doc = token(file["primaryDocument"].split("/")[-1])
        base = f"https://www.sec.gov/Archives/edgar/data/{int(cik)}/{accession}/{doc}"
        xml = read(base, headers=SEC, limit=2000000)
        if b"<!DOCTYPE" in xml.upper():
            raise ValueError("Unsupported XML")
        for item in ET.fromstring(xml).iter("nonDerivativeTransaction"):
            result.append(
                {
                    "filing": base,
                    "date": item.findtext("transactionDate/value"),
                    "code": item.findtext("transactionCoding/transactionCode"),
                    "shares": item.findtext(
                        "transactionAmounts/transactionShares/value"
                    ),
                    "price": item.findtext(
                        "transactionAmounts/transactionPricePerShare/value"
                    ),
                }
            )
    return result


@action("edgar.form4_signal")
def form_card(cik="1045810"):
    data = trades(cik, 2)
    net = sum(
        number(x["shares"]) * (1 if x["code"] == "P" else -1)
        for x in data
        if x["code"] in ["P", "S"]
    )
    return card(
        "form4_" + str(cik),
        f"CIK {cik} reported purchases minus sales in two latest forms",
        "SEC",
        net,
        "shares",
        max(x["date"] for x in data),
        45,
    )


@action("fear_greed.get_index")
def sentiment():
    return get(
        "https://production.dataviz.cnn.io/index/fearandgreed/graphdata",
        headers={
            "User-Agent": BROWSER,
            "Accept": "application/json",
            "Referer": "https://edition.cnn.com/",
        },
    )["fear_and_greed"]


@action("fear_greed.fear_greed_signal")
def fear():
    r = sentiment()
    return card(
        "fear_greed", "Fear and Greed Index", "CNN", r["score"], "/100", r["timestamp"]
    )


@action("cboe.get_index_history")
def index(symbol="VIX"):
    data = rows(
        f"https://cdn-api.cboe.com/api/global/us_indices/daily_prices/{token(symbol)}_History.csv"
    )
    out = {}
    for r in data:
        if not r.get("DATE"):
            continue
        key = datetime.strptime(r["DATE"], "%m/%d/%Y").date().isoformat()
        out[key] = number(r.get("CLOSE") or r[symbol])
    return out


def recent(fetch):
    for d in business_days():
        try:
            result = fetch(d)
            if result:
                return str(d), result
        except HTTPError as exc:
            if exc.code not in (403, 404):
                raise
    raise ValueError("No recent publication")


@action("cboe.get_put_call_ratios")
def ratios():
    d, data = recent(
        lambda d: get(
            f"https://cdn.cboe.com/data/us/options/market_statistics/daily/{d}_daily_options"
        )["ratios"]
    )
    return {"date": d, "ratios": {x["name"]: x["value"] for x in data}}


@action("cboe.get_vix_term_structure")
def term():
    return [vol(i) for i in ["VIX9D", "VIX", "VIX3M"]]


@action("cboe.get_vx_futures")
def futures():
    d, data = recent(
        lambda d: [
            x
            for x in rows(
                "https://www.cboe.com/us/futures/market_statistics/settlement/csv",
                {"dt": d},
            )
            if x["Product"] == "VX" and re.fullmatch("VX/[A-Z][0-9]+", x["Symbol"])
        ]
    )
    return {"date": d, "contracts": sorted(data, key=lambda x: x["Expiration Date"])}


@action("cboe.cboe_volatility_signal")
def vol(symbol="VIX"):
    return series("cboe_" + symbol, symbol, "Cboe", index(symbol), "points")


@action("cboe.cboe_put_call_signal")
def put():
    r = ratios()
    return card(
        "cboe_put_call",
        "Total put/call",
        "Cboe",
        r["ratios"]["TOTAL PUT/CALL RATIO"],
        "x",
        r["date"],
    )


@action("cboe.cboe_vx_futures_signal")
def vx():
    r = futures()
    return card(
        "cboe_vx",
        "Front monthly VX settlement",
        "Cboe",
        r["contracts"][0]["Price"],
        "points",
        r["date"],
    )


def shortday(d):
    return rows(
        f"https://cdn.finra.org/equity/regsho/daily/CNMSshvol{d:%Y%m%d}.txt",
        delimiter="|",
    )


@action("finra.get_many")
def shortvol(symbols=("NVDA", "AAPL")):
    _d, data = recent(shortday)
    return {x["Symbol"]: x for x in data if x["Symbol"] in symbols}


@action("finra.get_short_volume")
def short(symbol="NVDA"):
    return shortvol([symbol])[symbol]


@action("finra.get_short_volume_history")
def short_history(symbol="NVDA", days=3):
    data = []
    for d in business_days(bound(days, 10)):
        try:
            data.extend(x for x in shortday(d) if x["Symbol"] == symbol)
        except HTTPError as exc:
            if exc.code not in (403, 404):
                raise
        if len(data) >= int(days):
            break
    return data


@action("finra.finra_short_signal")
def short_card(symbol="NVDA"):
    v = short(symbol)
    return card(
        "finra_" + symbol,
        symbol + " short share of reported volume",
        "FINRA",
        100 * number(v["ShortVolume"]) / number(v["TotalVolume"]),
        "%",
        datetime.strptime(v["Date"], "%Y%m%d").date().isoformat(),
    )
