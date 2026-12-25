//! Manage only the desktop executable installed for this account.
use super::{autostart, dashboard};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(clap::Subcommand)]
pub enum Maintenance {
    /// Upgrade the installed desktop app to the latest stable GitHub release
    Upgrade,
    /// Stop the dashboard and remove the desktop app and sign-in entry, keeping data
    Uninstall,
}

pub(super) fn installed_exe() -> Result<PathBuf> {
    #[cfg(unix)]
    let exe = env::home_dir()
        .context("Missing home directory")?
        .join(".local/share/edgeforager/edgeforager");
    #[cfg(windows)]
    let exe = PathBuf::from(env::var_os("LOCALAPPDATA").context("Missing LOCALAPPDATA")?)
        .join("Programs/EdgeForager/edgeforager.exe");
    ensure!(
        exe.is_absolute()
            && exe.parent().is_some_and(|dir| !dir.is_symlink())
            && !exe.is_symlink()
            && exe.is_file()
            && exe.canonicalize()? == env::current_exe()?.canonicalize()?,
        "Run this command with the installed desktop app at {}",
        exe.display()
    );
    Ok(exe)
}

impl Maintenance {
    pub fn run(self) -> Result<()> {
        let exe = installed_exe()?;
        match self {
            Self::Uninstall => {
                dashboard::run(dashboard::Action::Stop)?;
                autostart::configure(autostart::Setting::Off)?;
                #[cfg(unix)]
                {
                    let legacy_dir = exe
                        .parent()
                        .context("Missing install directory")?
                        .with_file_name("edgeforager-live");
                    let legacy = legacy_dir.join("edgeforager");
                    if !legacy_dir.is_symlink()
                        && fs::read_link(&legacy)
                            .is_ok_and(|p| p == Path::new("../edgeforager/edgeforager"))
                    {
                        fs::remove_file(legacy)?;
                    }
                    fs::remove_file(exe)?;
                }
                #[cfg(windows)]
                self_replace::self_delete()?;
                println!("EdgeForager desktop uninstalled. Your settings and data have been kept.");
            }
            Self::Upgrade => {
                let Some(update) = download(&exe)? else {
                    println!("No newer stable release is available.");
                    return Ok(());
                };
                dashboard::run(dashboard::Action::Stop)?;
                #[cfg(unix)]
                update.persist(&exe)?;
                #[cfg(windows)]
                self_replace::self_replace(&update)?;
                println!(
                    "EdgeForager upgraded. Run {} live start to resume your dashboard.",
                    exe.display()
                );
            }
        }
        Ok(())
    }
}

fn asset() -> Result<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64" | "x86_64") => Ok("edgeforager-macos"),
        ("linux", "aarch64") => Ok("edgeforager-linux-arm64"),
        ("linux", "x86_64") => Ok("edgeforager-linux-x64"),
        ("windows", "aarch64") => Ok("edgeforager-windows-arm64.exe"),
        ("windows", "x86_64") => Ok("edgeforager-windows-x64.exe"),
        _ => anyhow::bail!("No desktop release for this platform"),
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}

// The release workflow accepts only vMAJOR.MINOR.PATCH.
fn version(s: &str) -> Result<[u32; 3]> {
    let parts = s
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()?;
    let [major, minor, patch] = parts[..] else {
        anyhow::bail!("Invalid release version")
    };
    ensure!(
        s == format!("{major}.{minor}.{patch}"),
        "Invalid release version"
    );
    Ok([major, minor, patch])
}

fn release_client() -> Result<reqwest::blocking::Client> {
    #[cfg(target_os = "linux")]
    crate::init_tls();
    #[cfg(not(target_os = "linux"))]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut client = reqwest::blocking::Client::builder();
    // Honor an explicitly configured trust bundle on networks with a TLS proxy.
    if let Some(path) = env::var_os("SSL_CERT_FILE").filter(|p| !p.is_empty()) {
        let pem = fs::read(path).context("Reading SSL_CERT_FILE")?;
        for cert in reqwest::Certificate::from_pem_bundle(&pem)? {
            client = client.add_root_certificate(cert);
        }
    }
    Ok(client
        .user_agent(concat!("EdgeForager/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .build()?)
}

fn download(exe: &Path) -> Result<Option<tempfile::TempPath>> {
    let name = asset()?;
    let client = release_client()?;
    let metadata = client
        .get("https://api.github.com/repos/weijianzhg/edgeforager/releases/latest")
        .send()?
        .error_for_status()?;
    let release: Release = serde_json::from_reader(metadata.take(1 << 20))?;
    let tag = release.tag_name;
    let next = tag
        .strip_prefix('v')
        .context("Expected a versioned release")?;
    if version(next)? <= version(env!("CARGO_PKG_VERSION"))? {
        return Ok(None);
    }
    let digest = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.digest.as_deref())
        .and_then(|d| d.strip_prefix("sha256:"))
        .context("Missing release asset or SHA-256 digest")?;
    println!("Downloading EdgeForager {tag}...");
    let body = client
        .get(format!(
            "https://github.com/weijianzhg/edgeforager/releases/download/{tag}/{name}"
        ))
        .send()?
        .error_for_status()?;
    stage(exe, body, digest, next).map(Some)
}

fn stage(exe: &Path, body: impl Read, expected: &str, next: &str) -> Result<tempfile::TempPath> {
    let mut file = tempfile::Builder::new()
        .suffix(env::consts::EXE_SUFFIX)
        .tempfile_in(exe.parent().context("Missing installation directory")?)?;
    const LIMIT: u64 = 128 << 20;
    ensure!(
        io::copy(&mut body.take(LIMIT + 1), &mut file)? <= LIMIT,
        "Release executable is too large"
    );
    file.rewind()?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    ensure!(
        hex::encode(hash.finalize()) == expected,
        "Invalid SHA-256 for the release executable"
    );
    let path = file.into_temp_path();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }
    let output = Command::new(&path).arg("--version").output()?;
    ensure!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).trim() == format!("edgeforager {next}"),
        "Downloaded executable did not report the expected version"
    );
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_release_versions_and_client() -> Result<()> {
        release_client()?;
        assert!(version("0.10.0")? > version("0.9.9")?);
        for bad in ["1.2", "1.2.3.4", "1.2.3-rc1", "1.2.3/path", "01.2.3"] {
            assert!(version(bad).is_err());
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn verify_before_executing_or_replacing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join("edgeforager");
        fs::write(&exe, "original")?;
        let bytes = &b"#!/bin/sh\necho edgeforager 1.2.3\n"[..];
        let hash = crate::digest(bytes);
        let err = stage(&exe, bytes, "wrong", "1.2.3").unwrap_err();
        assert!(err.to_string().contains("SHA-256"));
        assert!(stage(&exe, bytes, &hash, "1.2.4").is_err());
        assert_eq!(fs::read_to_string(&exe)?, "original");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        stage(&exe, bytes, &hash, "1.2.3")?.persist(&exe)?;
        assert_eq!(fs::read(&exe)?, bytes);
        Ok(())
    }
}
