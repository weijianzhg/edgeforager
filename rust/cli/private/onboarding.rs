//! Interactive analyst setup. OpenClaw runs inside OpenShell and uses the
//! analyst catalog. Host OpenClaw routes belong to the separate quote monitor.
use super::{Setup, analyst, decisions, plan, split};
use crate::wizard::{BOLD, RESET, SetupCancelled, ask, hint, marker, status, step, tip};
use anstream::{eprintln, println};
use anyhow::{Result, bail};
use serde_json::Value;
use std::io::{self, IsTerminal};

fn input(label: &str, default: &str) -> Result<String> {
    let display = if default.is_empty() {
        "keep current"
    } else {
        default
    };
    let answer = ask(&format!("{label} [{display}]"))?;
    match answer.to_ascii_lowercase().as_str() {
        "q" | "quit" => bail!(SetupCancelled),
        "" => Ok(default.to_owned()),
        _ => Ok(answer),
    }
}

pub(super) fn markets(a: &mut Setup, s: &mut plan::Settings, profile: &Value) -> Result<()> {
    status("Data providers can see the symbols and topics you request.");
    loop {
        let mut next = s.clone();
        status("Stocks, commodities, prediction-markets or crypto. Separate with commas.");
        let markets = input("Markets", &s.markets.join(","))?.to_ascii_lowercase();
        let Ok(markets) = plan::select(&split(&markets), &[]) else {
            hint("Choose a market above or enter all.");
            continue;
        };
        next.markets = markets;
        if next.has("stocks") {
            next.stocks =
                split(&input("Stock and ETF tickers", &s.stocks.join(","))?.to_ascii_uppercase());
        }
        if next.has("commodities") {
            next.commodities =
                split(&input("Futures tickers", &s.commodities.join(","))?.to_ascii_uppercase());
        }
        if let Err(error) = next.validate() {
            hint(&error.to_string());
            continue;
        }
        *s = next;
        break;
    }
    loop {
        let interval = input("Seconds between scans", &s.interval.to_string())?;
        if let Ok(seconds @ 1..=86400) = interval.parse() {
            s.interval = seconds;
            break;
        }
        hint("Enter 1 to 86400 seconds.");
    }
    let instructions = input("Private research instructions", "")?;
    if !instructions.is_empty() {
        a.mandate = Some(instructions);
    }
    if s.has("crypto") {
        let size = a
            .size_weth
            .or_else(|| profile["portfolio"]["order_size_weth"].as_f64())
            .unwrap_or(0.07);
        loop {
            let answer = input("Target WETH size", &size.to_string())?;
            if let Ok(value @ (0.07 | 0.70)) = answer.parse() {
                a.size_weth = Some(value);
                break;
            }
            hint("Enter 0.07 or 0.70.");
        }
        loop {
            let amount = input("Paper USDC balance", "keep existing")?;
            if amount == "keep existing" {
                break;
            }
            if let Ok(value) = amount.parse::<f64>()
                && value.is_finite()
                && value >= 0.
            {
                a.usdc_balance = Some(value);
                break;
            }
            hint("Enter a nonnegative amount or press Enter.");
        }
    }
    Ok(())
}

pub(super) fn choose_model(preferred: Option<&str>) -> Result<Option<String>> {
    let mut show_aws = false;
    let mut failed = None;
    loop {
        let catalog = match analyst::models() {
            Ok(catalog) => catalog,
            Err(_) => {
                hint("Can't load the catalog. Check models.local.json and gpu-model.json.");
                Value::Null
            }
        };
        let mut choices = Vec::new();
        for (id, model) in catalog.as_object().into_iter().flatten() {
            if model["role"] != "chat" || id.chars().any(char::is_control) {
                continue;
            }
            let kind = match model["backend"].as_str() {
                Some("llama-server") if model["installed"] == true => "local file",
                Some("external-openai") => "local server",
                Some("bedrock") if show_aws || Some(id.as_str()) == preferred => "AWS Bedrock",
                _ => continue,
            };
            choices.push((id.as_str(), kind));
        }
        choices
            .sort_by_key(|(id, _)| (Some(*id) != preferred, catalog[*id]["backend"] == "bedrock"));
        let has_preferred = choices
            .first()
            .is_some_and(|(id, _)| Some(*id) == preferred);
        if preferred.is_some() && !has_preferred {
            hint("Your previous model isn't available here. Choose another or set it up later.");
        }
        if choices.is_empty() {
            status("No local chat models found.");
            tip("Press s to finish setup and add a model later.");
        }
        for (i, (id, kind)) in choices.iter().enumerate() {
            let note = if failed.as_deref() == Some(*id) {
                "  ·  last check failed"
            } else {
                ""
            };
            eprintln!("  │  {BOLD}{}{RESET}  {id}  ·  {kind}{note}", i + 1);
        }
        if !show_aws {
            status("h  Show hosted models on AWS Bedrock");
        }
        status("a  Local setup help    r  Refresh    s  Save without a model");
        let answer = if failed.is_some() || (preferred.is_some() && !has_preferred) {
            // A failure must not turn Enter into a silent switch or removal.
            let reply = ask("Model number or ID")?;
            if matches!(reply.to_ascii_lowercase().as_str(), "q" | "quit") {
                bail!(SetupCancelled);
            }
            reply
        } else if has_preferred
            || choices
                .first()
                .is_some_and(|(id, _)| catalog[*id]["backend"] == "llama-server")
        {
            input("Model number or ID", "1")?
        } else {
            input("Model number or ID", "s")?
        };
        match answer.as_str() {
            "s" => return Ok(None),
            "r" => continue,
            "h" => {
                show_aws = true;
                continue;
            }
            "a" => {
                status("In another terminal, check a local GGUF file with");
                status("edgeforager models gpu --verify -- /path/to/model.gguf");
                status("For a local server, add its alias to models.local.json.");
                status("https://github.com/weijianzhg/edgeforager/blob/main/docs/private-model.md");
                status("Press r to refresh after setup.");
                continue;
            }
            _ => (),
        }
        let selected = answer
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| choices.get(i))
            .or_else(|| choices.iter().find(|(id, _)| id == &answer));
        let Some(&(id, _)) = selected else {
            hint("Choose a listed chat model, refresh or press s to set it up later.");
            continue;
        };
        if catalog[id]["backend"] == "external-openai" {
            status("Checking the model ID on your local server…");
            if analyst::check_endpoint(id).is_err() {
                failed = Some(id.to_owned());
                hint("Can't verify that model. Check the server, alias and access key.");
                tip("Your market choices are still here. Retry or pick another model.");
                continue;
            }
            status("Local server confirmed the model ID.");
        }
        return Ok(Some(id.into()));
    }
}

pub(super) fn review(
    p: &mut Value,
    s: &plan::Settings,
    starter: bool,
    edit_alerts: bool,
) -> Result<()> {
    step(3, "Review and save");
    if starter {
        if p["active_chat_model"].is_string() {
            status("Polymarket and Kalshi every 10 minutes. Market Insights every 5 minutes.");
        } else {
            status(
                "Polymarket and Kalshi every 10 minutes. Market Insights installed paused until you add a model.",
            );
        }
        status("Main research starts paused. Manage each watch under Projects.");
    } else {
        status(&format!(
            "{}  ·  every {} seconds",
            s.markets.join(", "),
            s.interval
        ));
    }
    if let Some(id) = p["active_chat_model"].as_str() {
        status(&format!("Research model  ·  {id}"));
    } else if !s.extras.iter().any(|e| e == "event-moves") {
        status("No model selected. You can add one later with edgeforager setup.");
    }
    let can_edit = edit_alerts && io::stdin().is_terminal() && io::stdout().is_terminal();
    loop {
        status(if p["notifications"]["mode"] == "local" {
            "Notifications  ·  Local only"
        } else {
            "Notifications  ·  Configured channel"
        });
        if can_edit {
            status("a  Change notifications in OpenClaw");
        }
        match ask("Save settings? [Y/n]")?.to_ascii_lowercase().as_str() {
            "" | "y" | "yes" => return Ok(()),
            "q" | "quit" | "n" | "no" => bail!(SetupCancelled),
            "a" if can_edit => {
                let alerts = decisions::configure_alerts(&p["notifications"])?;
                p["notifications"] = decisions::notifications(&alerts)?;
            }
            _ => hint("Enter y to save or n to cancel."),
        }
    }
}

pub(super) fn finish(starter: bool, prices_only: bool, model: Option<&str>, hosted: bool) {
    println!(
        "  │
  ╰─ {} {BOLD}Setup complete{RESET}   {} {BOLD}Mo{RESET}  See you in the dashboard!

  {BOLD}Next steps{RESET}",
        marker("✓"),
        marker("✦")
    );
    if starter && model.is_none() {
        println!(
            "  Polymarket and Kalshi are ready. To use Market Insights, choose a model with edgeforager setup, then enable it under Projects."
        );
    } else if !prices_only && model.is_none() {
        println!("  Add a model before starting research with edgeforager setup.");
    } else if !prices_only && hosted {
        println!("  Choose your AWS region in Findings before running a paid scan.");
    } else if !prices_only {
        println!("  Preview public requests with edgeforager collect --dry-run.");
    }
    println!("  Run {BOLD}edgeforager dashboard{RESET} and visit http://127.0.0.1:18895/");
    if prices_only || starter {
        println!("  Preview enabled public requests with edgeforager watch --dry-run.");
        println!("  Choose Start research to record the first prices.");
        if starter && model.is_some() {
            println!("  Open Market Insights under Findings and select Live to see your scans.");
        }
    }
    println!("  Live scans need a connected OpenShell gateway.");
}
