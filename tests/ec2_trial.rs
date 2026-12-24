//! Exercise the real laptop script and remote Rust check using local command stubs.
#![cfg(target_os = "linux")]
use anyhow::{Result, ensure};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};
struct Trial(tempfile::TempDir);
impl Trial {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::create_dir_all(root.join("deploy/ec2"))?;
        fs::copy("deploy/ec2/trial.sh", root.join("deploy/ec2/trial.sh"))?;
        let tool = |name: &str, script: &str| -> Result<()> {
            let file = root.join(name);
            fs::write(&file, format!("#!/bin/bash\n{script}\n"))?;
            fs::set_permissions(file, fs::Permissions::from_mode(0o700))?;
            Ok(())
        };
        tool(
            "aws",
            r#"test "$1" = ec2-instance-connect || exit 10
echo True"#,
        )?;
        tool(
            "ssh",
            r#"test "${!#}" = 'cd ~/edgeforager && ./edgeforager trial-verified' || exit 11
exec "$REMOTE_BIN" trial-verified"#,
        )?;
        tool("session-manager-plugin", "exit 12")?;
        tool(
            "edgeforager",
            r#"case "$*" in
  "alerts status") echo '{"configured":true,"authorized":true}' ;;
  "alerts test") echo accepted >> "$HOME/messages" ;;
  *) exit 13 ;;
esac"#,
        )?;
        let state = root.join("state");
        fs::create_dir(&state)?;
        fs::write(
            state.join("host"),
            r#"{"instance":"i-abc123","zone":"eu-west-1a"}"#,
        )?;
        fs::write(state.join("key"), "")?;
        Ok(Self(tmp))
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn invoke(&self, args: &[&str]) -> Result<Output> {
        let root = self.root();
        Ok(Command::new(root.join("deploy/ec2/trial.sh"))
            .env_clear()
            .env("HOME", root)
            .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
            .env("EDGEFORAGER_TRIAL_DIR", root.join("state"))
            .env("REMOTE_BIN", env!("CARGO_BIN_EXE_edgeforager"))
            .args(args)
            .output()?)
    }
}
#[test]
fn phone_test_needs_verified_scan_and_never_retries() -> Result<()> {
    let trial = Trial::new()?;
    let messages = trial.root().join("messages");
    let phone = || trial.invoke(&["phone-test"]);
    let missing = phone()?;
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr)
            .contains("Complete a verified live Ergo scan first."),
        "{missing:?}"
    );
    assert!(!messages.exists());
    let dir = trial.root().join(".edgeforager/state/cards");
    fs::create_dir_all(&dir)?;
    let card = dir.join("test.json");
    let mut data = json!({"source_mode":"live-openshell-a","sandbox_checks_matched":true,
        "runtime":{"model_id":"bedrock-ergo","fallback_used":false}});
    for (key, bad) in [
        ("/runtime/fallback_used", json!(true)),
        ("/runtime/model_id", json!("other")),
        ("/source_mode", json!("archive")),
        ("/sandbox_checks_matched", json!(false)),
    ] {
        let old = data.pointer(key).unwrap().clone();
        *data.pointer_mut(key).unwrap() = bad;
        fs::write(&card, data.to_string())?;
        assert!(!phone()?.status.success());
        assert!(!messages.exists());
        *data.pointer_mut(key).unwrap() = old;
    }
    fs::write(card, data.to_string())?;
    let out = phone()?;
    ensure!(out.status.success(), "{out:?}");
    assert!(!phone()?.status.success());
    assert_eq!(fs::read_to_string(messages)?, "accepted\n");
    Ok(())
}
#[test]
fn package_mismatch_stops_before_launch() -> Result<()> {
    let trial = Trial::new()?;
    let archive = trial.root().join("test.tar.gz");
    fs::write(&archive, "invalid")?;
    fs::write(trial.root().join("test.tar.gz.sha256"), "bad")?;
    let out = trial.invoke(&["start", "test", archive.to_str().unwrap()])?;
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("checksum mismatch"));
    assert!(!trial.root().join("state/request").exists());
    Ok(())
}
