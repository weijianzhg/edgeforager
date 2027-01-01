#[cfg(analyst_host)]
mod activity;
#[cfg(analyst_host)]
mod analyst;
#[cfg(analyst_host)]
mod attention;
mod base;
#[cfg(analyst_host)]
mod bundle;
#[cfg_attr(not(analyst_host), allow(dead_code))]
mod calendar;
mod cli;
#[cfg(analyst_host)]
mod collection;
#[cfg(analyst_host)]
mod control;
#[cfg(analyst_host)]
mod dashboard;
#[cfg(analyst_host)]
mod decisions;
mod demo;
#[cfg(analyst_host)]
mod doctor;
#[cfg_attr(not(analyst_host), allow(dead_code))]
mod evidence;
mod feed;
#[cfg(analyst_host)]
mod files;
#[cfg(analyst_host)]
mod insights;
mod live;
#[cfg(analyst_host)]
mod mandates;
#[cfg(analyst_host)]
mod market_insights;
#[cfg(analyst_host)]
mod mo;
mod movements;
#[cfg_attr(not(analyst_host), allow(dead_code))]
mod plan;
mod public_text;
#[cfg(analyst_host)]
mod recovery;
#[cfg_attr(not(analyst_host), allow(dead_code))]
mod research;
#[cfg(analyst_host)]
mod scan;
#[cfg(analyst_host)]
mod snapshots;
mod sources;
#[cfg_attr(not(analyst_host), allow(dead_code))]
mod starter;
mod system;
#[cfg(analyst_host)]
mod team;
#[cfg(analyst_host)]
mod templates;
#[cfg(analyst_host)]
mod verify;
mod warehouse;
#[cfg(analyst_host)]
mod wizard;
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

fn main() -> Result<std::process::ExitCode> {
    use std::process::ExitCode;
    match run() {
        Ok(()) => Ok(ExitCode::SUCCESS),
        // Keep the installer's nonzero status without presenting Quit as a crash.
        #[cfg(analyst_host)]
        Err(error) if error.is::<wizard::SetupCancelled>() => {
            eprintln!("  ╰─ {error}");
            Ok(ExitCode::FAILURE)
        }
        Err(error) => Err(error),
    }
}

#[cfg(not(analyst_host))]
fn run() -> Result<()> {
    cli::run()
}

#[cfg(analyst_host)]
const TIMEOUT: &str = if cfg!(target_os = "macos") {
    "gtimeout"
} else {
    "timeout"
};

fn root() -> PathBuf {
    #[cfg(analyst_host)]
    if let Some(root) = bundle::ROOT.get() {
        return root.clone();
    }
    env::var_os("EDGEFORAGER_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}
fn home() -> PathBuf {
    #[cfg(analyst_host)]
    let base = PathBuf::from(env::var_os("HOME").expect("HOME required"));
    #[cfg(not(analyst_host))]
    let base = env::home_dir().expect("Cannot locate the user home directory");
    if let Ok(value) = env::var("EDGEFORAGER_HOME")
        && !value.is_empty()
    {
        if let Some(rest) = value.strip_prefix("~/") {
            return base.join(rest);
        }
        return value.into();
    }
    base.join(".edgeforager")
}
fn state() -> PathBuf {
    home().join("state")
}
#[cfg(analyst_host)]
fn guest_binary() -> Result<tempfile::TempPath> {
    // Pin this invocation's inode. A rebuild can replace target/release/edgeforager
    // while a watcher is running. Uploading the replacement would mix versions.
    let mut file = tempfile::Builder::new()
        .prefix("edgeforager-guest-")
        .tempfile()?;
    #[cfg(target_os = "linux")]
    std::io::copy(&mut fs::File::open("/proc/self/exe")?, &mut file)?;
    // OpenShell on Apple silicon runs ARM64 Linux containers. Embed the
    // matching guest so a later upgrade cannot change a running scan.
    #[cfg(target_os = "macos")]
    file.write_all(include_bytes!(env!(
        "EDGEFORAGER_GUEST_BIN",
        "Use ./install.sh --analyst to build the Linux sandbox worker first"
    )))?;
    Ok(file.into_temp_path())
}
#[cfg(all(test, analyst_host, target_os = "macos"))]
#[test]
fn mac_sandbox_uses_the_embedded_linux_worker() -> Result<()> {
    let worker = guest_binary()?;
    let data = fs::read(&worker)?;
    assert!(data.starts_with(b"\x7fELF"));
    assert_eq!(
        digest(data),
        digest(fs::read(env!("EDGEFORAGER_GUEST_BIN"))?)
    );
    Ok(())
}

pub(crate) fn strval(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}

pub(crate) fn number(v: &V) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}
pub(crate) fn rows(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn digest(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data))
}
// Windows PowerShell 5.1 writes a UTF-8 BOM with Set-Content -Encoding UTF8.
// Accept it in user-supplied files without changing internal or network JSON.
fn read_input_json<T: serde::de::DeserializeOwned>(path: impl AsRef<Path>) -> Result<T> {
    use std::io::BufRead;
    let path = path.as_ref();
    let mut reader = std::io::BufReader::new(
        fs::File::open(path).with_context(|| format!("Opening {}", path.display()))?,
    );
    if reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
        reader.consume(3);
    }
    serde_json::from_reader(reader).with_context(|| format!("Reading {}", path.display()))
}
fn read_json(path: impl AsRef<Path>) -> Result<V> {
    let path = path.as_ref();
    serde_json::from_reader(std::io::BufReader::new(
        fs::File::open(path).with_context(|| format!("Opening {}", path.display()))?,
    ))
    .with_context(|| format!("Reading {}", path.display()))
}
fn save_json(path: impl AsRef<Path>, v: &V) -> Result<()> {
    let path = path.as_ref();
    let dir = path.parent().context("Missing parent directory")?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, v)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
#[cfg_attr(not(analyst_host), allow(dead_code))]
fn profile() -> Result<V> {
    let mut p = read_json(home().join("profile.json")).context("Run ./edgeforager setup first")?;
    ensure!(p.is_object(), "Expected profile object");
    for (k, v) in [
        ("interests", json!(["crypto"])),
        ("venues", json!([])),
        ("active_chat_model", json!("inkling-2-mini")),
        ("portfolio", json!({})),
        ("notifications", json!({"mode":"local"})),
    ] {
        if p.get(k).is_none() {
            p[k] = v;
        }
    }
    ensure!(p["portfolio"].is_object(), "Expected portfolio object");
    if p["portfolio"].get("holdings").is_none() {
        p["portfolio"]["holdings"] = json!({});
    }
    Ok(p)
}
#[cfg(analyst_host)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(analyst_host)]
static STOP: AtomicBool = AtomicBool::new(false);
#[cfg(analyst_host)]
fn stopping() -> bool {
    STOP.load(Ordering::Relaxed) || control::cancelled()
}
#[cfg(analyst_host)]
fn db_open(path: impl AsRef<Path>) -> Result<rusqlite::Connection> {
    let db = rusqlite::Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    Ok(db)
}
fn db_open_readonly(path: impl AsRef<Path>) -> Result<rusqlite::Connection> {
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(db)
}
#[cfg(analyst_host)]
fn run() -> Result<()> {
    init_tls();
    // Each new profile directory, ledger and child inherits owner-only permissions.
    // SAFETY: umask is a process-wide POSIX syscall with no memory preconditions; called once at startup before spawning threads.
    unsafe {
        libc::umask(0o077);
    }
    let args = env::args().skip(1).collect::<Vec<_>>();
    // Return only an exit status to the laptop. Card contents stay on the trial host.
    if args == ["trial-verified"] {
        match std::fs::read_dir(state().join("cards")) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    if !entry.file_type()?.is_file()
                        || entry.path().extension().is_none_or(|ext| ext != "json")
                    {
                        continue;
                    }
                    let card = read_json(entry.path())
                        .map_err(|_| anyhow::anyhow!("Unreadable trial card"))?;
                    if card["source_mode"] == "live-openshell-a"
                        && card["sandbox_checks_matched"] == true
                        && card["runtime"]["model_id"] == "bedrock-ergo"
                        && card["runtime"]["fallback_used"] == false
                    {
                        return Ok(());
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        anyhow::bail!("Complete a verified live Ergo scan first.");
    }
    if args.first().is_some_and(|v| v == "agent-worker") {
        return analyst::worker(&args[1..]);
    }
    if args.first().is_some_and(|v| {
        v == "public-worker" || v == "metal-worker" || v == "event-worker" || v == "depth-worker"
    }) {
        let id = args.get(1).context("Missing capture ID")?;
        ensure!(
            id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid capture ID"
        );
        let input = read_json("/sandbox/workspace/plan.json")?;
        if args[0] == "depth-worker" {
            println!(
                "{}",
                feed::EventClient::new(&|| true)?
                    .depth(&serde_json::from_value::<Vec<String>>(input)?, id)?
            );
            return Ok(());
        }
        let p: plan::Plan = serde_json::from_value(input)?;
        println!("{}", feed::worker(&p, id, args[0] == "metal-worker")?);
        return Ok(());
    }
    if matches!(
        args.first().map(String::as_str),
        Some(
            "doctor"
                | "models"
                | "validate"
                | "run"
                | "watch"
                | "verify"
                | "collect"
                | "research"
                | "swarm"
        )
    ) {
        ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed))?;
    }
    cli::run()
}
#[cfg(analyst_host)]
fn init_tls() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        #[cfg(target_os = "linux")]
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        #[cfg(target_os = "macos")]
        let provider = rustls::crypto::ring::default_provider();
        provider.install_default().expect("Install Rustls provider");
    });
}
#[cfg(all(test, analyst_host))]
mod db_tests {
    use super::*;
    #[test]
    fn db_open_enables_wal_and_busy_timeout() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.sqlite3");
        let db = db_open(&path)?;
        let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        let timeout: i64 = db.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        assert_eq!(mode.to_ascii_lowercase(), "wal");
        assert_eq!(timeout, 5000);
        let ro = db_open_readonly(&path)?;
        let ro_timeout: i64 = ro.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        assert_eq!(ro_timeout, 5000);
        Ok(())
    }
}
