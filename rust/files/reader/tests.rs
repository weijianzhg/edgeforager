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
