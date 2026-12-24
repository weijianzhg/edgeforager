//! Verify the December market report against an operator-supplied archive.
#[path = "support/replay.rs"]
mod replay;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use num_bigint::BigUint;
use replay::{Blocks, Quote, ROUTES, load};
use sha2::{Digest, Sha256};
use std::{fs::File, path::PathBuf};
#[derive(Parser)]
struct Args {
    directory: PathBuf,
}

fn spot(q: &Quote) -> (usize, usize) {
    let p = q.pools();
    // Preserve the first route on equal ratios.
    ROUTES
        .into_iter()
        .reduce(|(a, b), (x, y)| {
            if BigUint::from(p[y].0) * p[a].0 > BigUint::from(p[b].0) * p[x].0 {
                (x, y)
            } else {
                (a, b)
            }
        })
        .unwrap()
}
fn marked(q: &Quote, x: usize, y: usize) -> usize {
    let p = q.pools();
    usize::from(BigUint::from(p[y].0).pow(2) * 10000u32 > BigUint::from(p[x].0).pow(2) * 10005u32)
}
fn main() -> Result<()> {
    let root = Args::parse().directory;
    let summary: serde_json::Value = serde_json::from_str(include_str!(
        "../docs/reports/2026-12-21-market-evidence.json"
    ))?;
    let hashes = summary["sha256"].as_object().context("No source hashes")?;
    ensure!(hashes.len() == 21, "Unexpected source count");
    for (name, hash) in hashes {
        let mut sha = Sha256::new();
        std::io::copy(&mut File::open(root.join(name))?, &mut sha)?;
        ensure!(
            hex::encode(sha.finalize()) == *hash,
            "Source mismatch for {name}"
        );
    }
    let dir = root.join("archive/config/replay");
    let grid: Blocks<Quote> = load(&dir.join("quotes.jsonl"))?;
    let follow: Blocks<Quote> = load(&dir.join("follow.jsonl"))?;
    ensure!(
        grid.len() == 12097
            && grid
                .values()
                .zip(grid.values().skip(1))
                .all(|(a, b)| (900..=901).contains(&(b.t - a.t))),
        "Wrong grid size or cadence"
    );
    let mut spots = [0; 3];
    let mut sized = [[0; 2]; 2];
    let mut gross = [[0; 4]; 2];
    let mut net = [[0; 4]; 2];
    for (block, q) in grid {
        let at = |seconds: u64| -> Result<&Quote> {
            let slow = follow.get(&(block + 1)).is_some_and(|v| v.t == q.t + 2);
            let offset = if slow { seconds / 2 } else { seconds * 5 };
            follow
                .get(&(block + offset))
                .filter(|v| v.t == q.t + seconds as i64)
                .context("No exact follow-up")
        };
        let (x, y) = spot(&q);
        if marked(&q, x, y) > 0 {
            spots[0] += 1;
            spots[1] += marked(at(2)?, x, y);
            spots[2] += marked(at(60)?, x, y);
        }
        for (i, large) in [false, true].into_iter().enumerate() {
            let (g, x, y) = q.route(large);
            if g <= 0 {
                continue;
            }
            let after_cost = g > q.cost()?;
            sized[i][0] += 1;
            sized[i][1] += usize::from(after_cost);
            for (j, t) in [2, 6, 16, 60].into_iter().enumerate() {
                let later = at(t)?;
                let value = later.gross(x, y, large);
                gross[i][j] += usize::from(value > 0);
                net[i][j] += usize::from(after_cost && value > later.cost()?);
            }
        }
    }
    ensure!(
        spots == [297, 125, 21] && sized == [[51, 25], [1, 1]],
        "Spot or size counts changed"
    );
    ensure!(
        gross[0] == [5, 5, 1, 0] && net[0] == [2, 1, 0, 0],
        "Same-route counts changed"
    );
    println!(
        "Verified all 21 source hashes, grid spacing and same-route outcomes at exact timestamps."
    );
    Ok(())
}
