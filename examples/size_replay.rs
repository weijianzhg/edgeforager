//! Compare route persistence on a supplemental sample from a Base replay.
#[path = "support/replay.rs"]
mod replay;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use replay::{Blocks, Quote, load};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
#[derive(Parser)]
struct Args {
    replay: PathBuf,
    supplement: PathBuf,
}
#[derive(Deserialize)]
struct Receipt {
    tx: u64,
    failed: u64,
}
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct Size {
    label: &'static str,
    large: bool,
    extra: bool,
}
const SIZES: [Size; 4] = [
    Size {
        label: "0.07",
        large: false,
        extra: false,
    },
    Size {
        label: "0.70",
        large: true,
        extra: false,
    },
    Size {
        label: "0.02",
        large: false,
        extra: true,
    },
    Size {
        label: "0.35",
        large: true,
        extra: true,
    },
];
struct Replay {
    grid: Blocks<Quote>,
    follow: Blocks<Quote>,
    extra: Blocks<Quote>,
    receipts: Blocks<Receipt>,
}
impl Replay {
    fn evaluate(&self, blocks: &BTreeSet<u64>, sizes: &[Size]) -> Result<Value> {
        let mut selected = BTreeMap::new();
        let mut before_gas = 0;
        let mut net = 0;
        let mut later_net = [0; 2];
        let mut later_gross = [0; 2];
        for &b in blocks {
            let first = &self.grid[&b];
            let extra = self.extra.get(&b).context("Missing initial curve")?;
            ensure!(
                first.t == extra.t && first.pools().map(|p| p.0) == extra.pools().map(|p| p.0),
                "Mismatched initial state"
            );
            let ((gross, x, y), size) = sizes
                .iter()
                .map(|size| {
                    let initial = if size.extra { extra } else { first };
                    (initial.route(size.large), size)
                })
                .max()
                .unwrap();
            before_gas += i32::from(gross > 0);
            if gross <= first.cost()? {
                continue;
            }
            *selected.entry(size.label).or_insert(0) += 1;
            net += 1;
            let next = self
                .grid
                .range((std::ops::Bound::Excluded(b), std::ops::Bound::Unbounded))
                .next()
                .context("Missing next block")?
                .0;
            let delta = next - b;
            ensure!(matches!(delta, 450 | 4500), "Invalid cadence");
            for (j, seconds) in [2, 60].into_iter().enumerate() {
                let block = b + seconds * delta / 900;
                let source = if size.extra {
                    &self.extra
                } else {
                    &self.follow
                };
                let later = source.get(&block).context("Missing follow-up")?;
                ensure!(
                    later.t == first.t + seconds as i64,
                    "Wrong recheck timestamp"
                );
                let value = later.gross(x, y, size.large);
                later_net[j] += i32::from(value > later.cost()?);
                later_gross[j] += i32::from(value > 0);
            }
        }
        let mut counts = json!({"blocks":blocks.len(),"before_gas":before_gas,"net":net,"net_2s":later_net[0],"net_60s":later_net[1],"selected_net":selected});
        if net > 0 {
            counts["before_gas_among_net_2s"] = json!(later_gross[0]);
            counts["before_gas_among_net_60s"] = json!(later_gross[1]);
        }
        Ok(counts)
    }
    fn run(&self) -> Result<Value> {
        let signals: BTreeSet<_> = self
            .grid
            .iter()
            .filter(|(_, q)| q.route(false).0 > 0)
            .map(|(&b, _)| b)
            .collect();
        let controls: BTreeSet<_> = signals
            .iter()
            .filter_map(|b| self.grid.range(..*b).next_back().map(|(&prev, _)| prev))
            .filter(|b| !signals.contains(b))
            .collect();
        ensure!(
            signals.union(&controls).eq(self.receipts.keys()),
            "Receipt blocks do not match the sample"
        );
        let mut result = json!({});
        for (label, blocks) in [("signals", signals), ("previous_non_signal", controls)] {
            let mut group = json!({"transactions":blocks.iter().map(|b|self.receipts[b].tx).sum::<u64>(),
                "failed":blocks.iter().map(|b|self.receipts[b].failed).sum::<u64>(),
                "original":self.evaluate(&blocks,&SIZES[..2])?,"expanded":self.evaluate(&blocks,&SIZES)?});
            for size in SIZES {
                group[size.label] = self.evaluate(&blocks, &[size])?;
            }
            result[label] = group;
        }
        Ok(result)
    }
}
fn main() -> Result<()> {
    let args = Args::parse();
    let data = Replay {
        grid: load(&args.replay.join("quotes.jsonl"))?,
        follow: load(&args.replay.join("follow.jsonl"))?,
        extra: load(&args.supplement.join("curve.jsonl"))?,
        receipts: load(&args.supplement.join("receipts.jsonl"))?,
    };
    println!("{}", serde_json::to_string_pretty(&data.run()?)?);
    Ok(())
}

#[test]
fn locked_leg_cannot_swap_to_a_different_route() -> Result<()> {
    use replay::Pool;
    let quote = |block: i64, profitable, reverse: bool| {
        let pool = |win| Pool(1, 100, if profitable && win { 110 } else { 80 }, 1000, 800);
        Quote {
            t: block * 2,
            base: 100,
            l1: 0,
            p1: pool(!reverse),
            p5: pool(false),
            u1: pool(reverse),
            u5: pool(false),
        }
    };
    let mut r = Replay {
        grid: Blocks::from([
            (450, quote(450, false, false)),
            (900, quote(900, true, false)),
            (1350, quote(1350, false, false)),
        ]),
        follow: Blocks::from([(901, quote(901, true, true)), (930, quote(930, true, true))]),
        extra: Blocks::from([
            (450, quote(450, false, false)),
            (900, quote(900, false, false)),
        ]),
        receipts: Blocks::from([
            (450, Receipt { tx: 2, failed: 1 }),
            (900, Receipt { tx: 2, failed: 1 }),
        ]),
    };
    let out = &r.run()?["signals"]["expanded"];
    assert_eq!(out["net"], 1);
    assert_eq!(out["net_2s"], 0);
    assert_eq!(out["net_60s"], 0);
    r.follow.get_mut(&901).unwrap().t += 1;
    assert!(r.run().is_err());
    r.receipts.remove(&450);
    assert!(r.run().is_err());
    Ok(())
}
