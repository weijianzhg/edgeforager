//! Prepare release assets and exercise the installer without credentials.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const BINARIES: [&str; 3] = [
    "edgeforager-linux-arm64",
    "edgeforager-linux-x64",
    "edgeforager-macos-arm64",
];
const TAG: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const WINDOWS: &str = "edgeforager-windows.cmd";

// The release asset carries the same scripts as the checkout and the
// checksum-pinned Linux installer. No source tree or Rust needed on Windows.
fn windows_installer(installer: &str) -> Result<String> {
    let template = include_str!("../../Install.cmd");
    let marker = "# @release-files@";
    ensure!(
        template.matches(marker).count() == 1,
        "Missing Windows bundle marker"
    );
    let mut files = String::new();
    for (name, body) in [
        (
            "deploy/windows/bootstrap.sh",
            include_str!("../windows/bootstrap.sh"),
        ),
        (
            "deploy/windows/setup.sh",
            include_str!("../windows/setup.sh"),
        ),
        (
            "deploy/windows/start.sh",
            include_str!("../windows/start.sh"),
        ),
        ("deploy/wsl.sh", include_str!("../wsl.sh")),
        (
            "policies/agent.yaml",
            include_str!("../../policies/agent.yaml"),
        ),
        ("install.sh", installer),
    ] {
        ensure!(
            !body
                .lines()
                .any(|s| s.starts_with("'@") || s == "EF_FILE_END"),
            "Reserved delimiter in {name}"
        );
        files.push_str(&format!("$files['{name}'] = @'\n{body}\n'@\n"));
    }
    Ok(template
        .replace(marker, &files)
        .replace('\r', "")
        .replace('\n', "\r\n"))
}

#[derive(Parser)]
enum Action {
    Prepare {
        folder: PathBuf,
        repo: String,
        #[arg(default_value=TAG)]
        tag: String,
    },
    #[cfg(unix)]
    TestInstall { binary: PathBuf },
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
        "Expected Linux x64, Linux ARM64 and Apple silicon analysts"
    );
    let mut hashes = Vec::new();
    for name in BINARIES {
        hashes.push((name, digest(&folder.join(name))?));
    }
    let mut script = include_str!("install.sh")
        .replace("@TAG@", tag)
        .replace("@REPO@", repo);
    for (asset, sha) in &hashes {
        script = script.replace(&format!("@{asset}@"), sha);
    }
    fs::write(folder.join(WINDOWS), windows_installer(&script)?)?;
    fs::write(folder.join("install.sh"), script)?;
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
    for name in ["install.sh", WINDOWS, "LICENSES.txt"] {
        hashes.push((name, digest(&folder.join(name))?));
    }
    let mut formula = include_str!("edgeforager.rb.in")
        .replace("@TAG@", tag)
        .replace("@VERSION@", &tag[1..])
        .replace("@REPO@", repo);
    for (name, sha) in &hashes {
        formula = formula.replace(&format!("@{name}@"), sha);
    }
    fs::write(folder.join("edgeforager.rb"), formula)?;
    hashes.push(("edgeforager.rb", digest(&folder.join("edgeforager.rb"))?));
    let sums: String = hashes
        .into_iter()
        .map(|(name, sha)| format!("{sha}  {name}\n"))
        .collect();
    fs::write(folder.join("SHA256SUMS"), sums)?;
    Ok(())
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
#[cfg(unix)]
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
        .env("EDGEFORAGER_ROOT", home.join("missing checkout"))
        .env("EDGEFORAGER_HOME", &profile)
        .env("PATH", &path);
    let legacy = home.join(".local/share/edgeforager-live/edgeforager");
    {
        fs::create_dir_all(legacy.parent().unwrap())?;
        fs::copy(binary, &legacy)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&legacy, fs::Permissions::from_mode(0o700))?;
    }
    let expected = digest(binary)?;
    // Check both the download path and the checksum-pinned offline archive.
    let remote = home.join("install.sh");
    fs::copy(folder.join("install.sh"), &remote)?;
    let mut online = Command::new("bash");
    online
        .arg(&remote)
        .current_dir(home)
        .env("HOME", home)
        .env("PATH", &path)
        .env("EDGEFORAGER_HOME", &profile);
    for cmd in [&mut online, &mut cmd] {
        let out = cmd.output()?;
        ensure!(
            out.status.success()
                && [
                    "edgeforager demo",
                    "edgeforager setup",
                    "edgeforager doctor"
                ]
                .iter()
                .all(|step| String::from_utf8_lossy(&out.stdout).contains(step)),
            "Installer failed {out:?}"
        );
        ensure!(digest(&dest)? == expected, "Installed bytes changed");
    }
    ensure!(
        legacy.is_symlink() && legacy.canonicalize()? == dest.canonicalize()?,
        "Old startup path no longer resolves to the installed app"
    );
    ensure!(!profile.try_exists()?, "Installer created a profile");
    let run = |args: &[&str]| -> Result<()> {
        let out = Command::new(&dest)
            .args(args)
            .current_dir(home)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .env("EDGEFORAGER_HOME", &profile)
            .env("EDGEFORAGER_ROOT", home.join("missing checkout"))
            .output()?;
        ensure!(
            out.status.success(),
            "Packaged analyst {args:?} failed {out:?}"
        );
        Ok(())
    };
    for args in [
        &["setup", "--help"][..],
        &["dashboard", "--help"],
        &["demo", "--help"],
        &["doctor", "--help"],
        &["run", "--help"],
        &["watch", "--help"],
        &["alerts", "pair", "--help"],
        &["alerts", "test", "--help"],
        &["upgrade", "--help"],
        &["models", "list"],
        &["status", "--json"],
        &["mandates", "preview", "semiconductors", "--json"],
        &[
            "setup",
            "--non-interactive",
            "--markets",
            "crypto",
            "--model",
            "inkling-2-mini",
        ],
        &["mandates", "install", "semiconductors"],
        &["collect", "--dry-run"],
        &["dashboard", "--terminal"],
        &["alerts", "status"],
    ] {
        run(args)?;
    }
    // Exercise the packaged analyst across a profile migration, with no checkout.
    let observations = Path::new("state/research/study-panel/observations.json");
    fs::create_dir_all(profile.join(observations).parent().unwrap())?;
    fs::write(
        profile.join(observations),
        r#"[{"entry":1796084100,"price":100.0,"later":99.0,"signal":0.4}]"#,
    )?;
    let restored = home.join("restored");
    run(&["backup"])?;
    run(&[
        "rollback",
        "--to",
        restored.to_str().context("Invalid temporary path")?,
    ])?;
    ensure!(
        digest(&profile.join("mandates.json"))? == digest(&restored.join("mandates.json"))?
            && fs::read_to_string(restored.join("state/research-mode.json"))? == r#""stopped""#,
        "Profile recovery changed the mandate roster or started research"
    );
    ensure!(
        digest(&profile.join(observations))? == digest(&restored.join(observations))?,
        "Profile recovery changed the panel observations"
    );
    // The remaining checks must succeed without access to a downloader.
    fs::write(home.join("gh"), "#!/bin/sh\nexit 1\n")?;
    let saved = profile.join("profile.json");
    let before = digest(&saved)?;
    let out = cmd.output()?;
    ensure!(
        out.status.success() && digest(&saved)? == before,
        "Reinstall changed the profile"
    );
    fs::write(staged, "damaged")?;
    let out = cmd.output()?;
    ensure!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("SHA-256"),
        "Unexpected checksum result {out:?}"
    );
    ensure!(
        digest(&dest)? == expected && digest(&saved)? == before,
        "Unexpected change to installation or profile"
    );
    run(&["uninstall"])?;
    ensure!(
        !legacy.is_symlink() && !legacy.try_exists()?,
        "Uninstall left the legacy path"
    );
    ensure!(
        !dest.try_exists()? && digest(&saved)? == before,
        "Uninstall left the executable or changed the profile"
    );
    Ok(())
}
fn main() -> Result<()> {
    match Action::parse() {
        Action::Prepare { folder, repo, tag } => prepare(&folder, &repo, &tag),
        #[cfg(unix)]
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
    let scripts = fs::read_to_string(root.join("install.sh"))?;
    assert!(scripts.contains(TAG) && scripts.contains("org/repo"));
    for name in BINARIES {
        assert!(scripts.contains(&digest(&root.join(name))?));
    }
    let sums = fs::read_to_string(root.join("SHA256SUMS"))?;
    let formula = fs::read_to_string(root.join("edgeforager.rb"))?;
    assert!(formula.contains(&format!("org/repo/releases/download/{TAG}/")));
    for name in ["edgeforager-macos-arm64", "LICENSES.txt"] {
        assert!(formula.contains(&digest(&root.join(name))?));
    }
    assert!(!formula.contains('@'));
    let windows = fs::read_to_string(root.join(WINDOWS))?.replace('\r', "");
    assert!(windows.contains(&scripts));
    assert!(windows.contains("WORKDIR /sandbox"));
    assert!(!windows.contains("@release-files@"));
    assert!(windows_installer("line\n'@\n").is_err());
    assert_eq!(sums.lines().count(), 7);
    for line in sums.lines() {
        let (hash, name) = line.split_once("  ").unwrap();
        assert_eq!(digest(&root.join(name))?, hash);
    }
    assert!(prepare(root, "org/repo", TAG).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn unsupported_platforms_and_desktop_flag_stop_before_install() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let dir = home.join("assets");
    fs::create_dir(&dir)?;
    for name in BINARIES {
        fs::write(dir.join(name), "#!/bin/sh\n[ \"$1\" = live ]\n")?;
    }
    prepare(&dir, "example/test", TAG)?;
    let (mut cmd, dest) = installer(home)?;
    cmd.current_dir(home).env("HOME", home).env(
        "PATH",
        env::join_paths([home, Path::new("/usr/bin"), Path::new("/bin")])?,
    );
    use std::os::unix::fs::PermissionsExt;
    let uname = home.join("uname");
    for (os, arch, flags, hint) in [
        ("Darwin", "x86_64", &[][..], "Apple silicon"),
        ("MINGW64_NT", "x86_64", &[], "Unsupported platform"),
        ("Linux", "x86_64", &["--desktop"], "Usage"),
    ] {
        fs::write(
            &uname,
            format!("#!/bin/sh\ncase $1 in -s) echo {os};; -m) echo {arch};; esac\n"),
        )?;
        fs::set_permissions(&uname, fs::Permissions::from_mode(0o700))?;
        let out = cmd.args(flags).output()?;
        ensure!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(hint),
            "Unexpected installer result {out:?}"
        );
        ensure!(!dest.exists(), "Unexpected installation");
    }
    Ok(())
}
