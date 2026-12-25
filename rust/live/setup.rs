//! Interactive desktop onboarding. Only the approved first analysis tests a
//! model. Listing models never establishes that a local server is running.
use super::{Route, Stage, autostart, catalog, dashboard, openclaw_command, request, watch};
use crate::{home, starter, system::HardwareProfile};
use anstream::{eprintln, println};
use anyhow::{Result, bail};
use serde_json::Value;

use crate::wizard::{self, ACCENT, GOLD, GREEN, RESET, SetupCancelled, ask, hint, status, step};

fn configure(hardware: &HardwareProfile) -> Result<()> {
    status(hardware.os.local_model_hint());
    status("Hosted model? Sign in to your provider in OpenClaw.");
    status("OpenClaw may change your default model.");
    loop {
        match ask("Continue to OpenClaw settings? [Y/n]")?
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "y" | "yes" => break,
            "n" | "no" => return Ok(()),
            "q" | "quit" => bail!(SetupCancelled),
            _ => hint("Enter y or n."),
        }
    }
    if !openclaw_command()?
        .args(["configure", "--section", "model"])
        .status()
        .is_ok_and(|s| s.success())
    {
        hint("OpenClaw setup didn't finish. Try again or pick another model.");
    }
    Ok(())
}

fn choose(hardware: &HardwareProfile, failed: Option<&str>) -> Result<Route> {
    step(1, "Choose a model");
    openclaw_command()?; // Provide install instructions if the CLI is missing.
    'refresh: loop {
        status("Checking OpenClaw for text models…");
        let mut models = match catalog(hardware.recommends_local()) {
            Ok(models) => models,
            Err(_) => {
                hint("Couldn't read the model list. Check `openclaw models list`.");
                Vec::new()
            }
        };
        models.sort_by_key(|m| !m.is_default());
        let mut limit = 5;
        loop {
            let shown = models.len().min(limit);
            if models.is_empty() {
                status("No text models to choose from yet.");
                status("Add a local server or sign in to a hosted provider.");
            } else {
                for (i, m) in models.iter().take(shown).enumerate() {
                    let kind = m.kind();
                    let tag = if Some(m.key.as_str()) == failed {
                        format!("  {GOLD}last check failed{RESET}")
                    } else if m.is_default() {
                        "  ·  OpenClaw default".into()
                    } else {
                        String::new()
                    };
                    eprintln!("  │  {ACCENT}{}{RESET}  {}  ·  {kind}{tag}", i + 1, m.key);
                }
                if shown < models.len() {
                    eprintln!("  │  {ACCENT}m{RESET}  Show all {} models", models.len());
                }
                if models.iter().take(shown).any(|m| m.local) {
                    status("Local models need a running server with the model loaded.");
                }
            }
            eprintln!(
                "  │\n  │  {ACCENT}a{RESET}  Add a model in OpenClaw    {ACCENT}r{RESET}  Refresh    {ACCENT}q{RESET}  Quit"
            );
            let label = if shown == 0 {
                "Choose an action [a]"
            } else if failed.is_some() {
                "Choose a model number"
            } else {
                "Choose a model number [1]"
            };
            let mut reply = ask(label)?;
            if reply.is_empty() && shown == 0 {
                reply = "a".into();
            }
            match reply.to_ascii_lowercase().as_str() {
                "q" | "quit" => bail!(SetupCancelled),
                "a" => {
                    configure(hardware)?;
                    continue 'refresh;
                }
                "r" => continue 'refresh,
                "m" if shown < models.len() => {
                    limit = models.len();
                    continue;
                }
                _ => (),
            }
            let index = if reply.is_empty() && failed.is_none() && shown > 0 {
                Some(0)
            } else if let Ok(n) = reply.parse::<usize>() {
                n.checked_sub(1).filter(|i| *i < shown)
            } else {
                models.iter().position(|m| m.key == reply)
            };
            if let Some(i) = index {
                return Ok(models.remove(i));
            }
            hint("Choose a listed option or press r to refresh.");
        }
    }
}

fn first_analysis(
    mut symbol: Option<String>,
    mut pick: impl FnMut(Option<&str>) -> Result<Route>,
    mut prompt: impl FnMut(&str) -> Result<String>,
    mut attempt: impl FnMut(&Route, &str) -> Result<Value, (Stage, anyhow::Error)>,
) -> Result<Value> {
    let mut route = pick(None)?;
    'review: loop {
        step(2, "Run your first analysis");
        let input = match symbol.take() {
            Some(value) => value,
            None => prompt("Public ticker [NVDA]")?,
        };
        let ticker = if input.is_empty() {
            "NVDA".into()
        } else {
            input.to_ascii_uppercase()
        };
        if super::ticker_plan(&ticker).validate().is_err() {
            hint("Enter a public ticker such as NVDA, BTC-USD or GC=F.");
            continue;
        }
        status(&format!("Yahoo Finance receives {ticker}."));
        status("OpenClaw sends the public quote and a fixed question to");
        status(&format!("{}  ·  {}", route.key, route.kind()));
        if !route.local {
            hint("Hosted inference may incur charges.");
        }
        status("The dashboard refreshes quotes in the background every 5 minutes.");
        status("Model calls are manual.");
        loop {
            match prompt("Run one analysis now? [y/N]  ·  b Change model")?
                .to_ascii_lowercase()
                .as_str()
            {
                "y" | "yes" => break,
                "b" => {
                    symbol = Some(ticker);
                    route = pick(None)?;
                    continue 'review;
                }
                "" | "n" | "no" | "q" | "quit" => {
                    bail!(SetupCancelled)
                }
                _ => hint("Enter y to run, n to cancel or b to choose a model."),
            }
        }
        status("Checking OpenClaw settings…");
        let stage = match attempt(&route, &ticker) {
            Ok(report) => return Ok(report),
            Err((stage, _)) => stage,
        };
        symbol = Some(ticker);
        match stage {
            Stage::Policy => {
                hint("Couldn't confirm that model fallbacks are off. No request sent.");
                status(
                    "Check `openclaw models fallbacks list` and use a profile without fallbacks.",
                );
            }
            Stage::Quote => {
                hint("No quote received. Check the ticker or connection. No model call made.");
                symbol = None;
            }
            Stage::Model => {
                hint(&format!("Couldn't verify a response from {}.", route.key));
                if route.local {
                    status("Start the local server and load this model, or choose another.");
                } else {
                    status("Check your provider sign-in and model access in OpenClaw.");
                }
            }
        }
        status("Your EdgeForager settings are unchanged.");
        loop {
            match prompt("r Retry  ·  b Choose a model  ·  q Quit")?
                .to_ascii_lowercase()
                .as_str()
            {
                "r" => break,
                "b" => {
                    let failed = matches!(stage, Stage::Model).then_some(route.key.as_str());
                    route = pick(failed)?;
                    break;
                }
                "q" | "quit" => bail!(SetupCancelled),
                _ => hint("Enter r, b or q."),
            }
        }
    }
}

pub(super) fn run(symbol: Option<String>, no_starter: bool) -> Result<()> {
    let hardware = wizard::header("Quote monitor");
    status(if hardware.recommends_local() {
        "A local model is a good fit for this machine."
    } else {
        "A hosted model is a good fit for this machine."
    });
    status("Credentials stay in OpenClaw.");
    let report = first_analysis(
        symbol,
        |failed| choose(&hardware, failed),
        ask,
        |route, ticker| request(route, ticker, true),
    )?;
    eprintln!("  {GREEN}✓  Model verified{RESET}");
    step(3, "Set up your dashboard");
    let profile = home();
    let enable_watch = !no_starter && starter::fresh(&profile)? && wizard::watch_prompt()?;
    status("Starting the dashboard…");
    let url = dashboard::save_and_start(&profile, &report)?;
    if enable_watch {
        watch::initialize(&profile)?;
        status("Market watch enabled. Manage it with live starter --help.");
    }
    let startup = autostart::prompt().unwrap_or_else(|error| {
        hint(&format!("Could not confirm automatic startup. {error:#}"));
        "check with live autostart status"
    });
    let cli = hardware.os.cli_command();
    let ticker = report["symbol"].as_str().unwrap_or_default();
    let model = report["model"].as_str().unwrap_or_default();
    println!(
        "  │
  {GREEN}╰─ ✓ Setup complete{RESET}  ·  {ticker}  ·  {model}
     Running in the background  ·  Start at sign-in {startup}

  {ACCENT}Bookmark your private dashboard{RESET}
  {url}

  Find the link again
  {cli} live status

  Stop the dashboard
  {cli} live stop\n"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn model(local: bool) -> Route {
        serde_json::from_value(json!({
            "key": if local { "loop/test" } else { "demo/example" },
            "local": local, "available": true, "input": "text"
        }))
        .unwrap()
    }

    #[test]
    fn offline_local_model_can_be_retried_then_switched_without_losing_ticker() -> Result<()> {
        let mut answers = ["msft", "y", "r", "yes", "b", "y"].into_iter();
        let mut attempts = Vec::new();
        let mut picks = 0;
        let report = first_analysis(
            None,
            |failed| {
                picks += 1;
                assert_eq!(failed, (picks == 2).then_some("loop/test"));
                Ok(model(picks == 1))
            },
            |_| Ok(answers.next().unwrap().into()),
            |route, ticker| {
                assert_eq!(ticker, "MSFT");
                attempts.push(route.key.clone());
                if route.local {
                    Err((Stage::Model, anyhow::anyhow!("server offline")))
                } else {
                    Ok(json!({"symbol":ticker,"model":route.key}))
                }
            },
        )?;
        assert_eq!(attempts, ["loop/test", "loop/test", "demo/example"]);
        assert_eq!(report["model"], "demo/example");
        assert_eq!(picks, 2);
        assert!(answers.next().is_none());
        Ok(())
    }

    #[test]
    fn previous_consent_never_authorizes_another_attempt() {
        for action in ["r", "b"] {
            let mut answers = ["y", action, ""].into_iter();
            let mut attempts = 0;
            let result = first_analysis(
                Some("NVDA".into()),
                |failed| Ok(model(failed.is_none())),
                |_| Ok(answers.next().unwrap().into()),
                |route, _| {
                    assert!(route.local);
                    attempts += 1;
                    Err((Stage::Model, anyhow::anyhow!("unverified")))
                },
            );
            assert!(result.is_err());
            assert_eq!(attempts, 1);
            assert!(answers.next().is_none());
        }
    }

    #[test]
    fn quote_retry_can_change_ticker_without_reselecting_the_model() -> Result<()> {
        let mut answers = ["y", "r", "aapl", "y"].into_iter();
        let mut picks = 0;
        let report = first_analysis(
            Some("BAD".into()),
            |_| {
                picks += 1;
                Ok(model(true))
            },
            |_| Ok(answers.next().unwrap().into()),
            |_, ticker| match ticker {
                "BAD" => Err((Stage::Quote, anyhow::anyhow!("no quote"))),
                _ => Ok(json!({"symbol":ticker})),
            },
        )?;
        assert_eq!(picks, 1);
        assert_eq!(report["symbol"], "AAPL");
        Ok(())
    }
}
