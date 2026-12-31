use super::*;
use std::fs;

fn stage(ext: &str, bytes: &[u8]) -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let file = format!("source-1.{ext}");
    fs::write(dir.path().join(&file), bytes)?;
    crate::save_json(
        dir.path().join("sources.json"),
        &json!([{
            "name":"synthetic", "file":file,"bytes":bytes.len(),"sha256":crate::digest(bytes)
        }]),
    )?;
    Ok(dir)
}
fn read(dir: &Path, args: &[&str]) -> Result<Value> {
    execute(
        dir,
        &["documents", "read", "1"]
            .into_iter()
            .chain(args.iter().copied())
            .map(String::from)
            .collect::<Vec<_>>(),
    )
}

#[test]
fn detects_quoted_records_and_preserves_amounts() -> Result<()> {
    for sep in [",", ";", "\t", "|"] {
        let csv = format!("\u{feff}Fund{sep}Value\r\n\"A\nB\"{sep}\"78,342.00\"\r\n");
        let dir = stage("csv", csv.as_bytes())?;
        let rows = read(dir.path(), &["--limit", "1"])?;
        assert_eq!(rows["delimiter"], sep);
        assert_eq!(rows["more"], true);
        let next = read(dir.path(), &["--start", "2"])?;
        assert_eq!(next["rows"], json!([["A\nB", "78,342.00"]]));
        assert_eq!(next["more"], false);
    }
    Ok(())
}

#[test]
fn ambiguity_and_custom_delimiters() -> Result<()> {
    let dir = stage("csv", b"label;price,note\nunit;123,000\n")?;
    let raw = read(dir.path(), &[])?;
    assert!(raw["warning"].is_string());
    assert_eq!(raw["rows"][1], "unit;123,000");
    assert_eq!(
        read(dir.path(), &["--delimiter", ";"])?["rows"][1],
        json!(["unit", "123,000"])
    );
    let dir = stage("txt", b"desk~lots|SAMPLE^17\n")?;
    assert_eq!(
        read(dir.path(), &["--delimiter", "^"])?["rows"][0],
        json!(["desk~lots|SAMPLE", "17"])
    );
    Ok(())
}

#[test]
fn list_verification_limits_and_raw_json() -> Result<()> {
    let dir = stage("json", br#"{"amount":123456789123456789.007}"#)?;
    let path = dir.path();
    let list = execute(path, &["documents".into(), "list".into()])?;
    assert_eq!(list[0]["file"], "source-1.json");
    assert!(list[0].get("sha256").is_none());
    assert!(
        read(path, &[])?["rows"][1]
            .as_str()
            .unwrap()
            .contains("123456789123456789.007")
    );
    for args in [
        &["--start", "0"][..],
        &["--limit", "201"],
        &["--page", "2001"],
        &["--ocr"],
        &["--raw", "--delimiter", ";"],
        &["--delimiter", "bad"],
    ] {
        assert!(read(path, args).is_err(), "{args:?}");
    }
    let file = path.join("source-1.json");
    let length = fs::metadata(&file)?.len();
    fs::write(&file, vec![b' '; length as usize])?;
    assert!(read(path, &["--raw"]).is_err());
    let dir = stage("json", b"{broken")?;
    assert!(read(dir.path(), &[]).is_err());
    assert_eq!(read(dir.path(), &["--raw"])?["rows"][0], "{broken");
    let dir = stage("txt", &vec![b'A'; MAX_TEXT + 1])?;
    assert!(read(dir.path(), &[]).is_err());
    Ok(())
}

#[test]
fn rejects_truncated_workbooks_and_text_modes_on_binary_files() -> Result<()> {
    for len in 4..50 {
        let mut bytes = b"PK\x03\x04".to_vec();
        bytes.resize(len, 0);
        let dir = stage("xlsx", &bytes)?;
        assert!(read(dir.path(), &[]).is_err());
    }
    let dir = stage("pdf", b"%PDF-test")?;
    assert!(read(dir.path(), &["--raw"]).is_err());
    Ok(())
}

#[test]
#[ignore = "requires the synthetic workbooks from tests/private_files_fixture.py"]
fn synthetic_workbook() -> Result<()> {
    let root = std::env::var("EDGEFORAGER_FILE_FIXTURES")?;
    let book = fs::read(Path::new(&root).join("b.xlsx"))?;
    let dir = stage("xlsx", &book)?;
    let receipt = table(dir.path(), "portfolio", &[])?;
    assert!(receipt["snapshot"].is_null());
    assert_eq!(receipt["source_sha256"], crate::digest(&book));
    let info = table(dir.path(), "inspect", &[])?;
    assert_eq!(info["tables"][1]["first_row"], 3);
    assert_eq!(info["tables"][1]["visibility"], "hidden");
    assert!(table(dir.path(), "query", &["--select", "A"]).is_err());
    let q = table(
        dir.path(),
        "query",
        &["--sheet", "History", "--select", "A,C"],
    )?;
    assert_eq!(q["rows"], json!([[3, [null, -17.25]]]));
    let groups = table(
        dir.path(),
        "query",
        &["--sheet", "Balances", "--count-by", "A", "--sign", "C"],
    )?;
    assert_eq!(groups["groups"][0]["unknown"], 1);
    let main = read(dir.path(), &[])?;
    assert_eq!(main["sheets"], json!(["Balances", "History"]));
    assert_eq!(main["rows"], json!([["Cash", 413, "=1+2"]]));
    let sheet = read(dir.path(), &["--sheet", "History", "--start", "3"])?;
    assert_eq!(sheet["visibility"], "hidden");
    assert_eq!(
        sheet["rows"],
        json!([[null, "2026-12-30 09:15:00", -17.25]])
    );
    assert!(read(dir.path(), &["--sheet", "Unknown"]).is_err());
    Ok(())
}

fn table(dir: &Path, action: &str, args: &[&str]) -> Result<Value> {
    execute(
        dir,
        &["documents", action, "1"]
            .into_iter()
            .chain(args.iter().copied())
            .map(String::from)
            .collect::<Vec<_>>(),
    )
}

#[test]
fn filtered_pages_preserve_source_coordinates_and_omit_unselected_data() -> Result<()> {
    let dir = stage(
        "csv",
        b"Type,Asset,Size,Id\nspot,A,1,private\nother,B,2,private\nspot,C,3,private\n",
    )?;
    let info = table(dir.path(), "inspect", &[])?;
    assert_eq!(
        info["header_candidate"],
        json!({"A":"Type","B":"Asset","C":"Size","D":"Id"})
    );
    assert_eq!(info["nonempty_rows"], 4);
    assert!(!info.to_string().contains("private"));
    let first = table(
        dir.path(),
        "query",
        &["--select", "C,B", "--filter", "A=spot", "--limit", "1"],
    )?;
    assert_eq!(first["rows"], json!([[2, ["1", "A"]]]));
    assert_eq!(first["next_start"], 4);
    assert_eq!(first["more"], true);
    assert!(first.get("matched").is_none());
    assert!(!first.to_string().contains("private"));
    let last = table(
        dir.path(),
        "query",
        &["--select", "B", "--filter", "A=spot", "--start", "4"],
    )?;
    assert_eq!(last["rows"], json!([[4, ["C"]]]));
    assert_eq!(last["more"], false);
    for args in [
        &["--select", "ZZ"][..],
        &["--select", "A", "--filter", "Q=bad"],
        &["--count-by", "A", "--select", "B"],
        &["--sign", "C"],
        &["--select", "A", "--raw"],
        &[],
    ] {
        assert!(table(dir.path(), "query", args).is_err(), "{args:?}");
    }
    fs::write(dir.path().join("source-1.csv"), b"changed")?;
    assert!(table(dir.path(), "inspect", &[]).is_err());
    assert!(table(dir.path(), "query", &["--select", "A"]).is_err());
    Ok(())
}

#[test]
fn counts_scan_beyond_a_page_and_keep_unknown_values_separate() -> Result<()> {
    let mut input = String::from("Kind\tQty\n");
    input.push_str(&"item\t1\n".repeat(230));
    input.push_str("item\t-1e-999\nitem\t-0.00\nitem\t=1+2\nitem\t\nother\t+12\n");
    let dir = stage("tsv", input.as_bytes())?;
    let q = table(
        dir.path(),
        "query",
        &["--start", "2", "--count-by", "A", "--sign", "B"],
    )?;
    assert_eq!(q["matched"], 235);
    assert_eq!(
        q["groups"][0],
        json!({"value":"item","positive":230,"negative":1,"zero":1,"missing":1,"unknown":1,"count":234,"first_row":2,"last_row":235})
    );
    assert_eq!(q["groups"][1]["positive"], 1);
    let many = (0..33).map(|i| format!("{i},record\n")).collect::<String>();
    let dir = stage("csv", many.as_bytes())?;
    assert!(table(dir.path(), "query", &["--count-by", "A"]).is_err());
    Ok(())
}

#[test]
fn wide_tables_allow_small_projections_and_never_return_partial_totals() -> Result<()> {
    let large = "x".repeat(2200);
    let csv = format!("label,data\none,{large}\ntwo,{large}\n");
    let dir = stage("csv", csv.as_bytes())?;
    let page = table(dir.path(), "query", &["--select", "B", "--start", "2"])?;
    assert!(serde_json::to_vec(&page)?.len() <= 4096);
    assert_eq!(page["next_start"], 3);
    assert!(table(dir.path(), "query", &["--count-by", "B"]).is_err());
    let small = table(dir.path(), "query", &["--select", "A", "--start", "2"])?;
    assert_eq!(small["matched"], 2);
    assert!(!small.to_string().contains(&large));
    Ok(())
}
