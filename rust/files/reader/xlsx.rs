//! Read only worksheet values, preserving coordinates and unevaluated formulas.
mod archive;

use super::{
    Options,
    table::{self, Mode},
};
use anyhow::{Context, Result, bail, ensure};
use archive::Archive;
use chrono::{NaiveDate, TimeDelta};
use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{Value, json};
use std::collections::HashSet;

fn parse(xml: &str) -> Result<Document<'_>> {
    Ok(Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )?)
}

fn rich_text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.has_tag_name("t") && !n.ancestors().any(|a| a.has_tag_name("rPh")))
        .filter_map(|n| n.text())
        .collect()
}

fn date_styles(book: &Archive<'_>) -> Result<Vec<bool>> {
    let Some(xml) = book.part("xl/styles.xml")? else {
        return Ok(vec![]);
    };
    let doc = parse(&xml)?;
    let mut custom = HashSet::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("numFmt")) {
        let fmt = node.attribute("formatCode").unwrap_or_default();
        // Ignore quoted literals, escaped characters and colour/locale tags.
        let mut quoted = false;
        let mut bracket = false;
        let mut escaped = false;
        for c in fmt.chars() {
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '"' => quoted = !quoted,
                _ if quoted => (),
                '\\' | '_' | '*' => escaped = true,
                '[' => bracket = true,
                ']' => bracket = false,
                ';' => break,
                _ if !bracket && "dDyYhHsS".contains(c) => {
                    custom.insert(
                        node.attribute("numFmtId")
                            .context("Missing format ID")?
                            .parse::<usize>()?,
                    );
                    break;
                }
                _ => (),
            }
        }
    }
    let Some(styles) = doc.descendants().find(|n| n.has_tag_name("cellXfs")) else {
        return Ok(vec![]);
    };
    styles
        .children()
        .filter(|n| n.has_tag_name("xf"))
        .map(|n| {
            let id = n.attribute("numFmtId").unwrap_or("0").parse::<usize>()?;
            Ok(matches!(id, 14..=22 | 27..=36 | 45 | 47 | 50..=58) || custom.contains(&id))
        })
        .collect()
}

fn date(serial: f64, epoch_1904: bool) -> Result<Value> {
    ensure!(
        serial.is_finite() && (0.0..=3_000_000.0).contains(&serial),
        "Invalid serial date"
    );
    let delta = TimeDelta::milliseconds((serial * 86_400_000.0).round() as i64);
    if serial < 1.0 && !epoch_1904 {
        return Ok(json!((chrono::NaiveTime::MIN + delta).to_string()));
    }
    // Excel's 1900 system includes a fictional leap day. Preserve it explicitly.
    if !epoch_1904 && serial.floor() == 60.0 {
        return Ok(json!(format!(
            "1900-02-29 {}",
            chrono::NaiveTime::MIN + delta
        )));
    }
    let base = if epoch_1904 {
        (1904, 1, 1)
    } else if serial < 60.0 {
        (1899, 12, 31)
    } else {
        (1899, 12, 30)
    };
    let start = NaiveDate::from_ymd_opt(base.0, base.1, base.2)
        .unwrap()
        .and_time(chrono::NaiveTime::MIN);
    Ok(json!((start + delta).to_string()))
}

struct Cells {
    strings: Vec<String>,
    dates: Vec<bool>,
    epoch_1904: bool,
}

impl Cells {
    fn read(&self, cell: Node<'_, '_>) -> Result<Value> {
        if let Some(f) = cell.children().find(|n| n.has_tag_name("f")) {
            // Shared formula followers may have a cached value but no expression.
            return Ok(json!(format!(
                "={}",
                f.text().unwrap_or("[formula unavailable]")
            )));
        }
        if cell.attribute("t") == Some("inlineStr") {
            return Ok(json!(rich_text(cell)));
        }
        let Some(raw) = cell
            .children()
            .find(|n| n.has_tag_name("v"))
            .and_then(|n| n.text())
        else {
            return Ok(Value::Null);
        };
        Ok(match cell.attribute("t").unwrap_or("n") {
            "s" => json!(
                self.strings
                    .get(raw.parse::<usize>()?)
                    .context("Invalid string index")?
            ),
            "b" => match raw {
                "0" => json!(false),
                "1" => json!(true),
                _ => bail!("Invalid boolean"),
            },
            "n" => {
                let style = cell.attribute("s").unwrap_or("0").parse::<usize>()?;
                if self.dates.get(style) == Some(&true) {
                    date(raw.parse()?, self.epoch_1904)?
                } else {
                    Value::Number(raw.parse()?)
                }
            }
            "d" | "e" | "str" => json!(raw),
            _ => bail!("Unknown cell type"),
        })
    }
    fn row(&self, row: Node<'_, '_>, number: usize) -> Result<Value> {
        let mut values = Vec::new();
        for cell in row.children().filter(|n| n.has_tag_name("c")) {
            let mut col = values.len() + 1;
            if let Some(reference) = cell.attribute("r") {
                let letters = reference.bytes().take_while(u8::is_ascii_uppercase).count();
                ensure!(
                    (1..=2).contains(&letters) && reference[letters..].parse::<usize>()? == number,
                    "Invalid coordinate"
                );
                col = reference
                    .bytes()
                    .take(letters)
                    .fold(0, |n, c| n * 26 + usize::from(c - b'A' + 1));
            }
            ensure!(col > values.len() && col <= 256, "Invalid column");
            values.resize(col - 1, Value::Null);
            let value = self.read(cell)?;
            ensure!(
                value.as_str().is_none_or(|s| s.len() <= super::MAX_TEXT),
                "Oversized cell"
            );
            values.push(value);
        }
        while values.last() == Some(&Value::Null) {
            values.pop();
        }
        Ok(Value::Array(values))
    }
}

pub(super) fn read(bytes: &[u8], opt: &Options, mode: &Mode, result: &mut Value) -> Result<()> {
    let archive = Archive::open(bytes)?;
    let workbook = archive.required("xl/workbook.xml")?;
    let doc = parse(&workbook)?;
    let sheets: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("sheet"))
        .collect();
    let rels = archive.required("xl/_rels/workbook.xml.rels")?;
    let links = parse(&rels)?;
    let strings = if let Some(xml) = archive.part("xl/sharedStrings.xml")? {
        parse(&xml)?
            .descendants()
            .filter(|n| n.has_tag_name("si"))
            .map(rich_text)
            .collect()
    } else {
        vec![]
    };
    let cells = Cells {
        strings,
        dates: date_styles(&archive)?,
        epoch_1904: doc.descendants().any(|n| {
            n.has_tag_name("workbookPr") && matches!(n.attribute("date1904"), Some("1" | "true"))
        }),
    };

    if matches!(mode, Mode::Inspect) {
        let mut tables = Vec::new();
        let mut size = 0;
        let mut omitted = false;
        for &sheet in sheets.iter().filter(|s| {
            opt.sheet
                .as_deref()
                .is_none_or(|name| s.attribute("name") == Some(name))
        }) {
            ensure!(tables.len() < 64, "Inspect a single sheet");
            let mut info = json!({});
            read_sheet(&archive, &links, &cells, sheet, opt, mode, &mut info)?;
            size += serde_json::to_vec(&info)?.len() + 1;
            if size > table::OUTPUT - 128 {
                // Retain the sheet inventory even when headers are too wide.
                // A single-sheet inspection or a paged read can resolve them.
                omitted = true;
                info.as_object_mut().unwrap().remove("header_candidate");
            }
            tables.push(info);
        }
        ensure!(!tables.is_empty(), "Missing sheet");
        if omitted {
            for table in &mut tables {
                table.as_object_mut().unwrap().remove("header_candidate");
            }
            result["headers_omitted"] = json!(true);
        }
        result["tables"] = Value::Array(tables);
        return Ok(());
    }
    if matches!(mode, Mode::Read) {
        result["sheets"] = json!(
            sheets
                .iter()
                .take(64)
                .filter_map(|s| s.attribute("name"))
                .collect::<Vec<_>>()
        );
        result["sheet_count"] = json!(sheets.len());
    }
    ensure!(
        matches!(mode, Mode::Read) || opt.sheet.is_some() || sheets.len() == 1,
        "Select a worksheet"
    );
    let sheet = sheets
        .iter()
        .find(|s| {
            opt.sheet
                .as_deref()
                .is_none_or(|name| s.attribute("name") == Some(name))
        })
        .context("Missing sheet")?;

    read_sheet(&archive, &links, &cells, *sheet, opt, mode, result)
}

fn read_sheet(
    archive: &Archive<'_>,
    links: &Document<'_>,
    cells: &Cells,
    sheet: Node<'_, '_>,
    opt: &Options,
    mode: &Mode,
    result: &mut Value,
) -> Result<()> {
    result["sheet"] = json!(sheet.attribute("name").context("Missing title")?);
    let visibility = sheet.attribute("state").unwrap_or("visible");
    if matches!(mode, Mode::Read) || visibility != "visible" {
        result["visibility"] = json!(visibility);
    }
    if matches!(mode, Mode::Read) {
        result["formulas"] = json!("literal, unevaluated");
    }
    let id = sheet
        .attributes()
        .find(|a| a.name() == "id")
        .context("Missing sheet ID")?
        .value();
    let link = links
        .descendants()
        .find(|n| n.has_tag_name("Relationship") && n.attribute("Id") == Some(id))
        .context("Missing relationship")?;
    ensure!(
        link.attribute("TargetMode").unwrap_or("Internal") == "Internal"
            && link
                .attribute("Type")
                .is_some_and(|t| t.ends_with("/worksheet")),
        "Unsupported sheet"
    );
    let target = link.attribute("Target").context("Missing target")?;
    let part = target
        .strip_prefix('/')
        .map(String::from)
        .unwrap_or_else(|| format!("xl/{target}"));
    ensure!(
        part.starts_with("xl/worksheets/") && !part.contains(".."),
        "Invalid sheet"
    );
    let xml = archive.required(&part)?;
    let sheet = parse(&xml)?;
    let data = sheet
        .descendants()
        .find(|n| n.has_tag_name("sheetData"))
        .context("No worksheet data")?;
    let mut rows = data.children().filter(|n| n.has_tag_name("row")).peekable();
    // Use row coordinates instead of trusting worksheet dimension metadata.
    let mut number = 0;
    let records = std::iter::from_fn(|| {
        let row = *rows.peek()?;
        number += 1;
        let r = row
            .attribute("r")
            .map(|s| s.parse().unwrap_or(0))
            .unwrap_or(number);
        if !(number..=1_048_576).contains(&r) {
            return Some(Err(anyhow::anyhow!("Invalid row")));
        }
        if number < r {
            return Some(Ok(json!([])));
        }
        rows.next();
        Some(cells.row(row, number))
    });
    table::process(records, opt, mode, result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_sparse_cells_and_never_trust_a_cached_formula() -> Result<()> {
        let cells = Cells {
            strings: vec!["GBP".into()],
            dates: vec![false, true],
            epoch_1904: false,
        };
        let xml = r#"<row r="5">
          <c r="A5" t="s"><v>0</v></c>
          <c r="C5"><f>1+2</f><v>999</v></c>
          <c r="D5" s="1"><v>46386.38541666666</v></c>
          <c r="E5" t="inlineStr"><is><r><t>Net</t></r><r><t> cash</t></r></is></c>
          <c r="F5" t="b"><v>0</v></c>
        </row>"#;
        let row = cells.row(parse(xml)?.root_element(), 5)?;
        assert_eq!(
            row,
            json!([
                "GBP",
                null,
                "=1+2",
                "2026-12-30 09:15:00",
                "Net cash",
                false
            ])
        );
        assert_eq!(date(0.0, true)?, "1904-01-01 00:00:00");
        assert_eq!(date(61.0, false)?, "1900-03-01 00:00:00");
        assert!(cells.row(parse(xml)?.root_element(), 4).is_err());
        assert!(
            cells
                .row(parse(r#"<row><c r="IW1"/></row>"#)?.root_element(), 1)
                .is_err()
        );
        Ok(())
    }
}
