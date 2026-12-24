"""Prediction venues, resolution details and public search."""

import html
import json
import re
from urllib.parse import parse_qs, urlsplit

from data_core import CLIENT, action, bound, card, get, number, read, stamp, token

GAMMA = "https://gamma-api.polymarket.com/"
CLOB = "https://clob.polymarket.com/"
K = "https://api.elections.kalshi.com/trade-api/v2/"


@action("polymarket.list_events")
def events(limit=5):
    return get(
        GAMMA + "events", {"closed": "false", "active": "true", "limit": bound(limit)}
    )


@action("polymarket.get_event")
def event(event_id):
    return get(GAMMA + "events/" + token(event_id))


@action("polymarket.search_events")
def find(query="recession", limit=5):
    return get(
        GAMMA + "public-search",
        {"q": query, "limit_per_type": bound(limit), "events_status": "active"},
    ).get("events", [])


@action("polymarket.get_order_book")
def pmbook(token_id):
    return get(CLOB + "book", {"token_id": token_id})


@action("polymarket.get_price_history")
def trail(token_id, interval="1w"):
    return get(
        "https://data-api.polymarket.com/v2/prices-history",
        {"token_id": token_id, "interval": interval, "bucket_seconds": 3600},
    )["data"]


@action("polymarket.polymarket_signal")
def pm_card(token_id):
    p = trail(token_id)
    return series_for_pm(token_id, p)


def series_for_pm(token_id, points):
    from data_core import series

    return series(
        "pm_" + token_id,
        "Outcome token " + token_id,
        "Polymarket",
        {stamp(i["timestamp"]): number(i["price"]) * 100 for i in points},
        "%",
        1,
    )


@action("kalshi.list_series")
def kal_series(category="Economics"):
    return get(K + "series", {"category": category})["series"]


@action("kalshi.list_markets")
def markets(series_ticker=None, limit=20, cursor=None):
    return get(
        K + "markets",
        {
            "status": "open",
            "mve_filter": "exclude",
            "series_ticker": series_ticker,
            "limit": bound(limit, 1000),
            "cursor": cursor,
        },
    )


@action("kalshi.list_all_markets")
def pages(series_ticker=None, max_pages=2):
    data = []
    cursor = None
    for _ in range(bound(max_pages, 8)):
        page = markets(series_ticker, 250, cursor)
        data.extend(page["markets"])
        cursor = page.get("cursor")
        if not cursor:
            break
    return {"markets": data, "cursor": cursor}


@action("kalshi.get_event")
def k_event(event_ticker):
    return get(K + "events/" + token(event_ticker), {"with_nested_markets": "true"})


@action("kalshi.get_market")
def market(ticker):
    return get(K + "markets/" + token(ticker))["market"]


@action("kalshi.get_order_book")
def kbook(ticker):
    return get(K + "markets/" + token(ticker) + "/orderbook")["orderbook_fp"]


@action("kalshi.get_candlesticks")
def candles(ticker, series_ticker, start_ts, end_ts, period_interval=60):
    return get(
        K
        + "series/"
        + token(series_ticker)
        + "/markets/"
        + token(ticker)
        + "/candlesticks",
        {
            "start_ts": int(start_ts),
            "end_ts": int(end_ts),
            "period_interval": int(period_interval),
        },
    )["candlesticks"]


@action("kalshi.kalshi_signal")
def kal_card(ticker):
    m = market(ticker)
    return card(
        "kalshi_" + ticker,
        m["title"] + " YES ask",
        "Kalshi",
        number(m["yes_ask_dollars"]) * 100,
        "¢",
    )


@action("forecast_crowd.search_manifold")
def manifold(query="recession", limit=10):
    return get(
        "https://api.manifold.markets/v0/search-markets",
        {"term": query, "limit": bound(limit), "filter": "open"},
    )


@action("forecast_crowd.search_metaculus")
def metaculus(query="recession", limit=5):
    return get(
        "https://www.metaculus.com/api/posts/", {"search": query, "limit": bound(limit)}
    )["results"]


@action("forecast_crowd.search")
def crowd(query="recession", limit=5):
    return {"manifold": manifold(query, limit), "metaculus": metaculus(query, limit)}


@action("forecast_crowd.crowd_forecast_signal")
def crowd_card(query="recession"):
    item = next(
        x
        for x in manifold(query)
        if x.get("outcomeType") == "BINARY" and x.get("probability") is not None
    )
    return card(
        "manifold_" + item["id"],
        item["question"],
        "Manifold (play money)",
        item["probability"] * 100,
        "%",
    )


def compact(ident, title, p, volume, unit, closes, rules, price_type):
    return {
        "id": ident,
        "title": title,
        "probability_pct": None if p is None else round(number(p) * 100, 5),
        "volume": None if volume is None else number(volume),
        "volume_unit": unit,
        "closes": closes,
        "rules": rules,
        "price_type": price_type,
    }


def poly_results(query, n):
    for e in find(query, n):
        for m in e["markets"]:
            if m.get("closed") or not m.get("outcomePrices"):
                continue
            outcomes = json.loads(m["outcomes"])
            if "Yes" in outcomes:
                yield compact(
                    m["id"],
                    m["question"],
                    json.loads(m["outcomePrices"])[outcomes.index("Yes")],
                    m.get("volume"),
                    "USD",
                    m.get("endDate"),
                    m.get("description"),
                    "YES outcome",
                )


def kal_results(query, n):
    terms = set(re.findall("[a-z0-9]+", query.lower())) - {
        "us",
        "the",
        "a",
        "in",
        "will",
        "be",
    }
    series = get(K + "series", limit=50_000_000)["series"]
    matches = [
        x
        for x in series
        if terms and terms.issubset(set(re.findall("[a-z0-9]+", x["title"].lower())))
    ]
    for s in sorted(matches, key=lambda x: len(x["title"]))[:6]:
        for m in markets(s["ticker"], n)["markets"]:
            bid, ask = m.get("yes_bid_dollars"), m.get("yes_ask_dollars")
            mid = (
                (number(bid) + number(ask)) / 2
                if bid and ask and number(bid) > 0 and number(ask) < 1
                else None
            )
            yield compact(
                m["ticker"],
                m["title"],
                mid,
                m.get("volume_fp"),
                "contracts",
                m["close_time"],
                m.get("rules_primary"),
                "YES midpoint",
            )


def manifold_results(query, n):
    for m in manifold(query, n):
        if m.get("outcomeType") == "BINARY":
            yield compact(
                m["id"],
                m["question"],
                m.get("probability"),
                m.get("volume"),
                "play money",
                stamp(m["closeTime"] / 1000) if m.get("closeTime") else None,
                m.get("url"),
                "play money",
            )


def search(folder, query, limit=5):
    from data_core import enabled

    allow = enabled(folder)
    from itertools import islice

    limit = bound(limit, 20)
    result = {"markets": {}, "unavailable": {}, "skipped": []}
    for name, fn in (
        ("polymarket", poly_results),
        ("kalshi", kal_results),
        ("manifold", manifold_results),
    ):
        key = "forecast_crowd" if name == "manifold" else name
        if key not in allow:
            result["skipped"].append(key)
            continue
        try:
            result["markets"][name] = list(islice(fn(query, limit), limit))
        except (OSError, ValueError, TypeError, KeyError, IndexError) as exc:
            result["unavailable"][name] = str(exc)
    result["summary_line"] = (
        "Compare deadlines and resolution rules. These questions can differ. Manifold uses play money."
    )
    return result


@action("web.search")
def web(query="Federal Reserve", limit=5):
    text = read(
        "https://html.duckduckgo.com/html/",
        {"q": query},
        headers={"User-Agent": CLIENT},
    ).decode("utf-8")
    hits = []
    for url, title in re.findall(
        r'class="result__a"[^>]+href="([^"]+)"[^>]*>(.*?)</a>', text, re.DOTALL
    ):
        target = parse_qs(urlsplit(html.unescape(url)).query).get("uddg", [url])[0]
        if target.startswith("https://"):
            hits.append(
                {"url": target, "title": html.unescape(re.sub("<[^>]+>", "", title))}
            )
    return hits[: bound(limit)]


@action("web.fetch_page")
def fetch(url="https://www.federalreserve.gov/"):
    parsed = urlsplit(url)
    if (
        parsed.netloc
        not in {
            "www.federalreserve.gov",
            "www.sec.gov",
            "home.treasury.gov",
            "www.bls.gov",
            "www.bis.org",
        }
        or parsed.scheme != "https"
    ):
        raise ValueError("Use an approved public research site")
    body = read(url, limit=2000000).decode("utf-8", errors="replace")
    text = re.sub(
        r"<(script|style)\b.*?</\1>", "", body, flags=re.IGNORECASE | re.DOTALL
    )
    return " ".join(html.unescape(re.sub("<[^>]+>", " ", text)).split())[:20000]
