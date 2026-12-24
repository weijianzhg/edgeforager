"""Rates, macroeconomic data, bond auctions and housing."""

import csv
import io
from datetime import datetime, timedelta
from zipfile import ZipFile

from data_core import action, bound, card, get, number, read, rows, series, today, token


def bis_bulk(archive, dataset, dimensions, year):
    """Keep BIS series dimensions intact when the primary SDMX endpoint is down."""
    output = io.StringIO()
    writer = csv.writer(output)
    writer.writerow(["REF_AREA", "TIME_PERIOD", "OBS_VALUE"])
    with ZipFile(archive) as zipped:
        info = zipped.getinfo(dataset + "_csv_flat.csv")
        if info.file_size > 600_000_000:
            raise ValueError("BIS archive exceeds size limit")
        with zipped.open(info) as raw:
            reader = csv.reader(io.TextIOWrapper(raw, encoding="utf-8-sig", newline=""))
            headers = [h.partition(":")[0] for h in next(reader)]
            filters = [(headers.index(k), allowed) for k, allowed in dimensions.items()]
            area = headers.index(
                "REF_AREA" if dataset == "WS_CBPOL" else "BORROWERS_CTY"
            )
            period, value = headers.index("TIME_PERIOD"), headers.index("OBS_VALUE")
            for row in reader:
                if not row or row[period][:4] < str(year):
                    continue
                if all(
                    row[idx].partition(":")[0] in allowed for idx, allowed in filters
                ):
                    writer.writerow(
                        [row[area].partition(":")[0], row[period], row[value]]
                    )
    return output.getvalue()


def bis(dataset, country, years, measure=None):
    filters = (
        {"REF_AREA": {country.upper()}, "FREQ": {"M"}}
        if measure is None
        else {
            "FREQ": {"Q"},
            "TC_BORROWERS": {"P"},
            "TC_LENDERS": {"A"},
            "BORROWERS_CTY": {country.upper()},
            "CG_DTYPE": {measure},
        }
    )
    b = read(
        f"https://data.bis.org/static/bulk/{dataset}_csv_flat.zip", limit=12_000_000
    )
    data = bis_bulk(io.BytesIO(b), dataset, filters, today().year - bound(years, 50))
    return sorted(csv.DictReader(io.StringIO(data)), key=lambda x: x["TIME_PERIOD"])


@action("bis.get_policy_rates")
def policy(country="US", years=3):
    return bis("WS_CBPOL", country, years)


@action("bis.get_credit_to_gdp")
def credit(country="US", years=5, measure="C"):
    return bis("WS_CREDIT_GAP", country, years, measure)


FRED = {
    "T10Y2Y": ("10Y minus 2Y yield", "pp"),
    "BAMLH0A0HYM2": ("High yield credit spread", "pp"),
    "UNRATE": ("US unemployment", "%"),
    "DFF": ("Effective federal funds rate", "%"),
    "DGS10": ("US 10Y yield", "%"),
    "CPIAUCSL": ("US CPI", "index"),
    "DGS2": ("US 2Y yield", "%"),
    "DGS3MO": ("US 3M yield", "%"),
    "BAMLCC0A0CM": ("US corporate spread", "pp"),
    "VIXCLS": ("VIX", "points"),
    "DCOILWTICO": ("WTI", "USD/bbl"),
}


@action("fred.list_series")
def fred_ids():
    return FRED


@action("fred.get_series")
def fred(series_id="T10Y2Y", days=365):
    key = token(series_id.upper())
    start = str(today() - timedelta(days=bound(days, 36500)))
    data = rows(
        "https://fred.stlouisfed.org/graph/fredgraph.csv", {"id": key, "cosd": start}
    )
    return {
        r["observation_date"]: number(r[key]) for r in data if r[key] not in ("", ".")
    }


@action("fred.get_many")
def multiple(series_ids=("UNRATE", "DGS10")):
    return {i: fred(i) for i in series_ids}


@action("fred.fred_signal")
def fred_signal(series_id="T10Y2Y"):
    key = series_id.upper()
    title, unit = FRED.get(key, (key, "series units"))
    return series(
        "fred_" + key.lower(),
        title,
        "FRED",
        fred(key),
        unit,
        45 if key in ["UNRATE", "CPIAUCSL"] else 7,
    )


@action("worldbank.get_indicator")
def worldbank(country="US", indicator="NY.GDP.MKTP.KD.ZG", years=8):
    url = f"https://api.worldbank.org/v2/country/{token(country)}/indicator/{token(indicator)}"
    resp = get(url, {"format": "json", "per_page": bound(years)})
    if not isinstance(resp, list) or len(resp) < 2 or not isinstance(resp[1], list):
        raise ValueError("No World Bank observations returned")
    return [x for x in resp[1] if x["value"] is not None]


@action("treasury.list_yield_curve")
def yield_curve(year=None):
    y = int(year or today().year)
    return rows(
        f"https://home.treasury.gov/resource-center/data-chart-center/interest-rates/daily-treasury-rates.csv/{y}/all",
        {
            "type": "daily_treasury_yield_curve",
            "field_tdr_date_value": y,
            "page": "",
            "_format": "csv",
        },
    )


@action("treasury.latest_yield_curve")
def curve():
    values = yield_curve() or yield_curve(today().year - 1)
    return max(values, key=lambda r: datetime.strptime(r["Date"], "%m/%d/%Y"))


FISCAL = (
    "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v1/accounting/"
)


@action("treasury.list_exchange_rates")
def fx(limit=50):
    return get(
        FISCAL + "od/rates_of_exchange",
        {"sort": "-record_date", "page[size]": bound(limit, 500)},
    )["data"]


@action("fiscal_data.get_tga_balance")
def tga():
    data = get(
        FISCAL + "dts/operating_cash_balance",
        {"sort": "-record_date", "page[size]": 120},
    )["data"]
    return {
        r["record_date"]: number(r["open_today_bal"])
        for r in data
        if "Closing Balance" in r["account_type"]
    }


@action("fiscal_data.tga_signal")
def tga_card():
    return series(
        "fiscal_tga", "Treasury closing balance", "US Treasury", tga(), "USD million"
    )


@action("fiscal_data.list_auctions")
def auctions(security="Note", days=90):
    return get(
        "https://www.treasurydirect.gov/TA_WS/securities/auctioned",
        {"format": "json", "type": security, "days": bound(days, 365)},
    )


@action("fiscal_data.get_auction_demand")
def demand(security="Note"):
    return {
        r["competitiveAuctionCloseDate"][:10] + " " + r["cusip"]: number(
            r["bidToCoverRatio"]
        )
        for r in auctions(security)
        if r.get("bidToCoverRatio")
    }


@action("fiscal_data.auction_signal")
def auction_card(security="Note"):
    data = demand(security)
    key = max(data)
    return card(
        "auction_" + security,
        "Bid to cover " + key[11:],
        "TreasuryDirect",
        data[key],
        "x",
        key[:10],
        40,
    )


NY = "https://markets.newyorkfed.org/api/"


@action("nyfed.get_reference_rates")
def ref():
    return get(NY + "rates/all/latest.json")["refRates"]


@action("nyfed.get_rate_history")
def rates(rate="SOFR", days=60):
    path = {
        "SOFR": "secured/sofr",
        "EFFR": "unsecured/effr",
        "OBFR": "unsecured/obfr",
        "TGCR": "secured/tgcr",
        "BGCR": "secured/bgcr",
    }[rate.upper()]
    return get(
        NY + "rates/" + path + "/search.json",
        {"startDate": today() - timedelta(days=bound(days, 1000)), "endDate": today()},
    )["refRates"]


def operations(kind, days):
    data = get(
        NY + "rp/results/search.json",
        {"startDate": today() - timedelta(days=bound(days, 200)), "endDate": today()},
    )
    totals = {}
    for r in data["repo"]["operations"]:
        if r["term"] == "Overnight" and r["operationType"] == kind:
            d = r["operationDate"]
            totals[d] = totals.get(d, 0) + number(r["totalAmtAccepted"]) / 1e9
    return totals


@action("nyfed.get_standing_repo")
def repo(days=45):
    return operations("Repo", days)


@action("nyfed.get_reverse_repo")
def reverse(days=45):
    return operations("Reverse Repo", days)


@action("nyfed.nyfed_liquidity_signal")
def liquidity(metric="reverse_repo"):
    if metric in ("reverse_repo", "standing_repo"):
        values = reverse() if metric == "reverse_repo" else repo()
        return series(
            "nyfed_" + metric, metric.replace("_", " "), "NY Fed", values, "USD bn"
        )
    return series(
        "nyfed_" + metric,
        metric,
        "NY Fed",
        {x["effectiveDate"]: x["percentRate"] for x in rates(metric)},
        "%",
    )


@action("zillow.get_series")
def housing(metric="rent"):
    file = {
        "rent": "zori/Metro_zori_uc_sfrcondomfr_sm_month",
        "home": "zhvi/Metro_zhvi_uc_sfrcondo_tier_0.33_0.67_sm_sa_month",
    }[metric]
    line = rows(
        "https://files.zillowstatic.com/research/public_csvs/" + file + ".csv",
        limit=96000,
        prefix=True,
    )[0]
    if line["RegionName"] != "United States":
        raise ValueError("Missing nationwide row")
    return {k: number(v) for k, v in line.items() if k.startswith(("19", "20")) and v}


@action("zillow.get_rent_index")
def rent():
    return housing("rent")


@action("zillow.get_home_value_index")
def home():
    return housing("home")


@action("zillow.zillow_signal")
def housing_card(metric="rent"):
    return series(
        "zillow_" + metric,
        "US " + metric + " index",
        "Zillow",
        housing(metric),
        "USD",
        70,
    )
