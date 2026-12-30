//! Local, read-only views of the same records the dashboard uses. Never
//! reconstruct historical delivery from today's notification preferences.
mod scans;
use crate::{dashboard::reports, state};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{cmp::Reverse, fs, path::Path};

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Inspect watch activity, model configuration and saved checks without starting a scan
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Explain one saved decision or the latest recorded watch check
    Why {
        /// Instrument, card ID or scan snapshot ID
        #[arg(required_unless_present = "last_scan", conflicts_with = "last_scan")]
        target: Option<String>,
        /// Inspect the latest recorded watch check, including price-only watches
        #[arg(long)]
        last_scan: bool,
        #[arg(long)]
        json: bool,
    },
    /// List saved decisions newest first, or inspect the watch log
    History {
        /// Exact instrument or symbol
        #[arg(conflicts_with = "scans")]
        symbol: Option<String>,
        /// Show watch checks, including failed and price-only scans
        #[arg(long)]
        scans: bool,
        /// Restrict to this mandate ID
        #[arg(long)]
        mandate: Option<String>,
        #[arg(long, default_value_t=10, value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long)]
        json: bool,
    },
    /// Compare two decisions on distinct snapshots in the same research context
    Diff {
        /// Instrument or card ID. With two IDs, put the older one first
        target: Option<String>,
        /// Newer card ID for an explicit comparison
        newer: Option<String>,
        #[arg(long)]
        json: bool,
    },
}
impl Commands {
    pub fn run(self) -> Result<()> {
        let root = state();
        let (data, as_json) = match self {
            Self::Status { json } => (scans::status(&root)?, json),
            Self::History {
                symbol,
                scans,
                mandate,
                limit,
                json,
            } => {
                let data = if scans {
                    scans::history(&root, mandate.as_deref(), limit as usize)?
                } else {
                    let (cards, skipped) = cards(
                        &root,
                        symbol.as_deref(),
                        mandate.as_deref(),
                        limit as usize,
                        None,
                    )?;
                    json!({"decisions":cards,"skipped_cards":skipped})
                };
                (data, json)
            }
            Self::Why { target, json, .. } => {
                let data = match target.as_deref() {
                    None => scans::explain(&root, None)?,
                    Some(id) if reports::card_id(id) => detail(&root, one(&root, id)?)?,
                    Some(query) => {
                        let (mut found, skipped) = cards(&root, Some(query), None, 1, None)?;
                        if let Some(card) = found.pop() {
                            let mut data = detail(&root, card)?;
                            data["skipped_cards"] = json!(skipped);
                            data
                        } else {
                            scans::explain(&root, Some(query))?
                        }
                    }
                };
                (data, json)
            }
            Self::Diff {
                target,
                newer,
                json,
            } => (compare(&root, target.as_deref(), newer.as_deref())?, json),
        };
        if as_json {
            println!("{data}");
        } else {
            display(&data);
        }
        Ok(())
    }
}

fn text(value: &V) -> String {
    match value {
        V::Null => "unknown".to_owned(),
        V::String(s) => s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect(),
        other => other.to_string(),
    }
}

fn project(v: &V, keys: &[&str]) -> V {
    let mut out = json!({});
    for &k in keys {
        if !v[k].is_null() {
            out[k] = v[k].clone();
        }
    }
    out
}

fn summary(card: &V) -> V {
    let a = &card["alpha_metrics"];
    let quote = &a["ranked_universe"][0];
    let mut out = project(
        card,
        &[
            "card_id",
            "snapshot_id",
            "mandate_id",
            "mandate_revision",
            "mandate_name",
            "observed_utc",
            "created_utc",
            "asset_class",
            "source_mode",
            "strategy_id",
            "verdict",
            "block",
        ],
    );
    out["instrument"] = a["instrument"].clone();
    out["symbol"] = quote["symbol"].clone();
    out["venue"] = quote["venue"].clone();
    out["currency"] = quote["currency"].clone();
    out["market_id"] = quote["market_id"].clone();
    out["outcome_id"] = quote["outcome_id"].clone();
    out["instrument_class"] = quote["asset_class"].clone();
    out
}

fn one(root: &Path, id: &str) -> Result<V> {
    let (card, _) = reports::saved_card(root, id)
        .context("Missing or unreadable card. Check edgeforager history.")?;
    Ok(summary(&card))
}

fn matches_symbol(c: &V, target: &str) -> bool {
    ["symbol", "instrument"].iter().any(|key| {
        c[*key]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(target))
    })
}

fn stamp(t: &V) -> Option<chrono::DateTime<chrono::Utc>> {
    t.as_str()?.parse().ok()
}

// Keep only the newest requested projections in memory, including repeated reviews.
fn cards(
    root: &Path,
    symbol: Option<&str>,
    mandate: Option<&str>,
    limit: usize,
    before: Option<&V>,
) -> Result<(Vec<V>, usize)> {
    let dir = root.join("cards");
    if !dir.try_exists()? {
        return Ok((vec![], 0));
    }
    ensure!(
        dir.symlink_metadata()?.is_dir(),
        "Expected a local cards directory."
    );
    let mut rows = std::collections::BTreeMap::new();
    let mut skipped = 0;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(id) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        let Some((card, _)) = reports::saved_card(root, id) else {
            skipped += 1;
            continue;
        };
        let c = summary(&card);
        if mandate.is_some_and(|m| c["mandate_id"] != m)
            || symbol.is_some_and(|s| !matches_symbol(&c, s))
        {
            continue;
        }
        if before.is_some_and(|b| !comparable(&c, b)) {
            continue;
        }
        let Some(time) = stamp(&c["created_utc"]) else {
            skipped += 1;
            continue;
        };
        rows.insert((Reverse(time), id.to_owned()), c);
        if rows.len() > limit {
            rows.pop_last();
        }
    }
    Ok((rows.into_values().collect(), skipped))
}

fn receipt(root: &Path, id: &str) -> V {
    let record = reports::delivery(root, id)
        .or_else(|| {
            reports::ledger(root, "audit/dex_alerts.jsonl", id)
                .map(|r| json!({"sent":r["sent"],"reason":r["delivery"],"dex_screen":r}))
        })
        .unwrap_or_default();
    let reason = record["reason"].as_str().unwrap_or_default();
    let (state, why) = match (record["sent"].as_bool(), reason) {
        (Some(true), "sent") => ("sent", "The delivery service confirmed the send."),
        (Some(false), "pending" | "unconfirmed" | "state-unavailable") => {
            ("unknown", "No final delivery confirmation.")
        }
        (Some(false), "failed") => ("failed", "The delivery service reported a failure."),
        (Some(false), "digest-queued") => {
            ("queued", "Queued for a digest. Delivery is not confirmed.")
        }
        (Some(false), "disabled" | "local") => ("withheld", "External alerts were off."),
        (Some(false), "not-validated") => (
            "withheld",
            "The decision did not clear all review, validation and portfolio checks.",
        ),
        (Some(false), "below-threshold") => (
            "withheld",
            "The score or conviction did not clear the alert threshold.",
        ),
        (Some(false), "agent-withheld") => (
            "withheld",
            "The alerting agent decided this finding did not warrant an interruption.",
        ),
        (Some(false), "cooldown") => ("withheld", "The alert cooldown was still active."),
        (Some(false), "duplicate") => (
            "withheld",
            "This observation had already been reserved or processed.",
        ),
        (Some(false), "stale-quote") => (
            "withheld",
            "The observation was outside the alert time window.",
        ),
        (Some(false), "missing-recheck" | "recheck-failed") => {
            ("withheld", "A qualifying follow-up quote was required.")
        }
        (Some(false), "unauthorized" | "invalid-config") => {
            ("withheld", "The delivery channel was not ready.")
        }
        (
            Some(false),
            "unverified-funding" | "invalid-card" | "test-strategy" | "wrong-source" | "cancelled"
            | "demo-disabled",
        ) => (
            "withheld",
            "The recorded eligibility check blocked delivery.",
        ),
        _ => (
            "unknown",
            "Missing, inconsistent or unrecognized delivery record.",
        ),
    };
    json!({"state":state,"reason":record["reason"],"checked_utc":record["checked_utc"],
        "stage":record["dex_screen"]["stage"],"explanation":why})
}

fn detail(root: &Path, mut row: V) -> Result<V> {
    let id = text(&row["card_id"]);
    let (card, _) = reports::saved_card(root, &id).context("Card no longer available.")?;
    ensure!(summary(&card) == row, "The saved card changed. Try again.");
    let a = &card["alpha_metrics"];
    row["evidence"] = project(
        &a["ranked_universe"][0],
        &[
            "price",
            "observed_ts",
            "change_pct",
            "benchmark",
            "relative_change_pct",
        ],
    );
    row["assessment"] = project(
        a,
        &[
            "direction",
            "expected_edge_bps",
            "modeled_cost_bps",
            "alpha_score",
            "conviction_tier",
            "evidence_incomplete",
            "evidence_gaps",
        ],
    );
    row["review"] = project(
        &card,
        &[
            "model_verdict",
            "validator_flags",
            "sandbox_checks_matched",
            "rejected_by_validator",
            "analyst_summary",
            "strongest_objection",
            "next_check",
        ],
    );
    row["delivery"] = receipt(root, &id);
    if let Some(settlement) = reports::ledger(root, "memory/settlements.jsonl", &id)
        && card["snapshot_id"].is_string()
        && settlement["snapshot_id"] == card["snapshot_id"]
        && settlement["block"] == card["block"]
    {
        row["settlement"] = project(
            &settlement,
            &[
                "settled_utc",
                "verification",
                "outcome_class",
                "realized_edge_bps",
                "prediction_error_bps",
            ],
        );
    }
    Ok(row)
}

fn comparable(old: &V, new: &V) -> bool {
    let same = [
        "mandate_id",
        "mandate_revision",
        "strategy_id",
        "source_mode",
        "asset_class",
        "symbol",
        "venue",
        "currency",
        "market_id",
        "outcome_id",
        "instrument_class",
    ];
    let usable = |v: &V| {
        v.as_str()
            .is_some_and(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("none"))
    };
    let instrument = usable(&old["symbol"])
        || (usable(&old["instrument"]) && old["instrument"] == new["instrument"]);
    instrument
        && same.iter().all(|k| old[*k] == new[*k])
        && old["snapshot_id"].is_string()
        && new["snapshot_id"].is_string()
        && old["snapshot_id"] != new["snapshot_id"]
        && stamp(&old["created_utc"])
            .zip(stamp(&new["created_utc"]))
            .is_some_and(|(a, b)| a < b)
}

fn compare(root: &Path, target: Option<&str>, newer: Option<&str>) -> Result<V> {
    let (before, after) = if let Some(newer) = newer {
        (
            one(root, target.context("Provide two card IDs.")?)?,
            one(root, newer)?,
        )
    } else {
        let after = match target {
            Some(id) if reports::card_id(id) => one(root, id)?,
            _ => cards(root, target, None, 1, None)?
                .0
                .pop()
                .context("No matching decision. Check edgeforager history.")?,
        };
        let before = cards(root, None, None, 1, Some(&after))?.0.pop().context(
            "No earlier comparable snapshot. Check edgeforager history for another instrument.",
        )?;
        (before, after)
    };
    ensure!(
        comparable(&before, &after),
        "Use two different snapshots in chronological order with the same mandate, revision, strategy, source and instrument."
    );
    let before = detail(root, before)?;
    let after = detail(root, after)?;
    let mut changes = vec![];
    for key in [
        "verdict",
        "evidence",
        "assessment",
        "review",
        "delivery",
        "settlement",
    ] {
        let a = &before[key];
        let b = &after[key];
        if a == b {
            continue;
        }
        if a.is_object() || b.is_object() {
            let keys = a
                .as_object()
                .into_iter()
                .chain(b.as_object())
                .flat_map(|m| m.keys())
                .collect::<std::collections::BTreeSet<_>>();
            for field in keys {
                if a[field] != b[field] {
                    changes.push(json!({"field":format!("{key}.{field}"),"before":a[field],"after":b[field]}));
                }
            }
        } else {
            changes.push(json!({"field":key,"before":a,"after":b}));
        }
    }
    let keys = [
        "card_id",
        "created_utc",
        "observed_utc",
        "snapshot_id",
        "verdict",
    ];
    Ok(
        json!({"symbol":after["symbol"],"instrument":after["instrument"],"mandate_id":after["mandate_id"],
        "before":project(&before,&keys),"after":project(&after,&keys),"changes":changes}),
    )
}

fn label(c: &V) -> String {
    text(if c["symbol"].is_string() {
        &c["symbol"]
    } else {
        &c["instrument"]
    })
}

fn headline(c: &V) {
    println!(
        "{}  {}  {}  {}",
        text(&c["created_utc"]),
        label(c),
        text(&c["verdict"]),
        text(&c["card_id"])
    );
}

fn display(data: &V) {
    if let Some(rows) = data["decisions"].as_array() {
        if rows.is_empty() {
            println!("No matching decisions. Use edgeforager history --scans for watch checks.");
        }
        for c in rows {
            headline(c);
        }
    } else if let Some(changes) = data["changes"].as_array() {
        println!(
            "{}  {} → {}",
            label(data),
            text(&data["before"]["card_id"]),
            text(&data["after"]["card_id"])
        );
        println!(
            "{} → {}",
            text(&data["before"]["created_utc"]),
            text(&data["after"]["created_utc"])
        );
        if changes.is_empty() {
            println!("No changes in the compared fields.");
        }
        for change in changes {
            println!(
                "  {}  {} → {}",
                text(&change["field"]),
                text(&change["before"]),
                text(&change["after"])
            );
        }
    } else if data["card_id"].is_string() && data["delivery"].is_object() {
        headline(data);
        println!(
            "Observed {}  ·  {}",
            text(&data["observed_utc"]),
            text(&data["snapshot_id"])
        );
        let d = &data["delivery"];
        println!(
            "Alert {} ({})  {}",
            text(&d["state"]),
            text(&d["reason"]),
            text(&d["explanation"])
        );
        for group in ["evidence", "assessment", "review", "settlement"] {
            if let Some(fields) = data[group].as_object() {
                for (k, v) in fields {
                    println!("  {}  {}", k.replace('_', " "), text(v));
                }
            }
        }
    } else {
        scans::display(data);
    }
    if data["skipped_cards"].as_u64().unwrap_or(0) > 0 {
        println!(
            "Unreadable or undated cards skipped  {}",
            data["skipped_cards"]
        );
    }
}
