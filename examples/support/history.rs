use super::public;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{collections::HashSet, fs::File, path::Path};

#[derive(clap::Args)]
pub struct Window {
    pub output: std::path::PathBuf,
    #[arg(long,value_parser=public::midnight)]
    pub start: i64,
    /// Exclusive UTC date
    #[arg(long,value_parser=public::midnight)]
    pub end: i64,
    #[arg(long, default_value_t = 8)]
    pub hour: i64,
    #[arg(long, default_value_t = 17)]
    pub until: i64,
}
impl Window {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.start < self.end
                && self.end <= chrono::Utc::now().timestamp()
                && 0 < self.hour
                && self.hour < self.until
                && self.until < 24,
            "Use completed dates and increasing UTC hours"
        );
        Ok(())
    }
}

pub fn write(path: &Path, value: &Value) -> Result<()> {
    serde_json::to_writer_pretty(File::create_new(path)?, value)?;
    Ok(())
}

pub fn expiry(v: &Value) -> Result<chrono::DateTime<chrono::FixedOffset>> {
    Ok(chrono::DateTime::parse_from_rfc3339(
        v["endDate"].as_str().context("No end date")?,
    )?)
}

// Round the binary value directly. Scaling first can change half-way cases.
pub fn round(x: f64, places: usize) -> f64 {
    format!("{x:.places$}")
        .parse()
        .expect("finite rounded price")
}
pub fn pages(
    limit: usize,
    mut fetch: impl FnMut(Option<&str>) -> Result<Value>,
    mut visit: impl FnMut(&Value) -> Result<()>,
) -> Result<()> {
    let mut seen = HashSet::new();
    let mut cursor = None;
    for _ in 0..limit {
        let page = fetch(cursor.as_deref())?;
        for value in page["data"].as_array().context("Missing history")? {
            visit(value)?;
        }
        let paging = &page["pagination"];
        if !paging["has_more"].as_bool().context("Missing pagination")? {
            return Ok(());
        }
        let next = paging["next_cursor"].as_str().context("Missing cursor")?;
        ensure!(
            !next.is_empty() && seen.insert(next.to_owned()),
            "Incomplete history"
        );
        cursor = Some(next.to_owned());
    }
    anyhow::bail!("Too many history pages")
}
pub fn fetch(
    client: &reqwest::blocking::Client,
    url: &str,
    mut params: Vec<(&str, String)>,
    cursor: Option<&str>,
) -> Result<Value> {
    if let Some(c) = cursor {
        params.push(("cursor", c.to_owned()));
    }
    public::get(client, url, &params)
}
