//! Prepare release assets and exercise the installers without credentials.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const BINARIES: [&str; 5] = [
    "edgeforager-linux-arm64",
    "edgeforager-linux-x64",
    "edgeforager-macos",
    "edgeforager-windows-arm64.exe",
    "edgeforager-windows-x64.exe",
];
const TAG: &str = concat!("v", env!("CARGO_PKG_VERSION"));

#[derive(Parser)]
enum Action {
    Prepare {
        folder: PathBuf,
        repo: String,
        #[arg(default_value=TAG)]
        tag: String,
    },
    TestInstall {
        binary: PathBuf,
    },
}
fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}
fn prepare(folder: &Path, repo: &str, tag: &str) -> Result<()> {
    ensure!(
        tag == TAG && regex::Regex::new(r"^v[0-9]+\.[0-9]+\.[0-9]+$")?.is_match(tag),
        "Expected release tag {TAG}"
    );
    ensure!(
        regex::Regex::new(r"^[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+$")?.is_match(repo),
        "Expected owner/repository"
    );
    let mut assets = BTreeSet::new();
    for item in fs::read_dir(folder)? {
        let item = item?;
        ensure!(item.file_type()?.is_file(), "Unexpected non-file asset");
        assets.insert(item.file_name());
    }
    ensure!(
        assets == BINARIES.map(std::ffi::OsString::from).into(),
        "Expected both Linux and Windows architectures and a universal Mac binary"
    );
    let mut hashes = Vec::new();
    for name in BINARIES {
        hashes.push((name, digest(&folder.join(name))?));
    }
    for (name, template) in [
        ("install.sh", include_str!("install.sh")),
        ("install.ps1", include_str!("install.ps1")),
    ] {
        let mut script = template.replace("@TAG@", tag).replace("@REPO@", repo);
        for (asset, sha) in &hashes {
            script = script.replace(&format!("@{asset}@"), sha);
        }
        fs::write(folder.join(name), script)?;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut fonts = Vec::new();
    for entry in fs::read_dir(root.join("rust/web"))? {
        let path = entry?.path();
        if path.to_string_lossy().ends_with("-OFL.txt") {
            fonts.push(path);
        }
    }
    fonts.sort();
    let mut notices = fs::read_to_string(root.join("LICENSE"))?;
    for path in fonts {
        notices.push('\n');
        notices.push_str(&fs::read_to_string(path)?);
    }
    fs::write(folder.join("LICENSES.txt"), notices)?;
    for name in ["install.sh", "install.ps1", "LICENSES.txt"] {
        hashes.push((name, digest(&folder.join(name))?));
    }
    let sums: String = hashes
        .into_iter()
        .map(|(name, sha)| format!("{sha}  {name}\n"))
        .collect();
    fs::write(folder.join("SHA256SUMS"), sums)?;
    Ok(())
}

#[cfg(windows)]
fn installer(home: &Path) -> Result<(Command, PathBuf)> {
    fs::write(
        home.join("gh.cmd"),
        r#"@echo off
if "%1"=="auth" (
    if defined EF_SIGNED_OUT (
        echo Not logged in 1>&2
        exit /b 1
    )
    exit /b 0
)
if defined EF_SIGNED_OUT exit /b 1
copy /b "assets\%7" "%~9" >nul
"#,
    )?;
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        r#"
        function Invoke-WebRequest {
            param([switch]$UseBasicParsing, [string]$Uri, [string]$OutFile)
            if (!$env:EF_SIGNED_OUT -or $Uri -notlike 'https://github.com/example/test/releases/download/*') {
                throw 'Unexpected web request'
            }
            Copy-Item -LiteralPath (Join-Path assets (Split-Path $Uri -Leaf)) -Destination $OutFile
        }
        Get-Content -Raw assets/install.ps1 | Invoke-Expression
        "#,
    ]);
    Ok((cmd, home.join("Programs/EdgeForager/edgeforager.exe")))
}
#[cfg(unix)]
fn installer(home: &Path) -> Result<(Command, PathBuf)> {
    use std::os::unix::fs::PermissionsExt;
    let gh = home.join("gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
if [ "$1" = auth ]; then exit 0; fi
cat "assets/$7"
"#,
    )?;
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700))?;
    let mut cmd = Command::new("bash");
    cmd.arg("assets/install.sh");
    Ok((cmd, home.join(".local/share/edgeforager/edgeforager")))
}
fn test_install(binary: &Path) -> Result<()> {
    let tmp = tempfile::Builder::new()
        .prefix("EdgeForager test ")
        .tempdir()?;
    let home = tmp.path();
    let folder = home.join("assets");
    fs::create_dir(&folder)?;
    for name in BINARIES {
        fs::File::create(folder.join(name))?;
    }
    let name = binary
        .file_name()
        .and_then(|s| s.to_str())
        .context("Expected native binary")?;
    let staged = folder.join(name);
    fs::copy(binary, &staged)?;
    prepare(&folder, "example/test", TAG)?;
    for asset in BINARIES {
        if asset != name {
            fs::remove_file(folder.join(asset))?;
        }
    }
    let (mut cmd, dest) = installer(home)?;
    let path = env::var_os("PATH").context("Missing PATH")?;
    let path = env::join_paths(std::iter::once(home.to_owned()).chain(env::split_paths(&path)))?;
    let profile = home.join("profile");
    cmd.current_dir(home)
        .env("HOME", home)
        .env("LOCALAPPDATA", home)
        .env("EDGEFORAGER_HOME", &profile)
        .env("PATH", path);
    #[cfg(unix)]
    let legacy = home.join(".local/share/edgeforager-live/edgeforager");
    #[cfg(unix)]
    {
        fs::create_dir_all(legacy.parent().unwrap())?;
        fs::copy(binary, &legacy)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&legacy, fs::Permissions::from_mode(0o700))?;
    }
    let expected = digest(binary)?;
    for _ in 0..2 {
        let out = cmd.output()?;
        ensure!(
            out.status.success()
                && String::from_utf8_lossy(&out.stdout).contains("edgeforager setup"),
            "Installer failed {out:?}"
        );
        ensure!(digest(&dest)? == expected, "Installed bytes changed");
    }
    #[cfg(unix)]
    ensure!(
        legacy.is_symlink() && legacy.canonicalize()? == dest.canonicalize()?,
        "Old startup path no longer resolves to the installed app"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let out = cmd.env("EF_SIGNED_OUT", "1").output()?;
        cmd.env_remove("EF_SIGNED_OUT");
        ensure!(
            out.status.success() && digest(&dest)? == expected,
            "Public install with signed-out gh failed {out:?}"
        );
        // Refuse to replace a different, valid executable in the install slot.
        let original = dest.with_extension("saved");
        fs::rename(&dest, &original)?;
        let other = PathBuf::from(env::var_os("SystemRoot").context("Missing SystemRoot")?)
            .join("System32/whoami.exe");
        fs::copy(&other, &dest)?;
        let out = cmd.output()?;
        ensure!(
            !out.status.success() && digest(&dest)? == digest(&other)?,
            "Installer replaced an unrelated executable"
        );
        fs::remove_file(&dest)?;
        fs::rename(original, &dest)?;
        // Allow reads but deny replacement until the installer gives up.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&dest)?;
        let out = cmd.output()?;
        drop(lock);
        ensure!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("live stop"),
            "Unexpected locked executable result {out:?}"
        );
        ensure!(digest(&dest)? == expected, "Locked installation changed");
    }
    fs::write(staged, "damaged")?;
    let out = cmd.output()?;
    ensure!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("SHA-256"),
        "Unexpected checksum result {out:?}"
    );
    ensure!(
        digest(&dest)? == expected && !profile.try_exists()?,
        "Unexpected change to installation or profile"
    );
    // Check the packaged commands without downloading a public release.
    for args in [
        &["setup", "--help"][..],
        &["dashboard", "--help"],
        &["run", "--help"],
        &["watch", "--help"],
        &["upgrade", "--help"],
        &["uninstall"],
    ] {
        let out = Command::new(&dest)
            .args(args)
            .env("HOME", home)
            .env("LOCALAPPDATA", home)
            .env("APPDATA", home)
            .env("XDG_CONFIG_HOME", home)
            .env("EDGEFORAGER_HOME", &profile)
            .output()?;
        ensure!(out.status.success(), "Desktop {args:?} failed {out:?}");
        if args[0] == "setup" {
            ensure!(
                String::from_utf8_lossy(&out.stdout).contains("--check"),
                "Expected desktop setup"
            );
        }
    }
    #[cfg(unix)]
    ensure!(
        !legacy.is_symlink() && !legacy.try_exists()?,
        "Uninstall left the legacy path"
    );
    ensure!(
        !dest.try_exists()? && !profile.try_exists()?,
        "Uninstall left the executable or created a profile"
    );
    Ok(())
}
fn main() -> Result<()> {
    match Action::parse() {
        Action::Prepare { folder, repo, tag } => prepare(&folder, &repo, &tag),
        Action::TestInstall { binary } => test_install(&binary),
    }
}
#[test]
fn strict_release_inputs_and_pinned_assets() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    assert!(prepare(root, "org/repo", TAG).is_err());
    for name in BINARIES {
        fs::write(root.join(name), name)?;
    }
    assert!(prepare(root, "org/repo", "v0.0.0-test").is_err());
    assert!(prepare(root, "org/'unsafe", TAG).is_err());
    prepare(root, "org/repo", TAG)?;
    let scripts = fs::read_to_string(root.join("install.sh"))?
        + &fs::read_to_string(root.join("install.ps1"))?;
    assert!(scripts.contains(TAG) && scripts.contains("org/repo"));
    for name in BINARIES {
        assert!(scripts.contains(&digest(&root.join(name))?));
    }
    let sums = fs::read_to_string(root.join("SHA256SUMS"))?;
    assert_eq!(sums.lines().count(), 8);
    for line in sums.lines() {
        let (hash, name) = line.split_once("  ").unwrap();
        assert_eq!(digest(&root.join(name))?, hash);
    }
    assert!(prepare(root, "org/repo", TAG).is_err());
    Ok(())
}
