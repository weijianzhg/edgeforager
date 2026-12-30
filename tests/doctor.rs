#![cfg(analyst_host)]
mod common;
use anyhow::Result;
use common::{installed_analyst, write_executable};
use serde_json::{Value as V, json};
use std::{fs, path::Path, process::Command};

fn host(home: &Path) -> Result<Command> {
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin)?;
    for timeout in ["gtimeout", "timeout"] {
        write_executable(&bin.join(timeout), "#!/bin/sh\nshift 2\nexec \"$@\"\n")?;
    }
    write_executable(
        &bin.join("openshell"),
        r#"#!/bin/sh
echo "$*" >> "$HOME/probes"
case "$1 $2" in
  'status -o') echo '{"server":"https://127.0.0.1:17670","status":"connected"}' ;;
  'sandbox create')
    [ "$FAIL" != create ] || { echo PRIVATE-CANARY-mke2fs >&2; exit 1; }
    echo "$4" > "$HOME/name"
    if [ "$FAIL" = timeout ]; then exit 124; fi ;;
  'policy get')
    echo "{\"status\":\"effective\",\"sandbox\":\"$6\",\"policy\":{\"network_policies\":{\"public_market_feeds\":{}}}}" ;;
  'sandbox upload') [ "$6" = /sandbox/workspace/edgeforager ] ;;
  'sandbox exec')
    case "$6" in
      mkdir|chmod) ;;
      /sandbox/workspace/edgeforager)
        [ "$7" = --version ] && [ "$FAIL" != exec ] || exit 1
        echo "edgeforager $VERSION" ;;
      *) exit 2 ;;
    esac ;;
  'sandbox delete') read -r name < "$HOME/name"; [ "$name" = "$3" ] ;;
  *) exit 2 ;;
esac
"#,
    )?;
    installed_analyst(home)?;
    Ok(command(home))
}

fn command(home: &Path) -> Command {
    let bin = home.join(".local/bin");
    let mut cmd = Command::new(home.join(".local/share/edgeforager/edgeforager"));
    cmd.env_clear()
        .env("HOME", home)
        .env("PATH", &bin)
        .env("VERSION", env!("CARGO_PKG_VERSION"))
        .env("EDGEFORAGER_ROOT", home.join("no-checkout"))
        .current_dir(home);
    cmd
}

fn report(cmd: &mut Command, successful: bool) -> Result<V> {
    let out = cmd.output()?;
    assert_eq!(out.status.success(), successful, "{out:?}");
    assert!(!format!("{out:?}").contains("PRIVATE-CANARY"));
    let v: V = serde_json::from_slice(&out.stdout)?;
    assert_eq!(v["ok"], successful, "{v}");
    Ok(v)
}

fn check<'a>(report: &'a V, name: &str) -> &'a V {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap()
}

#[test]
fn connected_is_distinct_from_provisioned_and_the_probe_is_optional() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let mut cmd = host(home)?;
    cmd.args(["doctor", "--json"]);
    let v = report(&mut cmd, true)?;
    assert_eq!(check(&v, "gateway")["status"], "pass");
    assert_eq!(check(&v, "profile")["status"], "warn");
    assert_eq!(check(&v, "sandbox")["status"], "skip");
    let probes = home.join("probes");
    assert_eq!(fs::read_to_string(&probes)?.trim(), "status -o json");
    cmd.arg("--sandbox").env("FAIL", "create");
    let v = report(&mut cmd, false)?;
    assert_eq!(check(&v, "sandbox")["status"], "fail");
    #[cfg(target_os = "macos")]
    assert!(
        check(&v, "sandbox")["message"]
            .as_str()
            .unwrap()
            .contains("brew install e2fsprogs")
    );
    assert!(!fs::read_to_string(&probes)?.contains("delete"));
    cmd.env("FAIL", "exec");
    report(&mut cmd, false)?;
    assert_eq!(
        fs::read_to_string(&probes)?
            .matches("sandbox delete")
            .count(),
        1
    );
    cmd.env_remove("FAIL");
    assert_eq!(check(&report(&mut cmd, true)?, "sandbox")["status"], "pass");
    let log = fs::read_to_string(&probes)?;
    assert_eq!(log.matches("sandbox delete").count(), 2);
    assert!(!log.contains("plan.json"));
    cmd.env("FAIL", "timeout");
    report(&mut cmd, false)?;
    assert_eq!(
        fs::read_to_string(probes)?
            .matches("sandbox delete")
            .count(),
        3
    );
    assert!(!home.join(".edgeforager").exists());
    Ok(())
}

#[test]
fn checks_active_mandates_without_writing_or_disclosing_profile_data() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let status = host(home)?.args(["setup", "--non-interactive"]).output()?;
    assert!(status.status.success(), "{status:?}");
    let path = home.join(".edgeforager/profile.json");
    let mut p: V = serde_json::from_slice(&fs::read(&path)?)?;
    assert!(p["active_chat_model"].is_null());
    p["active_chat_model"] = json!("PRIVATE-CANARY-model");
    let original = p.to_string();
    fs::write(&path, &original)?;
    let mut cmd = command(home);
    cmd.args(["doctor", "--json"]);
    let v = report(&mut cmd, true)?;
    assert_eq!(check(&v, "model")["status"], "skip");
    assert_eq!(fs::read_to_string(&path)?, original);

    // An enabled Insights mandate must trigger a model check even if the
    // main research profile is paused and price alerts need no model.
    let roster = home.join(".edgeforager/mandates.json");
    let mut entries: V = serde_json::from_slice(&fs::read(&roster)?)?;
    entries[1]["enabled"] = json!(true);
    fs::write(roster, entries.to_string())?;
    let v = report(&mut cmd, false)?;
    assert_eq!(check(&v, "model")["status"], "fail");

    p["mandate_enabled"] = json!(true);
    p["notifications"] = json!({"mode":"PRIVATE-CANARY-channel"});
    fs::write(&path, p.to_string())?;
    let v = report(&mut cmd, false)?;
    assert_eq!(check(&v, "model")["status"], "fail");
    assert_eq!(check(&v, "notifications")["status"], "fail");
    fs::write(&path, "PRIVATE-CANARY-invalid-profile")?;
    let v = report(&mut cmd, false)?;
    assert_eq!(check(&v, "profile")["status"], "fail");
    Ok(())
}

#[test]
fn a_disconnected_gateway_prevents_sandbox_creation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut cmd = host(temp.path())?;
    write_executable(
        &temp.path().join(".local/bin/openshell"),
        "#!/bin/sh\n[ \"$1\" = status ] || : > \"$HOME/unexpected\"\necho '{\"status\":\"disconnected\"}'\n",
    )?;
    let v = report(cmd.args(["doctor", "--json", "--sandbox"]), false)?;
    assert_eq!(check(&v, "gateway")["status"], "fail");
    assert_eq!(check(&v, "sandbox")["status"], "skip");
    assert!(!temp.path().join("unexpected").exists());
    Ok(())
}

#[test]
fn plain_output_reports_missing_tools_and_an_unusable_profile_location() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let file = root.join("not-a-directory");
    fs::write(&file, "PRIVATE-CANARY")?;
    let out = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env_clear()
        .env("PATH", "")
        .env("HOME", root)
        .env("EDGEFORAGER_HOME", file)
        .current_dir(root)
        .arg("doctor")
        .output()?;
    assert!(!out.status.success());
    let output = String::from_utf8(out.stdout)?;
    assert!(output.contains("EDGEFORAGER_HOME") && output.contains("coreutils"));
    assert!(!output.contains("PRIVATE-CANARY"));
    Ok(())
}
