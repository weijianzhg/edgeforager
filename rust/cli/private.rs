use super::*;
use crate::wizard::{self, step};
use crate::{
    analyst, collection, dashboard, decisions, plan::MARKETS, profile, save_json, scan, state,
    verify,
};
use anyhow::Context;
use serde_json::json;
use std::{fs, process::Command};
mod onboarding;

#[derive(Subcommand)]
pub(super) enum Cmd {
    /// Manage private documents for opt-in local studies
    #[command(subcommand)]
    Files(crate::files::Command),
    /// Set up a local profile, private mandate, model and optional notifications
    #[command(alias = "init")]
    Setup(Box<Setup>),
    /// Pair Telegram, manage private alert preferences or send a test
    #[command(subcommand)]
    Alerts(decisions::telegram::AlertCommand),
    /// Analyze one snapshot. For Base use --live to leave archive mode
    Run(scan::Run),
    /// Repeat live scans using the saved public schedule
    Watch(scan::Watch),
    /// Open local research cards and collection controls
    Dashboard {
        #[arg(long, default_value_t = 18895)]
        port: u16,
        #[arg(long)]
        terminal: bool,
        /// Collect public quotes on startup and allow manual refresh. No model required.
        #[arg(long, conflicts_with = "terminal")]
        preview: bool,
        #[arg(long, default_value_t = 15)]
        limit: usize,
    },
    /// Manage local inference or test an explicitly selected Bedrock model
    #[command(subcommand)]
    Models(Models),
    /// Configure preferences and private research inputs
    #[command(subcommand)]
    Config(Config),
    /// Review lessons or settle a previous finding
    Memory(decisions::MemoryArgs),
    /// Investigate historical evidence in an isolated local study
    Research(research::ResearchArgs),
    /// Check automatic research status
    Swarm(research::SwarmArgs),
    /// Sample configured metal spot references only when due
    MetalReference,
    /// Inspect memory and cooling headroom
    Resources,
    /// Run sandbox and analyst integration checks
    Verify(verify::VerifyArgs),
}
#[derive(Subcommand)]
pub(super) enum Models {
    List,
    /// Check a managed local GPU model, optionally validating streaming tool calls.
    Gpu {
        /// Catalog ID or path to a local GGUF file.
        model: Option<String>,
        #[arg(long)]
        verify: bool,
    },
    Use {
        model_id: String,
    },
    /// Send a billable synthetic tool request. Ergo uses global cross-region inference.
    Probe {
        model_id: String,
        #[arg(long)]
        bedrock_region: String,
    },
}
#[derive(Subcommand)]
pub(super) enum Config {
    /// Show or set daily research hours in the host's local time
    Hours {
        #[arg(long, requires = "end", value_name = "HH:MM")]
        start: Option<String>,
        #[arg(long, requires = "start", value_name = "HH:MM")]
        end: Option<String>,
        /// Remove the daily limit without changing manual Pause or Stop
        #[arg(long, conflicts_with_all = ["start", "end"])]
        off: bool,
    },
    Show {
        #[arg(long)]
        plugins: bool,
    },
    Collection(Collection),
    Edge(decisions::EdgeArgs),
    Connect(decisions::ConnectArgs),
}
#[derive(Args, Default)]
pub(super) struct Setup {
    #[arg(long)]
    non_interactive: bool,
    /// Initialize a fresh local profile with all research paused for an agent
    #[arg(long, conflicts_with_all=["alerts_only","no_starter"])]
    agent_only: bool,
    /// Skip both starter watches on first setup
    #[arg(long)]
    no_starter: bool,
    #[arg(long)]
    alerts_only: bool,
    #[arg(long)]
    owner: Option<String>,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    decision_model: Option<String>,
    #[arg(long)]
    no_decision_model: bool,
    #[arg(long)]
    mandate: Option<String>,
    #[arg(long)]
    size_weth: Option<f64>,
    #[arg(long)]
    max_position_usd: Option<f64>,
    #[arg(long)]
    min_edge_usd: Option<f64>,
    #[arg(long)]
    weth_balance: Option<f64>,
    #[arg(long)]
    usdc_balance: Option<f64>,
    #[arg(long)]
    channel: Option<String>,
    #[arg(long, default_value = "default")]
    account: String,
    #[arg(long)]
    target: Option<String>,
    #[arg(long)]
    openclaw_profile: Option<String>,
    #[arg(long, alias = "send-full-card")]
    send_opportunities: bool,
    #[command(flatten)]
    collection: Collection,
}
fn model_list() -> Result<()> {
    for (id, m) in analyst::models()?.as_object().context("Missing models")? {
        let status = match m["backend"].as_str() {
            Some("bedrock") => "AWS",
            Some("external-openai") => "ENDPOINT",
            _ if m["installed"] == true => "READY",
            _ => "MISSING",
        };
        println!(
            "{id:<30} {status:<10} {}",
            m["display_name"].as_str().unwrap_or("")
        );
    }
    Ok(())
}
fn require_model(id: &str, switching: bool) -> Result<bool> {
    let m = &analyst::models()?[id];
    ensure!(m["role"] == "chat", "Choose a chat model from models list");
    // Scripted setup can prepare a profile before weights are provisioned.
    // Switching an existing profile must not discard its selection for missing files.
    if switching && m["backend"] == "llama-server" {
        ensure!(
            m["installed"] == true,
            "Model {id} is not installed. Choose a READY model from models list or install its weights first."
        );
    }
    #[cfg(target_os = "macos")]
    if m["backend"] == "external-openai" {
        let sample = analyst::for_model(analyst::resources()?, m);
        if let Some(why) = sample["reason"].as_str() {
            eprintln!("Warning: {why}");
        }
    }
    if m["backend"] == "bedrock" {
        eprintln!(
            "Bedrock sends private prompts and tool results to AWS. Charges may apply. Each run requires --bedrock-region."
        );
        if m["alias"] == "global.amazon.ergo-1.0" {
            eprintln!(
                "Ergo uses global inference. AWS may process requests outside the selected region."
            );
        }
    }
    Ok(m["backend"] == "bedrock")
}
// Local overrides stay pinned when the default changes. A move to a
// hosted, operator-managed or disabled route applies to the entire team.
fn reset_nonlocal_team(p: &mut V) -> Result<()> {
    if p.get("team_models").is_some()
        && analyst::models()?[p["active_chat_model"].as_str().unwrap_or_default()]["backend"]
            != "llama-server"
    {
        p.as_object_mut()
            .context("Invalid profile")?
            .remove("team_models");
    }
    Ok(())
}
fn setup(mut a: Setup) -> Result<()> {
    let path = home().join("profile.json");
    let existing = path.try_exists()?;
    if a.agent_only {
        ensure!(
            crate::starter::fresh(&home())? && a.channel.as_deref().is_none_or(|c| c == "local"),
            "Choose a new, empty local profile for --agent-only."
        );
        a.no_starter = true;
        a.non_interactive = true;
        a.channel = Some("local".into());
        a.no_decision_model = true;
    }
    ensure!(existing || !a.alerts_only, "Create a profile first");
    let mut p = if existing {
        profile()?
    } else {
        json!({"owner_name":"trader","active_chat_model":"inkling-2-mini","use_decision_model":false,"active_decision_model":"nemotron-3.5-decision-8b","research_mandate":"Look for credible, cost-adjusted opportunities within my risk limits. Cite the evidence.","portfolio":{"base_currency":"USD","capital_usd":25000.0,"max_position_usd":2500.0,"min_move_pct_for_review":1.5,"order_size_weth":0.07,"min_net_edge_usd":0.01,"holdings":{}},"notifications":{"mode":"local"}})
    };
    if a.agent_only {
        p["mandate_enabled"] = json!(false);
        p["active_chat_model"] = V::Null;
    }
    ensure!(
        !a.collection.dry_run,
        "Use collection --dry-run to preview changes"
    );
    let edit_alerts = a.channel.is_none();
    if let Some(ref channel) = a.channel {
        p["notifications"] = decisions::notifications(
            &json!({"mode":if channel=="local"{"local"}else{"openclaw-channel"},"channel":channel,"account":a.account,"target":a.target,"openclaw_profile":a.openclaw_profile,"scheduled_only":!a.send_opportunities}),
        )?;
        if p["notifications"]["channel"] == "telegram" {
            ensure!(
                decisions::telegram::authorized(&p["notifications"]),
                "Telegram needs the single allowlisted OpenClaw owner. Use edgeforager alerts pair for a dedicated bot."
            );
        }
    } else if a.alerts_only && !a.non_interactive {
        p["notifications"] = decisions::configure_alerts(&p["notifications"])?;
    }
    p["notifications"] = decisions::notifications(&p["notifications"])?;
    if a.alerts_only {
        return save_json(path, &p);
    }
    // A scripted feed or question selection is already a choice. Never
    // broaden the set of public requests made by a custom setup.
    let custom = (!a.non_interactive && a.model.is_some())
        || a.mandate.is_some()
        || a.collection != Collection::default()
        || a.size_weth.is_some()
        || a.usdc_balance.is_some()
        || a.weth_balance.is_some();
    if !a.non_interactive {
        wizard::header();
        step(1, "Choose what to watch");
    }
    let starter = !a.no_starter
        && !custom
        && crate::starter::fresh(&home())?
        && (a.non_interactive || wizard::watch_prompt()?);
    let mut s = a.collection.base()?;
    a.collection.apply(&mut s)?;
    if !a.non_interactive && !starter {
        onboarding::markets(&mut a, &mut s, &p)?;
    }
    let prices_only = !starter && s.model_free();
    // A fresh unattended install may have no weights. Do not silently
    // enable a model-backed watch with an uninstalled placeholder.
    if starter
        && a.non_interactive
        && a.model.is_none()
        && analyst::models()?[p["active_chat_model"].as_str().unwrap_or_default()]["installed"]
            != true
    {
        p["active_chat_model"] = V::Null;
    }
    if !a.non_interactive {
        step(2, "Research model");
        if !existing {
            // Keep an explicitly deferred selection empty, including on reload.
            p["active_chat_model"] = V::Null;
        }
        if prices_only {
            wizard::tip("Price checks run without a model. No API key needed.");
        } else {
            let preferred = a
                .model
                .as_deref()
                .or_else(|| p["active_chat_model"].as_str());
            a.model = onboarding::choose_model(preferred)?;
            if a.model.is_none() {
                p["active_chat_model"] = V::Null;
            }
        }
    }
    s.validate()?;
    s.plan("", true)?;
    for (key, value) in [
        ("active_chat_model", a.model),
        ("owner_name", a.owner),
        ("research_mandate", a.mandate),
        ("active_decision_model", a.decision_model.clone()),
    ] {
        if let Some(v) = value {
            p[key] = json!(v)
        }
    }
    reset_nonlocal_team(&mut p)?;
    let model = p["active_chat_model"].as_str().map(str::to_owned);
    let hosted = model
        .as_deref()
        .map(|id| require_model(id, false))
        .transpose()?
        .unwrap_or(false);
    if a.no_decision_model || a.decision_model.is_some() {
        p["use_decision_model"] = json!(!a.no_decision_model)
    }
    if let Some(size) = a.size_weth {
        ensure!([0.07, 0.70].contains(&size), "Size must be 0.07 or 0.70");
        p["portfolio"]["order_size_weth"] = json!(size)
    }
    for (k, value) in [
        ("max_position_usd", a.max_position_usd),
        ("min_net_edge_usd", a.min_edge_usd),
        ("USDC", a.usdc_balance),
        ("WETH", a.weth_balance),
    ] {
        if let Some(n) = value {
            ensure!(
                n.is_finite() && n >= 0. && !(k == "max_position_usd" && n == 0.),
                "Invalid {k}"
            );
            if matches!(k, "USDC" | "WETH") {
                p["portfolio"]["holdings"][k] = json!(n)
            } else {
                p["portfolio"][k] = json!(n)
            }
        }
    }
    p["interests"] = json!(s.markets);
    p["venues"] = if s.extras.iter().any(|e| e == "event-moves") {
        json!(["polymarket", "kalshi"])
    } else {
        json!(
            MARKETS
                .iter()
                .filter(|(m, _)| s.has(m))
                .map(|(_, v)| v)
                .collect::<Vec<_>>()
        )
    };
    if !a.non_interactive {
        onboarding::review(&mut p, &s, starter, edit_alerts)?;
    }
    if starter {
        crate::mandates::initialize_starter(p, &s)?;
    } else {
        s.save()?;
        save_json(path, &p)?;
    }
    if a.agent_only {
        println!(
            "Local profile ready. No mandates are enabled. Connect your agent to preview a watch."
        );
        return Ok(());
    }
    if !a.non_interactive {
        onboarding::finish(starter, prices_only, model.as_deref(), hosted);
    } else if starter {
        let insights = if model.is_some() {
            "Market Insights runs every 5 minutes using your chat model."
        } else {
            "Market Insights is paused. Choose a chat model with edgeforager setup, then enable it under Projects."
        };
        println!(
            "Enabled {} every 10 minutes. {insights} Preview with edgeforager watch --dry-run. Main research starts paused.",
            crate::starter::NAME
        );
    } else {
        println!(
            "Saved settings for {}. Preview public requests with ./edgeforager collect --dry-run.",
            s.markets
                .iter()
                .cloned()
                .chain(
                    s.plugins
                        .iter()
                        .map(|a| format!("{}.{}", a.provider, a.action))
                )
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(())
}
pub(super) fn run(command: Cmd) -> Result<()> {
    if let Cmd::Models(Models::Gpu {
        model,
        verify: false,
    }) = &command
    {
        println!("{}", analyst::gpu_model(model.as_deref(), false)?);
        return Ok(());
    }
    if let Cmd::Watch(a) = &command
        && a.dry_run
    {
        return scan::preview_watch(a);
    }
    init_state()?;
    use crate::control::{self, Work};
    let work = match &command {
        Cmd::Watch(a) if a.continuous() => Some(Work::Continuous),
        Cmd::MetalReference
        | Cmd::Watch(_)
        | Cmd::Swarm(research::SwarmArgs { once: true, .. }) => Some(Work::Scheduled),
        Cmd::Run(_) | Cmd::Research(_) => Some(Work::Manual),
        _ => None,
    };
    let _worker = if let Some(work) = work {
        let Some(worker) = control::enter(work)? else {
            return Ok(());
        };
        Some(worker)
    } else {
        None
    };
    match command {
        Cmd::Files(c) => crate::files::run(c)?,
        Cmd::Setup(a) => setup(*a)?,
        Cmd::Alerts(a) => decisions::telegram::command(a)?,
        Cmd::Config(Config::Collection(c)) => c.run()?,
        Cmd::Run(a) => scan::run(a)?,
        Cmd::MetalReference => collection::metal_reference()?,
        Cmd::Watch(a) => scan::watch(a)?,
        Cmd::Resources => {
            let p = profile().unwrap_or_default();
            let sample = analyst::model_resources(p["active_chat_model"].as_str())?;
            println!("{sample:#}");
        }
        Cmd::Dashboard {
            terminal,
            limit,
            port,
            preview,
        } => dashboard::run(terminal, limit, port, preview)?,
        Cmd::Config(Config::Hours { start, end, off }) => {
            if off {
                control::hours::set(&V::Null, None)?;
            } else if let (Some(start), Some(end)) = (start, end) {
                control::hours::set(&json!({"start": start, "end": end}), None)?;
            }
            println!("{:#}", control::hours::status()?);
        }
        Cmd::Config(Config::Show { plugins }) => {
            let p = if home().join("profile.json").exists() {
                profile()?
            } else {
                V::Null
            };
            println!(
                "{:#}",
                json!({"model":p["active_chat_model"],"alert_mode":p["notifications"]["mode"],"collection":Settings::load()?,"edge_rules":decisions::rules()?,"oms_connected":decisions::oms()?["connected"]})
            );
            if plugins {
                ensure!(
                    Command::new("openclaw")
                        .args(["plugins", "list"])
                        .status()?
                        .success(),
                    "Cannot list plugins"
                )
            }
        }
        Cmd::Config(Config::Edge(a)) => decisions::edge(a)?,
        Cmd::Config(Config::Connect(a)) => decisions::connect(a)?,
        Cmd::Memory(a) => decisions::memory(a)?,
        Cmd::Research(a) => research::research(a)?,
        Cmd::Swarm(a) => research::swarm(a)?,
        Cmd::Verify(a) => verify::run(a)?,
        Cmd::Models(Models::List) => model_list()?,
        Cmd::Models(Models::Gpu { model, verify }) => {
            println!("{}", analyst::gpu_model(model.as_deref(), verify)?);
        }
        Cmd::Models(Models::Use { model_id }) => {
            require_model(&model_id, true)?;
            let mut p = profile()?;
            p["active_chat_model"] = json!(model_id);
            reset_nonlocal_team(&mut p)?;
            save_json(home().join("profile.json"), &p)?;
        }
        Cmd::Models(Models::Probe {
            model_id,
            bedrock_region,
        }) => println!("{:#}", analyst::probe(&model_id, &bedrock_region)?),
    }
    Ok(())
}

fn init_state() -> Result<()> {
    for dir in ["staged", "cards", "memory", "audit", "activity"] {
        fs::create_dir_all(state().join(dir))?;
    }
    Ok(())
}

pub(super) fn collect(settings: &Settings, plan: &plan::Plan, live_decision: bool) -> Result<()> {
    init_state()?;
    let mut bursts = collection::Bursts::default();
    let v = bursts.collect(plan, live_decision, false)?;
    research::validation::after_collection(&v);
    collection::expire(settings.retention_days)?;
    println!("{v:#}");
    Ok(())
}
