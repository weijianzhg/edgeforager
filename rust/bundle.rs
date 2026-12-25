//! Keep a standalone analyst's policies and data private to this invocation.
//! A running scan keeps the same version of every resource across upgrades.
use anyhow::Result;
use std::{fs, path::PathBuf, sync::OnceLock};

pub(super) static ROOT: OnceLock<PathBuf> = OnceLock::new();

pub(super) fn unpack() -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new().prefix("edgeforager-").tempdir()?;
    // Archive lookup also checks ../dex-lab. Keep that inside our private dir.
    let root = dir.path().join("app");
    fs::create_dir_all(root.join("config/replay"))?;
    fs::create_dir(root.join("policies"))?;
    macro_rules! unpack {
        ($($path:literal),+ $(,)?) => {
            $(fs::write(root.join($path), include_bytes!(concat!("../", $path)))?;)+
        };
    }
    unpack!(
        "config/models.json",
        "config/sources.json",
        "config/dex-calibration.json",
        "config/replay/quotes.jsonl",
        "config/replay/follow.jsonl",
        "policies/collector.yaml",
        "policies/agent.yaml",
    );
    ROOT.set(root).expect("Initialize analyst resources once");
    Ok(dir)
}
