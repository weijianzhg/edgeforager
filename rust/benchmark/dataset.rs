//! Embedded versioned benchmark dataset loader & isolated PiT warehouse seeder.
use crate::warehouse;
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{fs, path::Path};

pub const DEFAULT_DATASET_JSON: &str = include_str!("../../benchmarks/dataset-v1/cases.json");

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dataset {
    pub dataset_id: String,
    pub schema_version: u32,
    pub description: String,
    pub cases: Vec<Case>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    pub suite: String,
    pub archetype: String,
    pub category: String,
    pub kind: String,
    pub why_it_matters_to_user: String,
    pub mandate: V,
    pub snapshot: V,
    pub warehouse_seed: V,
    #[serde(default)]
    pub monitor_input: Option<V>,
    #[serde(default)]
    pub planted_draft: Option<V>,
    pub gold: Gold,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gold {
    pub verdict: String,
    #[serde(default)]
    pub required_facts: Vec<String>,
    #[serde(default)]
    pub forbidden_claims: Vec<String>,
    #[serde(default)]
    pub must_use_warehouse: bool,
    #[serde(default)]
    pub expected_verifier_action: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SeedStats {
    pub instruments: u64,
    pub observations: u64,
    pub documents: u64,
    pub outcomes: u64,
}

pub fn load(path: Option<&Path>, suite: &str, case_filter: Option<&str>) -> Result<Dataset> {
    let raw = match path {
        Some(p) => {
            fs::read_to_string(p).with_context(|| format!("Reading dataset {}", p.display()))?
        }
        None => DEFAULT_DATASET_JSON.to_owned(),
    };
    let mut ds: Dataset = serde_json::from_str(&raw).context("Parsing benchmark dataset JSON")?;
    ensure!(
        !ds.cases.is_empty(),
        "Benchmark dataset {} contains no cases",
        ds.dataset_id
    );
    if let Some(id) = case_filter {
        ds.cases.retain(|c| c.id == id);
        ensure!(!ds.cases.is_empty(), "No benchmark case with id '{id}'");
    } else if suite == "smoke" {
        ds.cases.retain(|c| c.suite == "smoke");
    } else if suite != "full" {
        anyhow::bail!("Unknown suite '{suite}'. Expected 'smoke' or 'full'.");
    }
    Ok(ds)
}

pub fn inspect_view(ds: &Dataset) -> V {
    let mut smoke_count = 0usize;
    let mut research_count = 0usize;
    let mut monitor_count = 0usize;
    let mut fault_count = 0usize;
    let rows: Vec<V> = ds
        .cases
        .iter()
        .map(|c| {
            if c.suite == "smoke" {
                smoke_count += 1;
            }
            match c.kind.as_str() {
                "research_case" => research_count += 1,
                "monitor_case" => monitor_count += 1,
                "verifier_fault_case" => fault_count += 1,
                _ => {}
            }
            json!({
                "id": c.id,
                "suite": c.suite,
                "archetype": c.archetype,
                "category": c.category,
                "kind": c.kind,
                "gold_verdict": c.gold.verdict,
                "must_use_warehouse": c.gold.must_use_warehouse,
                "why_it_matters_to_user": c.why_it_matters_to_user,
            })
        })
        .collect();
    json!({
        "dataset_id": ds.dataset_id,
        "schema_version": ds.schema_version,
        "description": ds.description,
        "counts": {
            "total": ds.cases.len(),
            "smoke": smoke_count,
            "research_cases": research_count,
            "monitor_cases": monitor_count,
            "verifier_fault_cases": fault_count,
        },
        "cases": rows,
    })
}

pub fn seed_warehouse(db_path: &Path, seed: &V) -> Result<SeedStats> {
    if db_path.exists() {
        let _ = fs::remove_file(db_path);
    }
    let conn = warehouse::open(db_path)?;
    let mut stats = SeedStats::default();

    if let Some(arr) = seed.get("instruments").and_then(V::as_array) {
        for row in arr {
            conn.execute(
                "INSERT OR IGNORE INTO instruments(instrument_id, asset_class, venue, symbol, metadata_json, first_seen_ts)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    row["instrument_id"].as_str().unwrap_or(""),
                    row["asset_class"].as_str().unwrap_or(""),
                    row["venue"].as_str().unwrap_or(""),
                    row["symbol"].as_str().unwrap_or(""),
                    row.get("metadata_json").and_then(V::as_str).unwrap_or("{}"),
                    row["first_seen_ts"].as_i64().unwrap_or(1),
                ],
            )?;
            stats.instruments += 1;
        }
    }
    if let Some(arr) = seed.get("observations").and_then(V::as_array) {
        for row in arr {
            conn.execute(
                "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid, bid, ask, volume_24h, extra_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    row["instrument_id"].as_str().unwrap_or(""),
                    row["event_ts"].as_i64().unwrap_or(1),
                    row["seen_ts"].as_i64().unwrap_or(1),
                    row["snapshot_id"].as_str().unwrap_or("bench-seed"),
                    row.get("mid").and_then(V::as_f64),
                    row.get("bid").and_then(V::as_f64),
                    row.get("ask").and_then(V::as_f64),
                    row.get("volume_24h").and_then(V::as_f64),
                    row.get("extra_json").and_then(V::as_str).unwrap_or("{}"),
                ],
            )?;
            stats.observations += 1;
        }
    }
    if let Some(arr) = seed.get("documents").and_then(V::as_array) {
        for row in arr {
            conn.execute(
                "INSERT INTO documents(doc_type, source, external_id, version, published_ts, seen_ts, instrument_id, title, body, sha256)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    row["doc_type"].as_str().unwrap_or("news"),
                    row["source"].as_str().unwrap_or("bench"),
                    row["external_id"].as_str().unwrap_or("doc-1"),
                    row.get("version").and_then(V::as_i64).unwrap_or(1),
                    row["published_ts"].as_i64().unwrap_or(1),
                    row["seen_ts"].as_i64().unwrap_or(1),
                    row.get("instrument_id").and_then(V::as_str),
                    row["title"].as_str().unwrap_or(""),
                    row["body"].as_str().unwrap_or(""),
                    row["sha256"].as_str().unwrap_or("0000000000000000000000000000000000000000000000000000000000000000"),
                ],
            )?;
            stats.documents += 1;
        }
    }
    if let Some(arr) = seed.get("outcomes").and_then(V::as_array) {
        for row in arr {
            conn.execute(
                "INSERT INTO outcomes(instrument_id, ref_event_ts, resolved_ts, seen_ts, outcome_type, value, source_note)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    row["instrument_id"].as_str().unwrap_or(""),
                    row["ref_event_ts"].as_i64().unwrap_or(1),
                    row["resolved_ts"].as_i64().unwrap_or(1),
                    row["seen_ts"].as_i64().unwrap_or(1),
                    row["outcome_type"].as_str().unwrap_or("forward_return"),
                    row["value"].as_f64().unwrap_or(0.0),
                    row.get("source_note").and_then(V::as_str).unwrap_or(""),
                ],
            )?;
            stats.outcomes += 1;
        }
    }
    Ok(stats)
}
