#![cfg(analyst_host)]
//! Exercise the desktop launcher without a window manager or a real browser.
mod common;

use anyhow::Result;
use common::{DashboardHarness, wait_until, write_executable};
use std::{fs, path::Path, process::Command, time::Duration};

fn launch(home: &Path, viewer: &str, port: u16) -> Result<std::process::Output> {
    write_executable(&home.join("python3"), viewer)?;
    Ok(Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env("HOME", home)
        .env("EDGEFORAGER_HOME", home)
        .env("PATH", home)
        .args(["mo", "--port", &port.to_string()])
        .output()?)
}

#[test]
fn reports_window_startup_failure() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = launch(dir.path(), "#!/bin/sh\nexit 1\n", 18895)?;
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Mo could not open"));
    Ok(())
}

#[test]
fn controls_work_after_launcher_exits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let state = home.join("state");
    fs::create_dir(&state)?;
    fs::write(home.join("profile.json"), "{}")?;
    let lock = fs::File::create(state.join("watch.lock"))?;
    lock.lock()?;
    let out = launch(
        home,
        r#"#!/bin/sh
set -eu
echo ready
read -r status
echo "$status" > "$HOME/initial"
i=0
while [ ! -f "$HOME/click" ]; do
    i=$((i+1))
    [ "$i" -lt 100 ] || exit 1
    /bin/sleep 0.05
done
echo pause
read -r status
echo "$status" > "$HOME/paused"
echo pause
read -r status
echo "$status" > "$HOME/stale"
echo resume
read -r status
echo "$status" > "$HOME/resumed"
echo done > "$HOME/done"
"#,
        18895,
    )?;
    assert!(out.status.success());
    fs::write(home.join("click"), "")?;
    wait_until(Duration::from_secs(5), || home.join("done").exists());
    let read = |name| -> Result<serde_json::Value> {
        Ok(serde_json::from_slice(&fs::read(home.join(name))?)?)
    };
    assert_eq!(read("initial")?["action"], "pause");
    assert_eq!(read("paused")?["action"], "resume");
    assert_eq!(read("stale")?["reply"], "Check dashboard");
    assert_eq!(read("resumed")?["action"], "pause");
    assert_eq!(read("state/research-mode.json")?, "enabled");
    Ok(())
}

#[test]
fn opens_existing_local_dashboard_on_requested_port() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let dash = DashboardHarness::spawn(home, home)?;
    let port = dash.url.rsplit_once(':').unwrap().1.parse()?;
    for opener in ["xdg-open", "open"] {
        write_executable(
            &home.join(opener),
            "#!/bin/sh\necho \"$1\" > \"$HOME/url\"\n",
        )?;
    }
    let out = launch(
        home,
        r#"#!/bin/sh
set -eu
echo ready
read -r status
echo dashboard
read -r response
echo "$response" > "$HOME/reply"
"#,
        port,
    )?;
    assert!(out.status.success());
    wait_until(Duration::from_secs(8), || home.join("reply").exists());
    assert_eq!(
        fs::read_to_string(home.join("url"))?.trim(),
        format!("{}/", dash.url)
    );
    Ok(())
}
