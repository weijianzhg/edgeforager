//! Independent integer arithmetic for reproducing the archived Base studies.
use anyhow::{Context, Result, ensure};
use num_bigint::BigUint;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::Path,
};

pub type Blocks<T> = BTreeMap<u64, T>;
pub fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Blocks<T>> {
    #[derive(Deserialize)]
    struct Block {
        b: u64,
    }
    let mut rows = Blocks::new();
    for line in BufReader::new(std::fs::File::open(path)?).lines() {
        let line = line?;
        let b = serde_json::from_str::<Block>(&line)?.b;
        ensure!(
            rows.insert(b, serde_json::from_str(&line)?).is_none(),
            "Repeated block {b}"
        );
    }
    Ok(rows)
}
// Element zero is sqrtPriceX96. All four token amounts fit in u64.
#[derive(Clone, Deserialize)]
pub struct Quote {
    pub t: i64,
    pub base: u64,
    pub l1: u64,
    #[serde(rename = "P1")]
    pub p1: Pool,
    #[serde(rename = "P5")]
    pub p5: Pool,
    #[serde(rename = "U1")]
    pub u1: Pool,
    #[serde(rename = "U5")]
    pub u5: Pool,
}
#[derive(Clone, Deserialize)]
pub struct Pool(pub u128, pub u64, pub u64, pub u64, pub u64);
impl Quote {
    pub fn pools(&self) -> [&Pool; 4] {
        [&self.p1, &self.p5, &self.u1, &self.u5]
    }
    pub fn cost(&self) -> Result<i128> {
        let mut p = self.pools().map(|q| q.0);
        p.sort_unstable();
        let sum = BigUint::from(p[1]).pow(2) + BigUint::from(p[2]).pow(2);
        let gas = (u128::from(self.base) + 1_000_000) * 250_000 + u128::from(self.l1);
        ((sum * gas) >> 192usize)
            .try_into()
            .ok()
            .context("Fee out of range")
    }
    pub fn gross(&self, x: usize, y: usize, large: bool) -> i128 {
        let p = self.pools();
        let (buy, sell) = if large {
            (p[x].3, p[y].4)
        } else {
            (p[x].1, p[y].2)
        };
        i128::from(sell) - i128::from(buy)
    }
    pub fn route(&self, large: bool) -> (i128, usize, usize) {
        // Alphabetical pool order preserves the original tie breaker.
        ROUTES
            .map(|(x, y)| (self.gross(x, y, large), x, y))
            .into_iter()
            .max()
            .unwrap()
    }
}
pub const ROUTES: [(usize, usize); 8] = [
    (0, 2),
    (0, 3),
    (1, 2),
    (1, 3),
    (2, 0),
    (2, 1),
    (3, 0),
    (3, 1),
];
