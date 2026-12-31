"""Independent reference for quant risk tools and the default backtest on complete CSV data.

Run with NumPy 2.x and SciPy. Without --inputs this generates two synthetic
fixtures. For historical replay supply a directory of 5m-*.csv and 1h-*.csv
(ts,price) and *_bbo_1s.csv (ts,price,bid,ask,bid_size,ask_size).
Use --results to check saved backtest JSON only, without running Rust.
"""

import argparse
import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from scipy.stats import spearmanr, t


def features(p, book):
    # Discrete complex convolution, independent of the Rust real/imaginary loops.
    r = np.r_[0.0, np.log(p[1:] / p[:-1])]
    v = np.convolve(r, np.ones(5) / 5, "full")[: len(p)]
    momentum = np.column_stack((v, np.r_[0.0, np.diff(v)]))
    waves = []
    for period in [4, 8, 16] if book.size else [4, 8, 16, 32]:
        width = 3.5 * period / (2 * np.pi)
        tau = np.arange(np.ceil(2.5 * width))
        env = np.exp(-0.5 * (tau / width) ** 2)
        osc = np.exp(-2j * np.pi * tau / period)
        kernel = env * (osc - np.average(osc, weights=env))
        z = np.convolve(r, kernel / np.linalg.norm(kernel))[: len(p)]
        waves.extend([abs(z) ** 2, z.real])
    start = len(kernel)
    wave = np.column_stack([momentum, *waves])
    designs = [momentum, wave]
    if book.size:
        b, a, q, s = book.T

        def change(px, sz):
            return np.where(
                np.diff(px) > 0,
                sz[1:],
                np.where(np.diff(px) < 0, -sz[:-1], np.diff(sz)),
            )

        ofi = change(b, q) - change(-a, s)
        joint = np.column_stack(
            [
                np.r_[np.zeros(5), np.convolve(ofi, np.ones(5), "valid")],
                (q - s) / (q + s),
            ]
        )
        designs.extend(
            [joint, np.column_stack([wave, joint]), joint[:, 0:1], joint[:, 1:2]]
        )
    return start, [x[start:] for x in designs]


def forecast(x, p, h, k, cost):
    # Prefix sufficient statistics and batched linear solves.
    x = x[:-h]
    n = len(x)
    i = np.arange(1, n + 1)[:, None]
    mu = x.cumsum(axis=0) / i
    variance = ((x * x).cumsum(axis=0) - i * mu**2) / np.maximum(i - 1, 1)
    sd = np.sqrt(np.maximum(variance, 0))
    scaled = np.divide(x - mu, sd, out=np.zeros_like(x), where=sd > 0)
    z = np.column_stack([np.ones(n), scaled.clip(-5, 5)])
    y = np.log(p[h:] / p[:-h])
    train = slice(k - 1, n - h)
    xtx = np.cumsum(np.einsum("ij,ik->ijk", z, z), axis=0)[train] + 2 * np.eye(
        z.shape[1]
    )
    xty = np.cumsum(z * y[:, None], axis=0)[train]
    test = z[h + k - 1 :]
    sol = np.linalg.solve(xtx, np.stack((xty, test), axis=-1))
    w = sol[:, :, 0]
    est = np.sum(test * w, axis=1)
    df = np.arange(k, n - h + 1)
    sse = np.cumsum(y * y)[train] - np.sum(w * xty, axis=1)
    scale = np.sqrt(sse / df * (1 + np.sum(test * sol[:, :, 1], axis=1)))
    prob = t.cdf(est / scale, df)
    actual = y[h + k - 1 :]
    side = (prob >= 0.52) * 1.0 - (prob <= 0.48) * 1.0
    return (
        side * np.expm1(actual) * 1e4 - cost * abs(side),
        (prob - (actual > 0)) ** 2,
        spearmanr(est, actual).statistic,
        side,
    )


def execution(data, side, h, cost):
    # Rebuild the marked equity curve from non-overlapping entry times.
    first = len(data) - h - len(side) + 1
    eligible = first
    marks = [1.0]
    count = 0
    for j in np.flatnonzero(side):
        entry = first + j
        if entry < eligible or entry + h >= len(data):
            continue
        eligible = entry + h
        count += 1
        buy, sell = (3, 2) if data.shape[1] == 6 else (1, 1)
        src, dst = (buy, sell) if side[j] > 0 else (sell, buy)
        returns = side[j] * (data[entry : eligible + 1, dst] / data[entry, src] - 1)
        marks.extend(marks[-1] * (1 + returns - cost / 10000))
    drawdown = 1.0 - np.asarray(marks) / np.maximum.accumulate(marks)
    return count, (marks[-1] - 1) * 10000, drawdown.max() * 10000


def check_risk(binary, path, data, step, window=None):
    flags = ["--file", str(path), "--step-sec", str(step)]
    if window is not None:
        data = data[-(window + 1) :]
        flags.extend(["--window", str(window)])
    ts, p = data[:, :2].T

    def run(tool):
        result = json.loads(subprocess.check_output([binary, "quant", tool, *flags]))
        assert result["window_start_ts"] == ts[0] and result["window_end_ts"] == ts[-1]
        assert result["window_bars"] == len(p) - 1
        return result

    def compare(actual, expected):
        if expected is None:
            assert actual is None
        else:
            np.testing.assert_allclose(actual, expected, atol=6e-7, rtol=0)

    vol = run("volatility")
    returns = np.log(p[1:] / p[:-1]) * 10000
    gaps = np.diff(ts) != step
    compare(vol["realised_volatility_bps"], np.linalg.norm(returns))
    for group, mask in [("gap", gaps), ("regular", ~gaps)]:
        assert vol[group + "_returns"] == mask.sum()
        compare(vol[group + "_volatility_bps"], np.linalg.norm(returns[mask]) if mask.any() else None)
    total = (returns**2).sum()
    compare(vol["gap_share_of_variance"], (returns[gaps] ** 2).sum() / total if total else None)

    dd = run("drawdown")
    highs = np.maximum.accumulate(p)
    losses = (1 - p / highs) * 10000
    compare(dd["current_drawdown_bps"], losses[-1])
    compare(dd["max_drawdown_bps"], losses.max())
    high = np.flatnonzero(p == highs[-1])[-1]
    assert dd["current_peak_ts"] == ts[high] and dd["bars_since_peak"] == len(p) - 1 - high
    episode = dd["max_drawdown_episode"]
    if losses.max() == 0:
        assert episode is None
        return
    trough = losses.argmax()
    peak = np.flatnonzero(p[:trough] == highs[trough])[-1]
    recovery = ts[trough:][p[trough:] >= p[peak]]
    assert episode["peak_ts"] == ts[peak] and episode["trough_ts"] == ts[trough]
    assert episode["recovery_ts"] == (recovery[0] if recovery.size else None)


def check(path, args):
    data = np.loadtxt(path, delimiter=",", skiprows=1)
    quotes = path.stem.endswith("_bbo_1s")
    hourly = path.stem.startswith("1h-")
    step = 1 if quotes else (3600 if hourly else 300)
    cost = 1 if quotes else 2
    horizons = [1, 3, 5, 10] if quotes else [1, 3, 6, 24 if hourly else 12]
    if args.results:
        result = json.loads((args.results / (path.stem + ".json")).read_text())
    else:
        for window in (None, 12):
            check_risk(args.binary, path, data, step, window)
        print(path.name, "volatility and drawdown passed (full series and last 12 returns)")
        result = json.loads(
            subprocess.check_output(
                [
                    args.binary,
                    "quant",
                    "backtest",
                    "--file",
                    str(path),
                    "--cost-bps",
                    str(cost),
                    "--periods",
                    "4,8,16" if quotes else "4,8,16,32",
                    "--step-sec",
                    str(step),
                    "--horizons",
                    ",".join(map(str, horizons)),
                ]
            )
        )
    ts, p = data[:, :2].T
    start, designs = features(p, data[:, 2:])
    k = max(x.shape[1] for x in designs) + 5
    for h, row in zip(horizons, result["horizons"], strict=True):
        assert row["horizon_bars"] == h and row["models"]
        values = []
        for key, x in zip(sorted(row["models"]), designs, strict=True):
            net, loss, ic, side = forecast(x, p[start:], h, k, cost)
            m = row["models"][key]
            assert len(net) == m["n_oos"]
            np.testing.assert_allclose(
                [net.mean(), loss.mean(), ic],
                [m["net_mean_bps"], m["brier_score"], m["ic_spearman"]],
                atol=6e-7,
                rtol=0,
                err_msg=f"{path} {h} {key}",
            )
            sim = row["execution"][key]
            np.testing.assert_allclose(
                execution(data, side, h, cost),
                [sim["trades"], sim["total_return_bps"], sim["max_drawdown_bps"]],
                atol=6e-7,
                rtol=0,
            )
            values.append(net)
        regular = (
            np.convolve((np.diff(ts) != step).astype(int), np.ones(h), "valid")[
                -len(net) :
            ]
            == 0
        )
        for kind, mask in [("regular", regular), ("gaps", ~regular)]:
            if not mask.any():
                assert row[kind] is None
                continue
            segment = row[kind]
            assert segment["n_oos"] == mask.sum()
            np.testing.assert_allclose(
                (values[1] - values[0])[mask].mean(),
                segment["ablation_wave_vs_momentum"]["net_bps_delta"],
                rtol=0,
                atol=6e-7,
            )
    print(path.name, len(designs) * len(horizons), "model checks passed")


def fixtures(folder):
    i = np.arange(240)
    mid = 100 + np.sin(i / 3) + np.cos(i / 7)
    np.savetxt(
        folder / "5m-example.csv",
        np.c_[1700000000 + 300 * i + (i // 80) * 60000, mid],
        delimiter=",",
        header="ts,price",
        comments="",
        fmt=["%d", "%.12f"],
    )
    np.savetxt(
        folder / "example_bbo_1s.csv",
        np.c_[1700000000 + i, mid, mid - 0.01, mid + 0.01, 1 + i % 11, 1 + i % 7],
        delimiter=",",
        header="ts,price,bid,ask,bid_size,ask_size",
        comments="",
        fmt=["%d", "%.12f", "%.12f", "%.12f", "%d", "%d"],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="target/release/edgeforager")
    parser.add_argument("--inputs", type=Path)
    parser.add_argument("--results", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        if args.inputs is None:
            args.inputs = Path(tmp)
            fixtures(args.inputs)
        files = sorted(args.inputs.glob("*.csv"))
        if not files:
            parser.error("No CSV inputs found")
        for path in files:
            check(path, args)
