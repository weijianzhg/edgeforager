#![cfg(analyst_host)]
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};

fn run(home: &Path, args: &[&str], success: bool) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env_clear()
        .env("HOME", home.parent().unwrap())
        .env("EDGEFORAGER_HOME", home)
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.success(), success, "{args:?} {out:?}");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!text.contains("CANARY"));
    text
}

fn read(path: impl AsRef<Path>) -> V {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn a_restored_profile_can_preview_watches_read_research_and_query_committed_wal_rows() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("active");
    let recovered = dir.path().join("restored 'profile'");
    let backup = dir.path().join("portable");
    run(&home, &["setup", "--non-interactive"], true);
    let watch = run(&home, &["watch", "--dry-run"], true);
    let original = home.join("profile.json");
    let mut p = read(&original);
    p["notifications"] = json!({"mode":"telegram-bot","pairing":"CANARY","target":"CANARY"});
    p["endpoint"] = json!({"api_key":"CANARY"});
    p["portfolio"]["secret"] = json!("CANARY");
    let original_bytes = p.to_string();
    fs::write(&original, &original_bytes)?;
    for name in [
        "telegram-bot.json",
        "alert-code.json",
        "models.local.json",
        "gpu-model.json",
        "weights.gguf",
        "state/alerts.sqlite3",
    ] {
        fs::write(home.join(name), "CANARY")?;
    }
    fs::create_dir_all(home.join("sources"))?;
    fs::write(home.join("sources/providers.json"), r#"["fred"]"#)?;
    let panel = "state/research/study-panel";
    fs::create_dir_all(home.join(panel))?;
    let observations = "state/research/study-panel/observations.json";
    fs::write(
        home.join(observations),
        r#"[{"entry":1796084100,"price":100.0,"later":99.0,"signal":0.4}]"#,
    )?;
    fs::write(home.join(panel).join("unrelated.json"), "CANARY")?;
    let path = "state/cards/card-abc.json";
    fs::write(home.join(path), json!({
        "card_id":"card-abc","snapshot_id":"quote-123","mandate_id":"tech","mandate_revision":"r1",
        "strategy_id":"watch","source_mode":"live-openshell-a","asset_class":"stocks",
        "created_utc":"2026-01-02T12:01:00Z","observed_utc":"2026-01-02T12:00:00Z","verdict":"REVIEW",
        "alpha_metrics":{"instrument":"CRWV (CoreWeave)","ranked_universe":[{"symbol":"CRWV","price":52.015}]}
    }).to_string())?;
    fs::create_dir(home.join("state/delivery"))?;
    fs::write(
        home.join("state/delivery/card-abc.json"),
        json!({
            "card_id":"card-abc","checked_utc":"2026-01-02T12:02:00Z","reason":"sent","sent":true
        })
        .to_string(),
    )?;
    run(
        &home,
        &[
            "validate",
            "--offline",
            "--idea",
            "config/ideas/small-gap.json",
            "--holdout-from",
            "2026-12-05T00:45:00Z",
            "--as-of",
            "2026-12-05T00:47:00Z",
        ],
        true,
    );
    run(&home, &["warehouse", "status"], true);
    let writer = Connection::open(home.join("state/warehouse.sqlite3"))?;
    writer.execute_batch(
        "PRAGMA journal_mode=WAL;
        CREATE TABLE ignored(secret TEXT);
        INSERT INTO ignored VALUES ('CANARY');
        INSERT INTO instruments(instrument_id,asset_class,venue,symbol,first_seen_ts)
            VALUES ('example','stocks','test','TEST',1);
        INSERT INTO documents(doc_type,source,external_id,published_ts,seen_ts,sha256,title,body)
            VALUES ('news','test','one',1,2,'abcd','Quarterly','report');",
    )?;
    run(
        &home,
        &["backup", "--output", backup.to_str().unwrap()],
        true,
    );
    let data = backup.join("data");
    assert_eq!(fs::metadata(&backup)?.permissions().mode() & 0o077, 0);
    assert_eq!(
        fs::metadata(data.join("profile.json"))?
            .permissions()
            .mode()
            & 0o077,
        0
    );
    for name in [
        "telegram-bot.json",
        "alert-code.json",
        "models.local.json",
        "gpu-model.json",
        "weights.gguf",
        "state/alerts.sqlite3",
    ] {
        assert!(!data.join(name).exists());
    }
    assert!(!fs::read_to_string(data.join("profile.json"))?.contains("CANARY"));
    assert!(
        !String::from_utf8_lossy(&fs::read(data.join("state/warehouse.sqlite3"))?)
            .contains("CANARY")
    );
    assert_eq!(
        read(data.join("profile.json"))["notifications"],
        json!({"mode":"local"})
    );
    let out = run(
        &home,
        &[
            "restore",
            backup.to_str().unwrap(),
            "--to",
            recovered.to_str().unwrap(),
        ],
        true,
    );
    assert!(out.contains("export EDGEFORAGER_HOME="));
    assert_eq!(fs::read_to_string(&original)?, original_bytes);
    assert_eq!(read(recovered.join("state/research-mode.json")), "stopped");
    assert_eq!(read(home.join(path)), read(recovered.join(path)));
    assert_eq!(
        fs::read(home.join(observations))?,
        fs::read(recovered.join(observations))?
    );
    assert!(!recovered.join(panel).join("unrelated.json").exists());
    assert_eq!(
        read(recovered.join("sources/providers.json")),
        json!(["fred"])
    );
    run(&recovered, &["sources", "setup"], true);
    let why: V = serde_json::from_str(&run(&recovered, &["why", "CRWV", "--json"], true))?;
    assert_eq!(why["delivery"]["state"], "sent");
    assert_eq!(why["evidence"]["price"], 52.015);
    let prior = fs::read_dir(home.join("state/validations"))?
        .next()
        .unwrap()?;
    assert_eq!(
        read(prior.path()),
        read(recovered.join("state/validations").join(prior.file_name()))
    );
    assert_eq!(watch, run(&recovered, &["watch", "--dry-run"], true));
    let status: V = serde_json::from_str(&run(&recovered, &["warehouse", "status"], true))?;
    assert_eq!(status["counts"]["instruments"], 1);
    let restored = Connection::open(recovered.join("state/warehouse.sqlite3"))?;
    assert_eq!(
        restored.query_row(
            "SELECT COUNT(*) FROM documents_fts WHERE documents_fts MATCH 'Quarterly'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    Ok(())
}

#[test]
fn active_workers_links_and_credentials_block_publication() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("active");
    run(&home, &["setup", "--non-interactive"], true);
    let target = dir.path().join("snapshot");
    let backup = || {
        run(
            &home,
            &["backup", "--output", target.to_str().unwrap()],
            false,
        )
    };
    let worker = File::create(home.join("state/research-workers.lock"))?;
    worker.lock_shared()?;
    assert!(backup().contains("busy"));
    drop(worker);
    let card = home.join("state/cards/card-test.json");
    symlink(home.join("profile.json"), &card)?;
    backup();
    fs::remove_file(&card)?;
    fs::hard_link(home.join("profile.json"), &card)?;
    backup();
    fs::remove_file(&card)?;
    fs::write(&card, r#"{"trace":{"apiKey":"CANARY"}}"#)?;
    assert!(backup().contains("Credential"));
    fs::write(&card, r#"{"body":"Bearer CANARY-example"}"#)?;
    backup();
    fs::write(&card, r#"{"nested":[{"x":{"api_key":"CANARY"},"x":0}]}"#)?;
    assert!(backup().contains("duplicate"));
    assert!(!target.exists());
    Ok(())
}

#[test]
fn corrupt_archives_manifest_traversal_and_destination_collisions_never_publish() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("active");
    run(&home, &["setup", "--non-interactive"], true);
    let target = dir.path().join("snapshot");
    let recovery = dir.path().join("new");
    let backup = ["backup", "--output", target.to_str().unwrap()];
    run(&home, &backup, true);
    run(&home, &backup, false);
    let failed = || {
        run(
            &home,
            &[
                "restore",
                target.to_str().unwrap(),
                "--to",
                recovery.to_str().unwrap(),
            ],
            false,
        )
    };
    fs::create_dir(&recovery)?;
    assert!(failed().contains("already exists"));
    fs::remove_dir(&recovery)?;
    symlink(dir.path().join("missing"), &recovery)?;
    failed();
    fs::remove_file(&recovery)?;
    let profile = target.join("data/profile.json");
    let original = fs::read(&profile)?;
    fs::write(&profile, "{}")?;
    assert!(failed().contains("Checksum mismatch"));
    fs::write(&profile, original)?;
    let manifest = target.join("manifest.json");
    let mut v = read(&manifest);
    v["files"]["../../outside"] = json!("tampered");
    let raw = v.to_string();
    fs::write(&manifest, &raw)?;
    assert!(failed().contains("manifest checksum"));
    fs::write(
        target.join("manifest.sha256"),
        hex::encode(Sha256::digest(raw)),
    )?;
    assert!(failed().contains("differ"));
    assert!(!dir.path().join("outside").exists());
    assert!(!recovery.exists());
    Ok(())
}

#[test]
fn rollback_selects_latest_and_never_changes_the_current_profile() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("active");
    run(&home, &["setup", "--non-interactive"], true);
    run(&home, &["backup"], true);
    let profile = home.join("profile.json");
    let mut p = read(&profile);
    p["owner_name"] = json!("Second");
    fs::write(&profile, p.to_string())?;
    run(&home, &["backup"], true);
    p["owner_name"] = json!("Current");
    fs::write(&profile, p.to_string())?;
    fs::create_dir(home.join("backups/zzz.efbackup"))?;
    run(&home, &["rollback"], true);
    let latest = fs::read_dir(dir.path())?
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("edgeforager-restored-")
        })
        .unwrap()
        .path();
    assert_eq!(read(latest.join("profile.json"))["owner_name"], "Second");
    assert_eq!(read(&profile)["owner_name"], "Current");
    Ok(())
}

#[test]
fn unknown_providers_and_duplicate_mandates_cannot_be_restored() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("active");
    run(&home, &["setup", "--non-interactive"], true);
    fs::create_dir_all(home.join("sources"))?;
    fs::write(home.join("sources/providers.json"), r#"["not-a-provider"]"#)?;
    assert!(run(&home, &["backup"], false).contains("Invalid provider settings"));
    fs::remove_file(home.join("sources/providers.json"))?;
    let path = home.join("mandates.json");
    let items = read(&path);
    fs::write(path, json!([items[0], items[0]]).to_string())?;
    assert!(run(&home, &["backup"], false).contains("Duplicate mandate ID"));
    Ok(())
}
