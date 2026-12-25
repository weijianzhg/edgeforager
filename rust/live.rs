//! Native live research. Only validated public quote fields reach OpenClaw.
//! No private analyst state, free-form feed text, tool calls or provider secrets.
mod autostart;
mod dashboard;
mod maintenance;
pub use maintenance::Maintenance;
mod setup;
mod watch;
#[cfg(windows)]
use crate::system::powershell;
use crate::{feed, home, plan::Plan, read_json, save_json, system};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

#[cfg(analyst_host)]
pub fn is_installed() -> bool {
    maintenance::installed_exe().is_ok()
}

#[cfg(not(analyst_host))]
pub fn start_dashboard() -> Result<()> {
    dashboard::run(dashboard::Action::Start)
}

#[cfg(not(analyst_host))]
pub fn start_watch() -> Result<()> {
    watch::require_enabled(&home())?;
    start_dashboard()
}

#[derive(clap::Args, Default)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Live {
    #[command(subcommand)]
    action: Option<dashboard::Action>,
    /// Choose a model and ticker again, saving only after a successful run
    #[arg(long, conflicts_with_all = ["model", "check", "allow_hosted"])]
    setup: bool,
    /// Skip the prediction-market watch on first setup
    #[arg(long, requires = "setup")]
    no_starter: bool,
    /// Show hardware guidance and OpenClaw routes without requesting a quote or inference
    #[arg(long, conflicts_with_all = ["model", "symbol", "allow_hosted"])]
    check: bool,
    /// Use an exact provider/model from OpenClaw just for this run
    #[arg(long)]
    model: Option<String>,
    /// One public quote, e.g. NVDA, GC=F or BTC-USD
    #[arg(long)]
    symbol: Option<String>,
    /// Authorize hosted inference for this explicit --model (possible charges)
    #[arg(long, requires = "model")]
    allow_hosted: bool,
}

impl Live {
    pub fn for_setup(no_starter: bool, symbol: Option<String>) -> Self {
        Self {
            action: None,
            setup: true,
            no_starter,
            check: false,
            model: None,
            symbol,
            allow_hosted: false,
        }
    }

    #[cfg(not(analyst_host))]
    pub fn for_check() -> Self {
        Self {
            check: true,
            ..Self::default()
        }
    }
}

#[derive(Deserialize)]
struct Route {
    key: String,
    local: bool,
    available: bool,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    input: String,
    #[serde(default)]
    tags: Vec<String>,
}

impl Route {
    fn kind(&self) -> &'static str {
        if self.local { "local" } else { "hosted" }
    }

    fn is_default(&self) -> bool {
        self.tags.iter().any(|tag| tag == "default")
    }
}

#[derive(Deserialize)]
struct Choice {
    model: String,
    symbol: String,
}

fn openclaw_command() -> Result<Command> {
    #[cfg(windows)]
    let names = ["openclaw.exe", "openclaw.cmd"];
    #[cfg(unix)]
    let names = ["openclaw"];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let exe = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.map(|name| dir.join(name)))
        .find(|file| file.is_file())
        .with_context(|| {
            format!(
                "OpenClaw was not found on PATH. {}",
                system::Os::current().openclaw_install_hint()
            )
        })?;
    Ok(Command::new(exe))
}

// Keep prompts off the process command line. Drain stdout while the CLI runs,
// but never copy provider errors, auth material or raw CLI output to a report.
fn openclaw(args: &[&str], prompt: Option<&str>) -> Result<Value> {
    let mut child = openclaw_command()?
        .args(args)
        .arg("--json")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context(
            "OpenClaw could not start. Check that openclaw models list works in a terminal.",
        )?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || serde_json::from_reader(output.take(4 << 20)));
    if let Some(prompt) = prompt {
        let _ = input.write_all(prompt.as_bytes());
    }
    drop(input);
    let Some(status) = child.wait_timeout(Duration::from_secs(150))? else {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("OpenClaw timed out. Check your selected model before retrying.");
    };
    ensure!(
        status.success(),
        "OpenClaw failed. Check openclaw models list, provider access and openclaw infer model run --help. For local models, check that the server is running."
    );
    reader
        .join()
        .ok()
        .and_then(Result::ok)
        .context("Invalid OpenClaw JSON response. Check the CLI version.")
}

fn routes(data: Value, gpu: bool) -> Result<Vec<Route>> {
    // A missing model can have null availability or locality. Reject that
    // entry without losing the other models or guessing where it runs.
    let rows = data["models"]
        .as_array()
        .context("Expected openclaw models list --json")?;
    let mut models: Vec<Route> = rows
        .iter()
        .filter_map(|row| serde_json::from_value(row.clone()).ok())
        .collect();
    models.retain(|m| {
        m.available
            && !m.missing
            && !m.tags.iter().any(|tag| tag == "missing")
            && m.input.split('+').any(|kind| kind == "text")
            && m.key
                .split_once('/')
                .is_some_and(|(p, id)| !p.is_empty() && !id.is_empty())
            && m.key.len() <= 256
            && !m.key.starts_with('-')
            && m.key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-/:+".contains(&b))
    });
    models.sort_by_key(|m| m.local != gpu);
    Ok(models)
}

fn select<'a>(models: &'a [Route], choice: &str) -> Result<&'a Route> {
    models.iter().find(|m| m.key == choice)
        .context("Model unavailable. Run openclaw models list, then edgeforager live --setup. No substitute selected.")
}

fn verify(reply: &Value, model: &str) -> Result<String> {
    let (provider, id) = model.split_once('/').context("Expected provider/model")?;
    ensure!(
        reply["ok"] == true
            && reply["capability"] == "model.run"
            && reply["provider"] == provider
            && reply["model"] == id
            && reply["attempts"].as_array().is_some_and(Vec::is_empty),
        "OpenClaw reported a failed, substituted or unverified model route. Result discarded."
    );
    let text = reply["outputs"][0]["text"].as_str().unwrap_or("").trim();
    ensure!(
        !text.is_empty() && text.len() <= 16384,
        "Expected a short text answer from OpenClaw"
    );
    Ok(text.into())
}

fn ticker_plan(symbol: &str) -> Plan {
    Plan {
        stocks: vec![symbol.to_owned()],
        ..Plan::default()
    }
}

fn quote(symbol: &str) -> Result<Value> {
    let result = feed::worker(&ticker_plan(symbol), "live", false)?;
    let row = &result["instruments"][0];
    ensure!(
        row["symbol"] == symbol && row["price"].is_number() && row["change_pct"].is_number(),
        "No valid quote. Check the ticker and connection. No model request made."
    );
    Ok(
        json!({"symbol":symbol,"price":row["price"],"previous_close":row["prev_close"],
        "change_pct":row["change_pct"],"observed_unix":row["observed_ts"],"retrieved_unix":result["collected_ts"]}),
    )
}

fn catalog(gpu: bool) -> Result<Vec<Route>> {
    routes(openclaw(&["models", "list"], None)?, gpu)
}

fn show(models: &[Route]) -> Result<()> {
    ensure!(
        !models.is_empty(),
        "No available text models. Run edgeforager live setup to connect one."
    );
    for (i, m) in models.iter().take(8).enumerate() {
        eprintln!("  {}. {} ({})", i + 1, m.key, m.kind());
    }
    eprintln!("For the full list, run openclaw models list.");
    Ok(())
}

fn analyze(route: &Route, data: &Value) -> Result<String> {
    let prompt = format!(
        "Use only this public quote. Explain the move versus the previous close in two sentences, identify one limitation and suggest one check. Do not infer causes or recommend trades. Quote times are Unix seconds and may be stale. {data}"
    );
    // OpenClaw chooses the CLI or its running gateway. The transport is
    // independent of whether the selected inference endpoint is local.
    let args = [
        "infer",
        "model",
        "run",
        "--model",
        &route.key,
        "--prompt-stdin",
    ];
    verify(&openclaw(&args, Some(&prompt))?, &route.key)
}

#[derive(Clone, Copy)]
enum Stage {
    Policy,
    Quote,
    Model,
}

fn check_policy() -> Result<()> {
    let policy = openclaw(&["models", "fallbacks", "list"], None)?;
    ensure!(
        policy["fallbacks"].as_array().is_some_and(Vec::is_empty),
        "OpenClaw has fallback models or its fallback policy is unknown. Use a profile without fallbacks to keep this request on your chosen model."
    );
    Ok(())
}

// Setup and unattended runs must enforce the same checks, in the same order.
fn request(route: &Route, symbol: &str, progress: bool) -> Result<Value, (Stage, anyhow::Error)> {
    check_policy().map_err(|e| (Stage::Policy, e))?;
    if progress {
        crate::wizard::status("Fetching the public quote…");
    }
    let data = quote(symbol).map_err(|e| (Stage::Quote, e))?;
    if progress {
        crate::wizard::status("Waiting for the model…");
    }
    let answer = analyze(route, &data).map_err(|e| (Stage::Model, e))?;
    Ok(
        json!({"model":route.key,"symbol":symbol,"source":"query1.finance.yahoo.com","quote":data,"analysis":answer}),
    )
}

impl Live {
    pub fn run(self) -> Result<()> {
        if let Some(action) = self.action {
            return match action {
                dashboard::Action::Setup { no_starter, symbol } => {
                    Self::for_setup(no_starter, symbol).run()
                }
                other => dashboard::run(other),
            };
        }
        if self.setup {
            return setup::run(self.symbol, self.no_starter);
        }
        if self.check {
            let hardware = system::detect();
            eprintln!("\n  EdgeForager   /   Model check\n");
            eprintln!("  System       {}", hardware.platform_label());
            eprintln!("  Hardware     {}", hardware.hardware_summary());
            eprintln!("  Recommended  {}\n", hardware.recommendation_summary());
            return show(&catalog(hardware.recommends_local())?);
        }
        let one_off = self.model.is_some() || self.symbol.is_some();
        let path = home().join("live.json");
        if self.model.is_none() && !path.try_exists()? {
            anyhow::bail!(
                "Set up the quote monitor with {} live setup.",
                system::Os::current().cli_command()
            );
        }
        let models = catalog(false)?;
        let mut choice: Choice = if path.try_exists()? {
            serde_json::from_value(read_json(&path)?)?
        } else {
            Choice {
                model: String::new(),
                symbol: "NVDA".into(),
            }
        };
        if let Some(model) = self.model {
            choice.model = model;
        }
        if let Some(symbol) = self.symbol {
            choice.symbol = symbol;
        }
        choice.symbol.make_ascii_uppercase();
        let route = select(&models, &choice.model)?;
        if !route.local && !self.allow_hosted {
            eprintln!(
                "Yahoo Finance receives the ticker. OpenClaw sends the public quote and a fixed question to {}.",
                route.key
            );
            eprintln!(
                "Hosted inference may incur charges. Unattended use requires --model {} --allow-hosted.",
                route.key
            );
            ensure!(
                crate::wizard::read("Run one analysis now? [y/N]")?.eq_ignore_ascii_case("y"),
                "Cancelled. No quote or inference requested."
            );
        }
        let report = request(route, &choice.symbol, false).map_err(|(_, error)| error)?;
        if !one_off {
            save_json(&path, &report)?;
        }
        println!("{report:#}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_changes_guidance_without_removing_alternatives() -> Result<()> {
        let catalog = json!({"models":[
            {"key":"cloud/model","local":false,"available":true,"input":"text+image"},
            {"key":"local/model:8b","local":true,"available":true,"input":"text"},
            {"key":"local/stale","local":true,"available":true,"input":"text","tags":["missing"]},
            {"key":"local/removed","local":true,"available":true,"input":"text","missing":true},
            {"key":"local/unknown","local":null,"available":null,"input":"text"},
            {"key":"cloud/locked","local":false,"available":false,"input":"text"},
            {"key":"invalid/shell&command","local":false,"available":true,"input":"text"},
            {"key":"other/image","local":false,"available":true,"input":"image"}
        ]});
        for gpu in [true, false] {
            let models = routes(catalog.clone(), gpu)?;
            assert_eq!(models.len(), 2);
            assert_eq!(models[0].local, gpu);
            assert!(select(&models, "local/model:8b")?.local);
            assert!(!select(&models, "cloud/model")?.local);
            assert!(select(&models, "cloud/locked").is_err());
        }
        Ok(())
    }

    #[test]
    fn require_an_exact_successful_route() {
        let mut reply = json!({"ok":true,"capability":"model.run","provider":"loopback","model":"test","attempts":[],"transport":"local","outputs":[{"text":"ok"}]});
        assert_eq!(verify(&reply, "loopback/test").unwrap(), "ok");
        assert!(verify(&reply, "cloud/test").is_err());
        reply["transport"] = json!("gateway");
        assert!(verify(&reply, "loopback/test").is_ok());
        reply["attempts"] = json!([{"provider":"other"}]);
        assert!(verify(&reply, "loopback/test").is_err());
    }
}
