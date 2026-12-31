//! Stream projections and counts in the guest. Never evaluate a cell or expression.
use super::{Options, paginate};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) const OUTPUT: usize = 4096;

pub(super) enum Mode {
    Read,
    Inspect,
    Query(Query),
}

#[derive(clap::Args)]
#[group(skip)]
pub(super) struct Query {
    #[arg(
        long,
        value_delimiter = ',',
        required_unless_present = "count_by",
        conflicts_with = "count_by"
    )]
    select: Vec<String>,
    #[arg(long)]
    count_by: Option<String>,
    #[arg(long, requires = "count_by")]
    sign: Option<String>,
    #[arg(long)]
    filter: Option<String>,
}

fn column(label: &str) -> Result<usize> {
    ensure!(
        (1..=2).contains(&label.len()) && label.bytes().all(|c| c.is_ascii_uppercase()),
        "Invalid column"
    );
    let n = label
        .bytes()
        .fold(0, |n, c| n * 26 + usize::from(c - b'A' + 1));
    ensure!(n <= 256, "Column out of range");
    Ok(n - 1)
}

fn label(i: usize) -> String {
    let last = char::from(b'A' + (i % 26) as u8);
    if i < 26 {
        last.to_string()
    } else {
        format!("{}{last}", char::from(b'A' + (i / 26 - 1) as u8))
    }
}

fn blank(cell: &Value) -> bool {
    cell.is_null() || cell == ""
}

fn scalar(cell: &Value) -> String {
    cell.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| cell.to_string())
}

// Compare decimal spellings directly, including very small values. Never round
// to a float or interpret currency/locale formatting, errors or formulas as zero.
pub(super) fn sign(cell: &Value) -> &'static str {
    if blank(cell) {
        return "missing";
    }
    let raw = scalar(cell);
    let raw = raw.trim();
    let unsigned = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let mut digits = mantissa.bytes().filter(u8::is_ascii_digit);
    if exponent.parse::<i32>().is_err()
        || mantissa.matches('.').count() > 1
        || digits.clone().count() + mantissa.matches('.').count() != mantissa.len()
        || digits.clone().next().is_none()
    {
        return "unknown";
    }
    if digits.all(|d| d == b'0') {
        "zero"
    } else if raw.starts_with('-') {
        "negative"
    } else {
        "positive"
    }
}

pub(super) fn process(
    rows: impl Iterator<Item = Result<Value>>,
    opt: &Options,
    mode: &Mode,
    out: &mut Value,
) -> Result<()> {
    match mode {
        Mode::Read => paginate(rows, opt, out),
        Mode::Inspect => {
            let mut count = 0;
            let mut width = 0;
            let mut last = 0;
            for (i, row) in rows.enumerate() {
                let row = row?;
                let cells = row.as_array().context("Expected table")?;
                width = width.max(cells.len());
                if cells.iter().all(blank) {
                    continue;
                }
                if count == 0 {
                    out["first_row"] = json!(i + 1);
                    ensure!(cells.len() <= 256, "Too many columns");
                    let headers = cells
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| !blank(v))
                        .map(|(i, v)| (label(i), v))
                        .collect::<BTreeMap<_, _>>();
                    out["header_candidate"] = json!(headers);
                }
                count += 1;
                last = i + 1;
            }
            if last != count {
                out["last_row"] = json!(last);
            }
            out["nonempty_rows"] = json!(count);
            out["columns"] = json!(width);
            Ok(())
        }
        Mode::Query(q) => q.run(rows, opt, out),
    }
}

impl Query {
    fn run(
        &self,
        rows: impl Iterator<Item = Result<Value>>,
        opt: &Options,
        out: &mut Value,
    ) -> Result<()> {
        ensure!(self.select.len() <= 32, "Too many columns");
        let selected = self
            .select
            .iter()
            .map(|s| column(s))
            .collect::<Result<Vec<_>>>()?;
        let group = self.count_by.as_deref().map(column).transpose()?;
        let signed = self.sign.as_deref().map(column).transpose()?;
        let filter = if let Some(f) = &self.filter {
            let (k, v) = f.split_once('=').context("Expected COLUMN=value")?;
            Some((column(k)?, v))
        } else {
            None
        };
        let mut groups = BTreeMap::new();
        let mut records = Vec::new();
        let mut size = 0;
        let mut matched = 0;
        let mut width = 0;
        for (i, row) in rows.enumerate() {
            let row = row?;
            let cells = row.as_array().context("Expected table")?;
            width = width.max(cells.len());
            if i + 1 < opt.start || cells.iter().all(blank) {
                continue;
            }
            if let Some((idx, value)) = filter
                && (row[idx].is_null() || scalar(&row[idx]) != value)
            {
                continue;
            }
            matched += 1;
            if let Some(idx) = group {
                let key = &row[idx];
                let label = serde_json::to_string(key)?;
                ensure!(label.len() <= 256, "Oversized group label");
                let entry = groups
                    .entry(label)
                    .or_insert_with(|| json!({"value":key,"count":0,"first_row":i+1}));
                entry["count"] = json!(entry["count"].as_u64().unwrap_or_default() + 1);
                entry["last_row"] = json!(i + 1);
                if let Some(col) = signed {
                    let category = sign(&row[col]);
                    entry[category] = json!(entry[category].as_u64().unwrap_or_default() + 1);
                }
                ensure!(groups.len() <= 32, "Too many groups");
            } else {
                let record = json!([i + 1, selected.iter().map(|&c| &row[c]).collect::<Vec<_>>()]);
                size += serde_json::to_vec(&record)?.len() + 1;
                if records.len() >= opt.limit || size > OUTPUT - 1024 {
                    ensure!(!records.is_empty(), "Oversized query row");
                    out["next_start"] = json!(i + 1);
                    out["more"] = json!(true);
                    break;
                }
                records.push(record);
            }
        }
        ensure!(
            selected
                .into_iter()
                .chain(group)
                .chain(signed)
                .chain(filter.map(|f| f.0))
                .all(|idx| idx < width),
            "Missing column"
        );
        if out["more"] != true {
            out["matched"] = json!(matched);
        }
        if let Some(label) = &self.count_by {
            out["count_by"] = json!(label);
            if let Some(s) = &self.sign {
                out["sign"] = json!(s);
            }
            out["groups"] = Value::Array(groups.into_values().collect());
        } else {
            out["columns"] = json!(self.select);
            out["rows"] = Value::Array(records);
        }
        Ok(())
    }
}
