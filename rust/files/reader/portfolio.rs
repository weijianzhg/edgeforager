//! Read the same snapshot independently inside B and the clean C verifier.
//! Only a typed projection leaves C for the local review models.
use super::{Options, table, xlsx};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    source_sha256: String,
    snapshot: Option<Snapshot>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    captured_utc: String,
    daily_row: usize,
    coverage: Coverage,
    accounts_checked: usize,
    unknown_usd_equity_rows: Vec<usize>,
    spot_count: usize,
    positions: Vec<Position>,
}

#[derive(Serialize, Deserialize)]
enum Coverage {
    Partial,
    Complete,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
    row: usize,
    instrument: String,
    kind: Kind,
    signed_quantity: Sign,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Spot,
    Perpetual,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Sign {
    PositiveLong,
    NegativeShort,
    Zero,
    Unknown,
}

impl Receipt {
    // Bind to the frozen selection. Neither its digest nor the file's name
    // belongs in the verifier's challenge.
    pub(crate) fn verified(self, expected: &str) -> Result<Value> {
        ensure!(self.source_sha256 == expected, "Workbook version mismatch");
        let Some(snapshot) = self.snapshot else {
            return Ok(Value::Null);
        };
        chrono::DateTime::parse_from_rfc3339(&snapshot.captured_utc)?;
        for p in &snapshot.positions {
            ensure!(valid_symbol(&p.instrument), "Invalid instrument");
        }
        Ok(serde_json::to_value(snapshot)?)
    }
}

fn valid_symbol(s: &str) -> bool {
    (1..=16).contains(&s.len())
        && s.bytes().any(|b| b.is_ascii_uppercase())
        && s.bytes().all(|b| {
            b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
}

struct Sheet(Vec<Value>);
impl Sheet {
    fn load(bytes: &[u8], name: &str) -> Result<Self> {
        let opt = Options {
            index: 1,
            start: 1,
            limit: 200,
            page: 1,
            sheet: Some(name.into()),
            raw: false,
            ocr: false,
            delimiter: None,
        };
        let mut out = json!({"more":false});
        xlsx::read(bytes, &opt, &table::Mode::Read, &mut out)?;
        ensure!(
            out["more"] == false
                && out["visibility"] == "visible"
                && out["sheets"]
                    .as_array()
                    .is_some_and(|s| s.len() as u64 == out["sheet_count"]
                        && s.iter().filter(|v| **v == name).count() == 1),
            "Ambiguous or partial sheet"
        );
        let Value::Array(rows) = out["rows"].take() else {
            bail!("Missing sheet rows")
        };
        Ok(Self(rows))
    }

    fn column(&self, label: &str) -> Result<usize> {
        let headers = self
            .0
            .first()
            .and_then(Value::as_array)
            .context("Missing header")?;
        let mut ids = headers.iter().enumerate().filter(|(_, v)| **v == label);
        let (i, _) = ids.next().context("Unknown header")?;
        ensure!(ids.next().is_none(), "Duplicate header");
        Ok(i)
    }

    fn rows(&self) -> impl Iterator<Item = (usize, &Value)> {
        self.0
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, r)| r.as_array().is_some_and(|v| !v.is_empty()))
            .map(|(i, r)| (i + 1, r))
    }
}

fn extract(daily: Sheet, accounts: Sheet, positions: Sheet) -> Result<Snapshot> {
    let mut days = daily.rows();
    let (daily_row, day) = days.next().context("Missing daily record")?;
    ensure!(days.next().is_none(), "Multiple daily records");
    let captured = &day[daily.column("Captured (UTC)")?];
    let captured_utc = captured
        .as_str()
        .context("No capture time")?
        .parse::<chrono::DateTime<chrono::Utc>>()?
        .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
    let book = &day[daily.column("Book")?];
    ensure!(
        book.as_str()
            .is_some_and(|s| !s.is_empty() && !s.starts_with('=')),
        "Missing book"
    );
    let coverage = match day[daily.column("Coverage")?].as_str() {
        Some("Partial") => Coverage::Partial,
        Some("Complete") => Coverage::Complete,
        _ => bail!("Unsupported coverage"),
    };
    let check = |sheet: &Sheet| -> Result<()> {
        let time = sheet.column("Captured (UTC)")?;
        let group = sheet.column("Book")?;
        ensure!(
            sheet
                .rows()
                .all(|(_, r)| r[time] == *captured && r[group] == *book),
            "Mixed snapshots"
        );
        Ok(())
    };
    check(&accounts)?;
    check(&positions)?;
    let accounts_checked = accounts.rows().count();
    ensure!(
        accounts_checked > 0
            && day[daily.column("Accounts")?].as_u64() == Some(accounts_checked as u64),
        "Incomplete account list"
    );
    let equity = accounts.column("Equity (USD)")?;
    let unknown_usd_equity_rows = accounts
        .rows()
        .filter_map(|(i, r)| matches!(table::sign(&r[equity]), "missing" | "unknown").then_some(i))
        .collect();
    let instrument = positions.column("Instrument")?;
    let kind = positions.column("Kind")?;
    let quantity = positions.column("Signed quantity")?;
    let mut holdings = Vec::new();
    for (row, r) in positions.rows() {
        let instrument = r[instrument]
            .as_str()
            .filter(|s| valid_symbol(s))
            .context("Unrecognized instrument")?
            .to_owned();
        let kind = match r[kind].as_str() {
            Some("spot") => Kind::Spot,
            Some("perpetual") => Kind::Perpetual,
            _ => bail!("Unsupported position type"),
        };
        let signed_quantity = match table::sign(&r[quantity]) {
            "positive" => Sign::PositiveLong,
            "negative" => Sign::NegativeShort,
            "zero" => Sign::Zero,
            _ => Sign::Unknown,
        };
        holdings.push(Position {
            row,
            instrument,
            kind,
            signed_quantity,
        });
    }
    let spot_count = holdings.iter().filter(|p| p.kind == Kind::Spot).count();
    Ok(Snapshot {
        captured_utc,
        daily_row,
        coverage,
        accounts_checked,
        unknown_usd_equity_rows,
        spot_count,
        positions: holdings,
    })
}

fn snapshot(bytes: &[u8]) -> Result<Snapshot> {
    extract(
        Sheet::load(bytes, "Daily")?,
        Sheet::load(bytes, "Accounts")?,
        Sheet::load(bytes, "Positions")?,
    )
}

pub(super) fn read(bytes: &[u8]) -> Result<Value> {
    // A generic workbook can still be read interactively. Never certify an
    // unsupported layout or a truncated subset of the original.
    let mut receipt = Receipt {
        source_sha256: crate::digest(bytes),
        snapshot: snapshot(bytes).ok(),
    };
    if serde_json::to_vec(&receipt)?.len() > table::OUTPUT {
        receipt.snapshot = None;
    }
    Ok(serde_json::to_value(receipt)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheets() -> (Sheet, Sheet, Sheet) {
        let t = "2025-03-14T10:15:00Z";
        let d = Sheet(vec![
            json!(["Captured (UTC)", "Book", "Accounts", "Coverage"]),
            json!([t, "private", 2, "Partial"]),
        ]);
        let a = Sheet(vec![
            json!(["Book", "Account", "Captured (UTC)", "Equity (USD)", "Note"]),
            json!(["private", "id-123", t, "57931.47", "secret note"]),
            json!([]),
            json!(["private", "id-456", t, null, "other note"]),
        ]);
        let p = Sheet(vec![
            json!([
                "Captured (UTC)",
                "Book",
                "Instrument",
                "Signed quantity",
                "Kind"
            ]),
            json!([t, "private", "ABC", 1.28, "spot"]),
            json!([]),
            json!([t, "private", "DEF", "-0.000058", "perpetual"]),
            json!([t, "private", "GHI", "=1+2", "perpetual"]),
            json!([t, "private", "JKL", 0, "perpetual"]),
        ]);
        (d, a, p)
    }

    #[test]
    fn receipt_discloses_only_summary_and_verifies_frozen_version() -> Result<()> {
        let (d, a, p) = sheets();
        let v = serde_json::to_value(Receipt {
            source_sha256: "version".into(),
            snapshot: Some(extract(d, a, p)?),
        })?;
        let decode = |v: Value| serde_json::from_value::<Receipt>(v);
        assert!(decode(v.clone())?.verified("other").is_err());
        let facts = decode(v.clone())?.verified("version")?;
        assert_eq!(facts["spot_count"], 1);
        assert_eq!(facts["unknown_usd_equity_rows"], json!([4]));
        assert_eq!(
            facts["positions"][1],
            json!({"row":4,"instrument":"DEF","kind":"perpetual","signed_quantity":"negative_short"})
        );
        assert_eq!(facts["positions"][2]["signed_quantity"], "unknown");
        assert_eq!(facts["positions"][3]["signed_quantity"], "zero");
        for secret in [
            "version",
            "private",
            "id-",
            "57931",
            "secret",
            "note",
            "-0.000058",
            "=1+2",
            "1.28",
        ] {
            assert!(!facts.to_string().contains(secret));
        }
        let mut injected = v;
        injected["snapshot"]["positions"][0]["account"] = json!("id-123");
        assert!(decode(injected).is_err());
        Ok(())
    }

    #[test]
    fn ambiguous_or_untrusted_data_never_certifies_a_portfolio() {
        for (i, j, bad) in [
            (1, 0, "2025-03-15T10:15:00Z"),
            (1, 1, "another book"),
            (1, 2, "=CMD()"),
            (1, 4, "other"),
            (0, 2, "Book"),
        ] {
            let (d, a, mut p) = sheets();
            p.0[i][j] = json!(bad);
            assert!(extract(d, a, p).is_err());
        }
        let (mut d, a, p) = sheets();
        d.0[1][2] = json!(3);
        assert!(extract(d, a, p).is_err());
        let (mut d, a, p) = sheets();
        d.0.push(d.0[1].clone());
        assert!(extract(d, a, p).is_err());
    }
}
