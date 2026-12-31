//! Document tools for the disposable Linux guest only. No host paths in the CLI.
mod media;
pub(crate) mod portfolio;
mod table;
mod xlsx;

use super::{MAX_COUNT, MAX_FILE, extension, validate};
use anyhow::{Result, bail, ensure};
use clap::Parser;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use table::Mode;

const MAX_TEXT: usize = 16_000;

#[derive(Parser)]
enum Action {
    List,
    Read(Options),
    Inspect(Options),
    Portfolio {
        index: usize,
    },
    Query {
        #[command(flatten)]
        options: Options,
        #[command(flatten)]
        query: table::Query,
    },
}

#[derive(clap::Args)]
struct Options {
    index: usize,
    #[arg(long, default_value_t = 1)]
    start: usize,
    #[arg(long, default_value_t = 50)]
    limit: usize,
    #[arg(long, default_value_t = 1)]
    page: usize,
    #[arg(long)]
    sheet: Option<String>,
    #[arg(long, group = "mode")]
    raw: bool,
    #[arg(long, group = "mode")]
    ocr: bool,
    #[arg(long, group = "mode")]
    delimiter: Option<String>,
}

#[derive(Deserialize)]
struct Source {
    name: String,
    file: String,
    bytes: usize,
    sha256: String,
}

// Bound each invocation, including its native child tools. This runs in a
// separate guest process, never in the broker or the long-lived agent.
#[cfg(target_os = "linux")]
fn limits() -> Result<()> {
    for (resource, limit) in [
        (libc::RLIMIT_AS, 768 << 20),
        (libc::RLIMIT_CPU, 25),
        (libc::RLIMIT_FSIZE, 32 << 20),
    ] {
        let mut current = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: both calls use a valid, initialized rlimit for this process.
        ensure!(
            unsafe { libc::getrlimit(resource, &mut current) } == 0,
            "Missing resource limit"
        );
        current.rlim_cur = current.rlim_cur.min(limit);
        ensure!(
            unsafe { libc::setrlimit(resource, &current) } == 0,
            "Cannot limit reader"
        );
    }
    Ok(())
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    #[cfg(target_os = "linux")]
    limits()?;
    let result = execute(Path::new("/sandbox/inputs"), args)
        .map_err(|_| anyhow::anyhow!("Document read failed. Check source and ranges. Narrow to one sheet, select fewer columns or use read with --limit. Try --delimiter for tables, --raw for text or --ocr for PDF."))?;
    println!("{result}");
    Ok(())
}

fn execute(root: &Path, args: &[String]) -> Result<Value> {
    let action = Action::try_parse_from(args)?;
    let dir = std::fs::File::open(root)?;
    let manifest = super::read(&dir, "sources.json")?;
    ensure!(manifest.len() <= 256 * 1024, "Invalid manifest");
    let files: Vec<Source> = serde_json::from_slice(&manifest)?;
    ensure!(files.len() <= MAX_COUNT, "Too many sources");
    let verified = |index: usize| -> Result<(&Source, String, Vec<u8>)> {
        ensure!((1..=files.len()).contains(&index), "Invalid index");
        let source = &files[index - 1];
        let ext = extension(&source.file)?;
        ensure!(
            source.file == format!("source-{index}.{ext}") && source.bytes <= MAX_FILE,
            "Bad source name"
        );
        let bytes = super::read(&dir, &source.file)?;
        ensure!(
            bytes.len() == source.bytes && crate::digest(&bytes) == source.sha256,
            "Source changed"
        );
        validate(&ext, &bytes)?;
        Ok((source, ext, bytes))
    };
    let (opt, mode) = match action {
        Action::Portfolio { index } => {
            let (_, ext, bytes) = verified(index)?;
            ensure!(ext == "xlsx", "Expected workbook");
            return portfolio::read(&bytes);
        }
        Action::Read(opt) => (opt, Mode::Read),
        Action::Inspect(opt) => (opt, Mode::Inspect),
        Action::Query { options, query } => (options, Mode::Query(query)),
        Action::List => {
            return Ok(Value::Array(
                files
                    .iter()
                    .enumerate()
                    .map(|(i, f)| json!({"index":i+1,"name":f.name,"file":f.file,"bytes":f.bytes}))
                    .collect(),
            ));
        }
    };
    ensure!(
        (1..=1_000_000).contains(&opt.start)
            && (1..=200).contains(&opt.limit)
            && (1..=2000).contains(&opt.page),
        "Invalid range"
    );
    let (source, ext, bytes) = verified(opt.index)?;
    let mut result = json!({"source":source.file,"start":opt.start,"rows":[],"more":false});
    ensure!(
        opt.sheet.is_none() || ext == "xlsx",
        "Sheet requires a workbook"
    );
    ensure!(
        (opt.page == 1 && !opt.ocr) || ext == "pdf",
        "Page options require PDF"
    );
    ensure!(
        !(opt.raw || opt.delimiter.is_some())
            || !matches!(ext.as_str(), "xlsx" | "pdf" | "png" | "jpeg" | "jpg"),
        "Text options require text"
    );
    let table = !matches!(mode, Mode::Read);
    if table {
        ensure!(
            matches!(ext.as_str(), "xlsx" | "csv" | "tsv") && !opt.raw,
            "Expected a table"
        );
        result = json!({"source":source.file});
        if matches!(mode, Mode::Query(_)) {
            result["start"] = json!(opt.start);
            result["more"] = json!(false);
        } else {
            ensure!(opt.start == 1, "Inspection covers the whole table");
        }
    }
    match ext.as_str() {
        "xlsx" => xlsx::read(&bytes, &opt, &mode, &mut result)?,
        "pdf" | "png" | "jpeg" | "jpg" => media::read(&bytes, &ext, &opt, &mut result)?,
        _ => text(std::str::from_utf8(&bytes)?, &ext, &opt, &mode, &mut result)?,
    }
    ensure!(
        !table || serde_json::to_vec(&result)?.len() <= table::OUTPUT,
        "Narrow the query or inspect a single sheet"
    );
    Ok(result)
}

fn paginate(
    rows: impl Iterator<Item = Result<Value>>,
    opt: &Options,
    result: &mut Value,
) -> Result<()> {
    let mut size = 0;
    let mut page = Vec::new();
    for (i, row) in rows.enumerate() {
        let row = row?;
        if i + 1 < opt.start {
            continue;
        }
        size += serde_json::to_vec(&row)?.len();
        if size > MAX_TEXT || page.len() >= opt.limit {
            ensure!(!page.is_empty(), "Oversized row");
            result["more"] = json!(true);
            break;
        }
        page.push(row);
    }
    result["rows"] = Value::Array(page);
    Ok(())
}

fn lines(text: &str, opt: &Options, result: &mut Value) -> Result<()> {
    paginate(text.lines().map(|s| Ok(json!(s))), opt, result)
}

fn csv_reader(text: &str, sep: u8) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .has_headers(false)
        .delimiter(sep)
        .flexible(true)
        .from_reader(text.as_bytes())
}

fn infer(text: &str) -> Option<u8> {
    let sample = if text.len() > 65536 {
        let prefix = &text[..text.floor_char_boundary(65536)];
        &prefix[..prefix.rfind('\n')?]
    } else {
        text
    };
    let mut candidates = b",;\t|".iter().copied().filter(|&sep| {
        let mut rows = csv_reader(sample, sep).into_records().take(32);
        let Some(Ok(first)) = rows.next() else {
            return false;
        };
        let width = first.len();
        width > 1
            && rows
                .next()
                .is_some_and(|r| r.is_ok_and(|r| r.len() == width))
            && rows.all(|r| r.is_ok_and(|r| r.len() == width))
    });
    let sep = candidates.next()?;
    candidates.next().is_none().then_some(sep)
}

fn text(input: &str, ext: &str, opt: &Options, mode: &Mode, result: &mut Value) -> Result<()> {
    let text = input
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    if opt.raw {
        result["method"] = json!("lines");
    } else if opt.delimiter.is_some() || matches!(ext, "csv" | "tsv") {
        let sep = match opt.delimiter.as_deref() {
            Some("tab") => Some(b'\t'),
            Some(s) if s.len() == 1 && !s.contains(['\n', '\r', '"', '\0']) => {
                Some(s.as_bytes()[0])
            }
            Some(_) => bail!("Invalid separator"),
            None => infer(&text),
        };
        if let Some(sep) = sep {
            result["method"] = json!("table");
            result["delimiter"] = json!(char::from(sep));
            let rows = csv_reader(&text, sep).into_records().map(|r| {
                let row = r?;
                ensure!(row.len() <= MAX_TEXT, "Too many fields");
                Ok(Value::Array(row.iter().map(|s| json!(s)).collect()))
            });
            return table::process(rows, opt, mode, result);
        }
        result["method"] = json!("lines");
        ensure!(matches!(mode, Mode::Read), "Specify a delimiter");
        result["warning"] = json!("Unclear columns. Inspect lines and retry with --delimiter.");
    } else if ext == "json" {
        let data: Value = serde_json::from_str(&text)?;
        return lines(&serde_json::to_string_pretty(&data)?, opt, result);
    }
    lines(&text, opt, result)
}

#[cfg(test)]
mod tests;
