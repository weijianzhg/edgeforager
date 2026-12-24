//! Optional host-side public data tools. Never started by a private scan or an HTTP request.
use anyhow::{Context, Result, ensure};
use clap::Args;
use std::{env, fs, path::Path, process::Command};

const LOCK: &str = include_str!("sources/uv.lock");
const PROJECT: &str = include_str!("sources/pyproject.toml");
const BRIDGE: &str = include_str!("sources/bridge.py");

#[derive(Args)]
#[command(
    after_help = "Run 'edgeforager sources setup' once (requires uv and Git).\nThen try 'edgeforager sources snapshot recession --save' or 'edgeforager sources providers'.\nThese commands make public requests outside OpenShell. Never enter private instructions."
)]
pub struct Sources {
    /// setup, providers, topics, snapshot, signal, search, history, smoke or mcp
    #[arg(trailing_var_arg = true, required = true, num_args = 1.., value_name = "COMMAND")]
    args: Vec<String>,
}

impl Sources {
    pub fn run(self) -> Result<()> {
        let dir = crate::home().join("sources");
        let runtime = dir.join(&crate::digest(LOCK)[..16]);
        if self.args.first().is_some_and(|arg| arg == "setup") {
            ensure!(
                self.args.len() == 1 || self.args[1..] == ["--without-options"],
                "Usage: edgeforager sources setup [--without-options]"
            );
            fs::create_dir_all(&runtime)?;
            fs::write(runtime.join("pyproject.toml"), PROJECT)?;
            fs::write(runtime.join("uv.lock"), LOCK)?;
            let mut uv = Command::new("uv");
            uv.current_dir(&runtime)
                .env_remove("VIRTUAL_ENV")
                .env_remove("UV_PROJECT_ENVIRONMENT")
                .args(["sync", "--no-config", "--frozen", "--no-dev"]);
            if self.args.len() == 1 {
                uv.args(["--extra", "options"]);
            }
            ensure!(
                uv.status()
                    .context("Install uv and Git, then run edgeforager sources setup")?
                    .success(),
                "Could not install the data providers. Check uv and Git, or try setup --without-options to skip yfinance."
            );
            println!("Run edgeforager sources providers to see available actions.");
            return Ok(());
        }
        let python = runtime.join(if cfg!(windows) {
            ".venv/Scripts/python.exe"
        } else {
            ".venv/bin/python"
        });
        ensure!(
            python.is_file(),
            "Run edgeforager sources setup first. This optional installation requires uv and Git."
        );
        let mut child = Command::new(python);
        // The public provider process needs neither the user's model settings nor API tokens.
        child.env_clear();
        for key in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "SYSTEMROOT",
            "TEMP",
            "TMP",
            "TMPDIR",
            "APPDATA",
            "LOCALAPPDATA",
            "LANG",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
        ] {
            if let Some(value) = env::var_os(key) {
                child.env(key, value);
            }
        }
        let status = child
            .args(["-I", "-B", "-X", "utf8", "-c", BRIDGE])
            .arg(dir)
            .args(self.args)
            .status()
            .context("Starting the data providers")?;
        if !status.success() {
            std::process::exit(status.code().unwrap_or(1));
        }
        Ok(())
    }
}

/// Both dashboards only display the explicitly saved topic. Never render provider markup.
pub fn section(profile: &Path) -> String {
    let path = profile.join("sources/latest.json");
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    use std::io::Read;
    let Ok(v) = serde_json::from_reader::<_, serde_json::Value>(file.take(512 * 1024)) else {
        return String::new();
    };
    let safe = |v: &serde_json::Value| html_escape::encode_text(crate::strval(v)).into_owned();
    let mut items = String::new();
    for key in ["cards", "derived"] {
        for card in crate::rows(&v[key]).iter().take(80) {
            let line = safe(&card["summary_line"]);
            if !line.is_empty() {
                let flag = if card["stale"].as_bool() == Some(true) {
                    "Older reading · "
                } else {
                    ""
                };
                items.push_str(&format!("<li>{flag}{line}</li>"));
            }
        }
    }
    let gaps = v["unavailable"].as_object().map_or(0, |a| a.len());
    let unavailable = if items.is_empty() {
        "No readings available. "
    } else {
        ""
    };
    format!(
        "<details class=\"source-snapshot\"><summary>Saved market data · {}</summary><p>{unavailable}Collected {} · {} unavailable. This snapshot does not refresh automatically.</p><ul>{items}</ul></details>",
        safe(&v["topic"]),
        safe(&v["generated_at"]),
        gaps
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_only_saved_readings_as_text() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(section(dir.path()).is_empty());
        let path = dir.path().join("sources/latest.json");
        crate::save_json(
            &path,
            &serde_json::json!({"topic":"<script>","cards":[{"stale":true,"summary_line":"<img>"}],"derived":[{"summary_line":"Ratio 1.1"}],"unavailable":{"test":"secret"}}),
        )?;
        let html = section(dir.path());
        assert!(
            html.contains("Older reading")
                && html.contains("Ratio 1.1")
                && html.contains("1 unavailable")
        );
        assert!(!html.contains("<script>") && !html.contains("<img>") && !html.contains("secret"));
        fs::write(&path, "bad")?;
        assert!(section(dir.path()).is_empty());
        Ok(())
    }
}
