#![cfg(analyst_host)]
use anyhow::Result;
use serde_json::Value;
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

fn cli(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
    cmd.env("EDGEFORAGER_HOME", home)
        .env("EDGEFORAGER_ROOT", env!("CARGO_MANIFEST_DIR"));
    cmd
}
fn files(home: &Path, args: &[&str]) -> Value {
    let result = cli(home).arg("files").args(args).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn folder_mirrors_changes_and_fails_closed_on_replacement() -> Result<()> {
    let root = tempfile::tempdir()?;
    let home = &root.path().join("profile");
    let dir = root.path().join("folder");
    fs::create_dir_all(dir.join("subfolder"))?;
    let csv = dir.join("sample.csv");
    fs::write(&csv, "x\n1\n")?;
    fs::write(dir.join("subfolder/excluded.csv"), "nested")?;
    fs::write(dir.join(".hidden.csv"), "sensitive")?;
    fs::write(dir.join("excluded.exe"), "binary")?;
    let outside = root.path().join("outside.txt");
    fs::write(&outside, "private")?;
    symlink(&outside, dir.join("symlink.txt"))?;
    let original = files(home, &["sync", dir.to_str().unwrap()]);
    assert_eq!(original["files"].as_array().unwrap().len(), 1);
    assert_eq!(original, files(home, &["sync"]));
    fs::write(&csv, "x\n2\n")?;
    let refreshed = files(home, &["sync"]);
    assert_ne!(original, refreshed);
    assert_eq!(
        files(home, &["list", "--history"])["files"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fs::write(dir.join("bad.jpg"), "wrong")?;
    fs::write(&csv, "x\n3\n")?;
    assert!(!cli(home).args(["files", "sync"]).output()?.status.success());
    assert_eq!(files(home, &["list"]), refreshed);
    fs::remove_file(dir.join("bad.jpg"))?;
    fs::hard_link(&outside, dir.join("hardlink.txt"))?;
    assert!(!cli(home).args(["files", "sync"]).output()?.status.success());
    fs::remove_file(dir.join("hardlink.txt"))?;
    fs::remove_file(&csv)?;
    assert!(
        files(home, &["sync"])["files"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    fs::rename(&dir, root.path().join("old"))?;
    fs::create_dir(&dir)?;
    fs::write(dir.join("wrong.txt"), "wrong folder")?;
    assert!(!cli(home).args(["files", "sync"]).output()?.status.success());
    files(home, &["add", outside.to_str().unwrap()]);
    let left = files(home, &["disconnect"]);
    assert_eq!(left["linked"], false);
    assert_eq!(left["files"][0]["name"], "outside.txt");
    assert_eq!(fs::read_to_string(&outside)?, "private");
    Ok(())
}

#[test]
fn auto_sync_precedes_study_and_does_not_enter_holdouts_or_oms() -> Result<()> {
    let root = tempfile::tempdir()?;
    let home = &root.path().join("profile");
    let folder = root.path().join("inbox");
    fs::create_dir(&folder)?;
    files(home, &["sync", folder.to_str().unwrap()]);
    fs::write(folder.join("latest.csv"), "quantity\n43")?;
    let fail = cli(home)
        .args([
            "research",
            "--files",
            "all",
            "--as-of",
            "2026-01-01T00:00:00Z",
        ])
        .output()?;
    assert_eq!(fail.status.code(), Some(2));
    assert!(
        files(home, &["list"])["files"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let offline = cli(home)
        .args(["research", "--files", "all", "--model", "nonexistent"])
        .output()?;
    assert!(!offline.status.success());
    assert_eq!(files(home, &["list"])["files"][0]["name"], "latest.csv");
    assert!(!home.join("private_oms").exists());
    Ok(())
}

#[test]
fn loopback_model_needs_explicit_permission_even_for_text() -> Result<()> {
    let root = tempfile::tempdir()?;
    let home = &root.path().join("home");
    let file = root.path().join("a.md");
    fs::write(&file, "Synthetic test")?;
    files(home, &["add", file.to_str().unwrap()]);
    let models = serde_json::json!({"desk":{"role":"chat","backend":"external-openai","alias":"test","base_url":"http://127.0.0.1:18807","display_name":"test","context_window":32768}});
    fs::write(home.join("models.local.json"), models.to_string())?;
    let denied = cli(home)
        .args(["research", "--files", "all", "--model", "desk"])
        .output()?;
    assert!(!denied.status.success());
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("--trust-local-endpoint"),
        "{denied:?}"
    );
    Ok(())
}
