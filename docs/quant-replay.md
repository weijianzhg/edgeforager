# Quant replay on 30 December 2026

The benchmark compares models on the same training and scoring dates. Its small set of markets and single two-minute quote capture make it exploratory.

## Run the public checks

The Rust CLI requires no new dependencies. The optional cross-check generates deterministic prices and quotes with gaps in the price series. It compares Rust against NumPy and SciPy for 32 model and horizon combinations. Run these commands at repository root using a separate Python environment.

~~~sh
cargo test --locked --bin edgeforager quant::
cargo build --locked --release --bin edgeforager
python3 -m pip install numpy==2.5.5 scipy==1.18.1
python3 scripts/check_quant.py
~~~

The Python implementation independently checks net basis points, Brier scores, Spearman correlations, paired net differences by elapsed time, trade counts, compounded returns and marked drawdowns. Rust unit tests cover the paired bootstrap and small samples. Neither check establishes statistical coverage or future profitability.

## Check price risk

Run these commands with a CSV of Unix seconds and positive prices (columns `ts,price`). Both tools also accept `--instrument` with an optional `--backfill-interval` for warehouse data.

~~~sh
target/release/edgeforager quant volatility --file inputs/5m-NVDA.csv --step-sec 300 --window 12
target/release/edgeforager quant drawdown --file inputs/5m-NVDA.csv
~~~

Both tools use the loaded series through the inclusive `--before` cutoff. A window of 12 uses the last 13 observations. Omitting the window uses the full loaded series. The window timestamps describe the calculation, while `series` describes all loaded data.

- **Volatility** gives the square root of summed squared log returns in basis points over the window, without annualisation. Intervals that differ from the expected spacing include closures, missing observations and short bars. The total includes those returns. The gap share measures their fraction of squared returns. Set `--step-sec` explicitly when the first interval may be atypical.
- **Drawdown** measures positive losses from the running price peak inside the window. For example, a fall from 100 to 95 is 500 bps. Recovery means the first observed price back at or above the peak. A null recovery means the sample ended before recovery was observed. The calculation uses observed prices and can miss intrabar lows. The backtest separately reports strategy drawdown after costs.

When invoked with a binary, the Python checker also verifies both tools against NumPy on the full series and the last 12 returns. Saved backtest JSON files alone do not contain the price risk results.

## Historical inputs

The table below uses the saved Yahoo backfills of 30 November to 30 December 2026 at five minutes and 30 December 2025 to 30 December 2026 at one hour. The quote files contain Binance best bids and offers sampled once per second on 30 December 2026 from 17:12:12 through 17:14:11 UTC. The three captures cover the same interval. Sampling omits events between snapshots. Backfills rely on vendor timestamps and cannot establish what a live feed would have shown at each forecast.

Raw market data are excluded from the repository. A fresh download will cover a different window. For the exact replay, use matching CSV inputs from the manifest below. Use columns ts,price for bars and ts,price,bid,ask,bid_size,ask_size for quotes, with integer Unix seconds in strictly increasing order. Use the midpoint for quote prices. The independent checker assumes complete quotes, five-bar momentum, the default prior and the default probability threshold.

~~~sh
python3 scripts/check_quant.py --inputs inputs
BIN=target/release/edgeforager
$BIN quant backtest --file inputs/5m-NVDA.csv --step-sec 300 --periods 4,8,16,32 --horizons 1,3,6,12 --cost-bps 2
$BIN quant backtest --file inputs/1h-AAPL.csv --step-sec 3600 --periods 4,8,16,32 --horizons 1,3,6,24 --cost-bps 2
$BIN quant backtest --file inputs/ethusdt_bbo_1s.csv --step-sec 1 --periods 4,8,16 --horizons 1,3,5,10 --cost-bps 1
~~~

To read the equivalent warehouse sample, replace the file selection with `--instrument NVDA --backfill-interval 5m` and put `--db PATH` between `quant` and `backtest`. Mixed sources require explicit selection. The default limit is 50,000 rows. Inspect the warnings and observation count before comparing runs.

## Reading the scores

- A uses velocity and acceleration. B adds real Morlet coefficients and energy to A. C uses five-step OFI and current relative depth. D combines B and C. E and F use only OFI and depth respectively.
- Training uses resolved log returns and expanding standardisation. The predictive distribution is Student t under a Gaussian ridge model with an unknown variance and a scale prior. Overlapping returns need not obey the model's independence assumption. Brier loss scores up against non-up, including flat observations in non-up.
- Forecast net is a signed simple return less a round-trip charge per active signal, averaged over all forecasts including abstentions. Forecasts overlap. Positive paired changes favour the model with extra features. Pointwise 95% intervals use 1,000 circular bootstrap draws of matched differences. Block length is the larger of the horizon and the rounded-up cube root of the cohort size. Fewer than five blocks yields no interval. The intervals do not adjust for searching across markets and horizons.
- Regular forecasts have exactly the requested spacing on every step to the target. Gaps include closures, missing observations and partial intervals. The split is retrospective. Both types contribute to training. A dash means no observations.
- The separate execution replay enters on the next observation and holds for the specified number of bars, including across gaps. It allocates current equity to one position at a time and marks to liquidation. Quote buys cross the ask and sells cross the bid, with the stated fee charged in addition. Bar closes proxy executable prices. This simulation assumes sufficient liquidity and omits market impact, financing and passive fills.

## Bar results

All values are basis points. B minus A compares matched forecasts. The last column is the compounded return of the separate B execution replay across the entire sample.

| Sample | Bars ahead | Forecasts | A net | B net | B regular | B gaps | B minus A | B execution |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1h-AAPL | 1 | 1691 | -0.41 | -2.23 | -1.41 | -7.02 | -1.82 | -3081.42 |
| 1h-AAPL | 3 | 1687 | -4.47 | -4.23 | -3.64 | -5.00 | +0.24 | -985.96 |
| 1h-AAPL | 6 | 1681 | -4.88 | -6.04 | -4.14 | -6.35 | -1.15 | -1520.94 |
| 1h-AAPL | 24 | 1645 | +11.33 | +8.58 | — | +8.58 | -2.75 | +1158.37 |
| 1h-BTC-USD | 1 | 8667 | -0.46 | -0.71 | -0.71 | +0.00 | -0.25 | -5069.31 |
| 1h-BTC-USD | 3 | 8663 | -1.20 | -0.43 | -0.43 | +0.03 | +0.77 | -1358.91 |
| 1h-BTC-USD | 6 | 8657 | -0.84 | -1.21 | -1.27 | +24.47 | -0.37 | -2998.94 |
| 1h-BTC-USD | 24 | 8621 | +1.85 | -3.73 | -4.04 | +33.22 | -5.58 | -2057.83 |
| 1h-CL=F | 1 | 5664 | +0.09 | -0.57 | -0.51 | -2.00 | -0.67 | -2200.81 |
| 1h-CL=F | 3 | 5660 | +0.42 | -1.29 | -1.81 | +2.10 | -1.71 | -2920.31 |
| 1h-CL=F | 6 | 5654 | +2.80 | -1.18 | -2.87 | +3.55 | -3.98 | -4635.44 |
| 1h-CL=F | 24 | 5618 | +9.90 | +9.20 | +54.76 | +8.04 | -0.70 | -3167.48 |
| 1h-NVDA | 1 | 1691 | -4.42 | -4.54 | -1.38 | -23.01 | -0.12 | -5882.60 |
| 1h-NVDA | 3 | 1687 | -13.64 | -13.87 | +1.91 | -34.46 | -0.23 | -6042.06 |
| 1h-NVDA | 6 | 1681 | -24.48 | -19.94 | +0.46 | -23.30 | +4.54 | -4729.98 |
| 1h-NVDA | 24 | 1645 | -60.06 | -17.14 | — | -17.14 | +42.92 | -4698.84 |
| 1h-QQQ | 1 | 1691 | -1.44 | -1.61 | -0.15 | -10.13 | -0.16 | -4049.89 |
| 1h-QQQ | 3 | 1687 | -4.72 | -3.04 | +1.15 | -8.51 | +1.68 | -4113.60 |
| 1h-QQQ | 6 | 1681 | -8.87 | -7.04 | +2.48 | -8.61 | +1.84 | -2727.87 |
| 1h-QQQ | 24 | 1645 | -16.00 | -29.52 | — | -29.52 | -13.52 | -2356.99 |
| 1h-SPY | 1 | 1691 | -1.20 | -2.20 | -1.62 | -5.56 | -1.00 | -3173.30 |
| 1h-SPY | 3 | 1687 | -4.38 | -1.90 | -2.11 | -1.62 | +2.48 | -1197.36 |
| 1h-SPY | 6 | 1681 | -6.09 | -1.73 | -2.84 | -1.55 | +4.36 | -663.62 |
| 1h-SPY | 24 | 1645 | -6.14 | -20.87 | — | -20.87 | -14.74 | -1731.79 |
| 1h-TSLA | 1 | 1691 | -2.29 | -1.04 | -0.02 | -6.99 | +1.26 | -103.95 |
| 1h-TSLA | 3 | 1687 | -8.29 | -3.48 | -0.06 | -7.94 | +4.80 | -4201.98 |
| 1h-TSLA | 6 | 1681 | -21.41 | -11.99 | +2.33 | -14.35 | +9.42 | -4748.84 |
| 1h-TSLA | 24 | 1645 | -29.25 | -38.56 | — | -38.56 | -9.31 | -3408.17 |
| 5m-AAPL | 1 | 1542 | -0.68 | -1.31 | -1.13 | -14.76 | -0.63 | -2111.24 |
| 5m-AAPL | 3 | 1538 | -1.23 | -1.57 | -1.38 | -6.38 | -0.34 | -764.48 |
| 5m-AAPL | 6 | 1532 | -2.39 | -1.71 | -2.54 | +7.99 | +0.68 | -671.70 |
| 5m-AAPL | 12 | 1520 | -5.65 | -2.99 | -2.65 | -4.83 | +2.66 | -555.07 |
| 5m-BTC-USD | 1 | 8579 | -0.46 | -0.67 | -0.67 | — | -0.21 | -4805.95 |
| 5m-BTC-USD | 3 | 8575 | -0.57 | -0.53 | -0.53 | — | +0.04 | -3870.60 |
| 5m-BTC-USD | 6 | 8569 | -0.82 | -1.20 | -1.20 | — | -0.38 | -1805.55 |
| 5m-BTC-USD | 12 | 8557 | +0.01 | -0.98 | -0.98 | — | -0.99 | -1526.68 |
| 5m-CL=F | 1 | 5556 | -0.39 | -0.82 | -0.81 | -3.25 | -0.43 | -3817.43 |
| 5m-CL=F | 3 | 5552 | -0.38 | -1.24 | -1.23 | -1.97 | -0.86 | -3028.18 |
| 5m-CL=F | 6 | 5546 | -0.64 | -1.73 | -1.67 | -4.33 | -1.09 | -2147.37 |
| 5m-CL=F | 12 | 5534 | -1.28 | -1.93 | -1.86 | -3.48 | -0.65 | -918.59 |
| 5m-NVDA | 1 | 1542 | -0.93 | -0.36 | -0.76 | +30.08 | +0.56 | -3201.81 |
| 5m-NVDA | 3 | 1538 | -0.69 | -1.27 | +0.09 | -34.61 | -0.58 | -2298.47 |
| 5m-NVDA | 6 | 1532 | -2.77 | -2.01 | -0.84 | -15.78 | +0.75 | -175.44 |
| 5m-NVDA | 12 | 1520 | +0.04 | +7.43 | -0.48 | +49.60 | +7.39 | +718.64 |
| 5m-QQQ | 1 | 1542 | -0.66 | -1.36 | -1.58 | +15.60 | -0.70 | -1886.32 |
| 5m-QQQ | 3 | 1538 | -2.27 | -2.00 | -1.75 | -8.16 | +0.27 | -1200.45 |
| 5m-QQQ | 6 | 1532 | -3.70 | -2.77 | -1.11 | -22.24 | +0.93 | -386.01 |
| 5m-QQQ | 12 | 1520 | -5.88 | -5.97 | -1.08 | -32.08 | -0.09 | -908.46 |
| 5m-SPY | 1 | 1540 | -0.73 | -1.35 | -1.31 | -4.37 | -0.62 | -1730.73 |
| 5m-SPY | 3 | 1536 | -1.35 | -1.41 | -0.97 | -12.13 | -0.06 | -610.60 |
| 5m-SPY | 6 | 1530 | -1.77 | -1.48 | -0.67 | -10.84 | +0.29 | -528.31 |
| 5m-SPY | 12 | 1518 | -2.21 | -2.56 | -1.42 | -8.60 | -0.35 | -200.65 |
| 5m-TSLA | 1 | 1542 | -0.85 | -1.58 | -0.89 | -53.50 | -0.73 | -1946.30 |
| 5m-TSLA | 3 | 1538 | -2.27 | +1.82 | +0.91 | +24.37 | +4.10 | +2044.93 |
| 5m-TSLA | 6 | 1532 | +0.26 | +1.48 | +2.28 | -7.93 | +1.22 | +774.83 |
| 5m-TSLA | 12 | 1520 | -3.21 | -2.89 | +2.12 | -29.61 | +0.32 | -1263.72 |

## Quote results

IC is the Spearman rank correlation between predicted and observed log returns. C net is per forecast. C execution is the total simulated return after spreads and the one-basis-point fee.

| Pair | Seconds | Forecasts | OFI IC | Depth IC | Joint IC | C net (bps) | C execution (bps) |
|---|---:|---:|---:|---:|---:|---:|---:|
| BTCUSDT | 1 | 81 | +0.233 | +0.278 | +0.304 | -0.831 | -63.08 |
| BTCUSDT | 3 | 77 | -0.045 | +0.416 | +0.402 | -0.610 | -20.47 |
| BTCUSDT | 5 | 73 | +0.009 | +0.394 | +0.326 | -0.807 | -8.10 |
| BTCUSDT | 10 | 63 | +0.417 | +0.602 | +0.619 | -0.693 | -7.67 |
| ETHUSDT | 1 | 81 | +0.183 | +0.454 | +0.373 | -0.815 | -79.28 |
| ETHUSDT | 3 | 77 | -0.183 | +0.164 | +0.107 | -0.717 | -27.39 |
| ETHUSDT | 5 | 73 | -0.237 | +0.063 | -0.152 | -1.061 | -21.82 |
| ETHUSDT | 10 | 63 | +0.269 | +0.476 | +0.280 | -0.991 | -3.31 |
| SOLUSDT | 1 | 81 | +0.013 | +0.004 | +0.025 | -0.765 | -178.79 |
| SOLUSDT | 3 | 77 | -0.226 | -0.188 | -0.271 | -1.146 | -65.53 |
| SOLUSDT | 5 | 73 | -0.161 | -0.227 | -0.193 | -1.439 | -44.87 |
| SOLUSDT | 10 | 63 | -0.125 | -0.023 | -0.149 | -1.989 | -20.44 |

## SHA-256 input manifest

~~~text
ef6d03afbd046c19cc053099b6ad564a527ff419afce31d9390e8c2785592732  inputs/1h-AAPL.csv
46a2084bdeccb1e809347f9fa3726eb43955b149acc608aae50b0ee5291c97c0  inputs/1h-BTC-USD.csv
1d5a322eb552dbdf8922c9f2232e2aa2c5049b1d2eae701feba59c7e3cf3d7a9  inputs/1h-CL=F.csv
2d5a1ec3c90fd8f2a77ac096af784ddedf4ea852336971295f98fff179013bd7  inputs/1h-NVDA.csv
0d8ab78bb2c35ebef2d55f49ee5b06ed6588afeb8ad59652b9d71ccd4391865b  inputs/1h-QQQ.csv
eea658b03944ce07a06549cf89bd22734c512feac7b8605d1b028926ccff0200  inputs/1h-SPY.csv
b1c796573040012634c5d9503369efa731742cd83668c8e7193fa9ca7e5cbc3e  inputs/1h-TSLA.csv
11f33fcd19dc898394c96869ea2930a3e54ff890f62e17e7b4ea8713d1a91278  inputs/5m-AAPL.csv
2a4cbf646f90a1993f1686d22bf3142b16892c46792bb4ce31e0069240582d25  inputs/5m-BTC-USD.csv
b9be35638b3af77197f5d5b98b937f458e76b1bdb98965cd130e1f9e0b94732a  inputs/5m-CL=F.csv
8b4385e8520312a00e9212c3472465215dbac3604e166a0fcf4dbd8519ca114b  inputs/5m-NVDA.csv
b464ab6667b951374e93a31cfb15d763b4e79047489190d925dfa5c6af83702c  inputs/5m-QQQ.csv
890aeec2a2204c97438a50e2156ffaf24ce062f36ad57092343800a615418164  inputs/5m-SPY.csv
de7a7e14405617521f8a91f5b8911fcf2289fc712101e52c2dc9b9589ae699ba  inputs/5m-TSLA.csv
81fb38e2ecb5e3a506d86d61e1d72d2f1c0790140a4616eddeb6131408e66df5  inputs/btcusdt_bbo_1s.csv
f99541891989c81c6c2735c4cf212a8da0b20141c906b06021e68fb38ebb9158  inputs/ethusdt_bbo_1s.csv
cbf81b821c29dd89806883169844735c436ac3ef9b32f2afd48c5eeae2cf5166  inputs/solusdt_bbo_1s.csv
~~~
