"""Transport, input validation and dated observations for the public data commands."""

import csv
import io
import json
import math
import re
import time
from datetime import date, datetime, timedelta, timezone
from http.client import HTTPException
from inspect import signature
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlencode, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

ACTIONS = {}
UTC = timezone.utc  # noqa: UP017 - support Python 3.10
CLIENT = "Mozilla/5.0 (compatible; EdgeForager/0.3; https://github.com/weijianzhg/edgeforager)"
BROWSER = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/132.0.0.0 Safari/537.36"


def action(name):
    def register(fn):
        if name in ACTIONS:
            raise RuntimeError(name)
        ACTIONS[name] = fn
        return fn

    return register


def call(provider, action, params):
    fn = ACTIONS.get(provider + "." + action)
    if fn is None or not isinstance(params, dict):
        raise ValueError("Unknown action or invalid parameters. See sources providers.")
    signature(fn).bind(**params)
    for key, value in params.items():
        if isinstance(value, str) and len(value) > 512:
            raise ValueError("Parameter too long")
        if isinstance(signature(fn).parameters[key].default, tuple) and not isinstance(
            value, list
        ):
            raise TypeError("Expected a list of identifiers")
        if isinstance(value, (dict, list)) and (
            not isinstance(value, list)
            or len(value) > 20
            or any(not isinstance(x, str) or len(x) > 80 for x in value)
        ):
            raise ValueError("Use a list of up to 20 identifiers")
    result = fn(**params)
    if result is None or result == [] or result == {}:
        raise ValueError("No observations returned")
    return result


def token(s):
    if not re.fullmatch(r"[A-Za-z0-9^][A-Za-z0-9_.=^:-]{0,90}", str(s)):
        raise ValueError("Invalid symbol or identifier")
    return quote(str(s), safe="")


def bound(n, maximum=100):
    if not 1 <= int(n) <= maximum:
        raise ValueError(f"Expected 1 to {maximum}")
    return int(n)


class SameHost(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if urlsplit(newurl)[:2] != urlsplit(req.full_url)[:2]:
            raise ValueError("Redirect outside provider blocked")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def read(url, query=None, *, body=None, headers=None, limit=24_000_000, prefix=False):
    if not url.startswith("https://"):
        raise ValueError("HTTPS required")
    if query:
        url += "?" + urlencode({k: v for k, v in query.items() if v is not None})
    h = {
        "User-Agent": "EdgeForager/0.3 (https://github.com/weijianzhg/edgeforager)",
        "Accept": "*/*",
        **(headers or {}),
    }
    if body is not None:
        h["Content-Type"] = "application/json"
    r = Request(
        url, headers=h, data=None if body is None else json.dumps(body).encode()
    )
    for attempt in range(2):
        try:
            with build_opener(SameHost).open(r, timeout=14) as stream:
                data = stream.read(limit if prefix else limit + 1)
            break
        except HTTPError:
            raise
        except (HTTPException, URLError, TimeoutError, ConnectionError):
            if attempt or body is not None:
                raise
            time.sleep(0.5)
    if len(data) > limit:
        raise ValueError("Provider response too large")
    return data


def get(*args, **kwargs):
    return json.loads(read(*args, **kwargs))


def rows(*args, delimiter=",", **kwargs):
    text = read(*args, **kwargs).decode("utf-8-sig")
    return list(csv.DictReader(io.StringIO(text), delimiter=delimiter))


def now():
    return datetime.now(UTC).isoformat(timespec="seconds")


def stamp(seconds):
    return datetime.fromtimestamp(float(seconds), UTC).isoformat(timespec="seconds")


def today():
    return datetime.now(UTC).date()


def business_days(count=6):
    day = today()
    for i in range(count + 4):
        d = day - timedelta(days=i)
        if d.weekday() < 5:
            yield d


def number(value):
    v = float(str(value).replace(",", ""))
    if not math.isfinite(v):
        raise ValueError("Missing or nonfinite value")
    return v


def card(key, title, source, value, unit, as_of=None, ttl=5, history=None):
    value = number(value)
    when = as_of or now()
    day = date.fromisoformat(when[:10])
    c = {
        "id": key,
        "source": source,
        "title": title,
        "latest": value,
        "unit": unit,
        "as_of": when,
        "stale": (today() - day).days > ttl,
        "date_kind": "observed" if as_of else "retrieved",
        "summary_line": f"{title} · {value:,.6g} {unit} · {source} · {when}"
        + ("" if as_of else " (retrieved)"),
    }
    if history:
        for days in [7, 30]:
            cutoff = (day - timedelta(days=days)).isoformat()
            earlier = [d for d in history if d[:10] <= cutoff]
            if earlier:
                base = max(earlier)
                c[f"delta_{days}d"] = value - number(history[base])
                c[f"baseline_{days}d"] = base
    return c


def series(key, title, source, points, unit, ttl=5):
    last = max(points)
    return card(key, title, source, points[last], unit, last, ttl, points)


GROUPS = json.loads(
    Path(__file__).with_name("providers.json").read_text(encoding="utf-8")
)
PROVIDERS = {key: title for group in GROUPS.values() for key, title in group.items()}


def enabled(folder):
    try:
        chosen = json.loads((folder / "providers.json").read_bytes())
    except FileNotFoundError:
        return set(PROVIDERS)
    if not isinstance(chosen, list) or any(
        not isinstance(x, str) or x not in PROVIDERS for x in chosen
    ):
        raise ValueError("Invalid provider settings. Check your dashboard.")
    return set(chosen)
