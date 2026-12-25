//! Shared terminal controls for analyst and quote monitor setup.
use crate::{starter, system};
use anstream::eprintln;
use anyhow::{Result, bail};
use std::io::{self, Write};

#[derive(Debug)]
pub(crate) struct SetupCancelled;

impl std::fmt::Display for SetupCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Setup cancelled. Your EdgeForager settings are unchanged.")
    }
}

impl std::error::Error for SetupCancelled {}

pub const ACCENT: &str = "\x1b[1;36m";
pub const GREEN: &str = "\x1b[1;32m";
pub const GOLD: &str = "\x1b[1;33m";
pub const RESET: &str = "\x1b[0m";

pub fn step(number: u8, name: &str) {
    eprintln!("  │\n  {ACCENT}◆  {number} of 3{RESET}   {GOLD}{name}{RESET}\n  │");
}

pub fn status(text: &str) {
    eprintln!("  │  {text}");
}

pub fn hint(text: &str) {
    eprintln!("  │  {GOLD}!{RESET} {text}");
}

pub fn ask(label: &str) -> Result<String> {
    read(&format!("  {ACCENT}◇  {label}{RESET}"))
}

pub fn read(label: &str) -> Result<String> {
    anstream::eprint!("{label} ");
    io::stderr().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        bail!(SetupCancelled);
    }
    Ok(line.trim().to_owned())
}

pub fn header(title: &str) -> system::HardwareProfile {
    eprintln!("\n  {ACCENT}╭─ EdgeForager{RESET}  /  {title}");
    let hardware = system::detect();
    status(&format!(
        "{}  ·  {}",
        hardware.platform_label(),
        hardware.hardware_summary()
    ));
    hardware
}

pub fn watch_prompt() -> Result<bool> {
    status("Optional watch  ·  Polymarket and Kalshi every 10 minutes");
    status("Each scan can make hundreds of public requests, including fixed");
    status("Google News searches. The watch never calls a model or trades.");
    loop {
        let reply = ask("Enable market watch? [Y/n]")?;
        if matches!(reply.to_ascii_lowercase().as_str(), "q" | "quit") {
            bail!(SetupCancelled);
        }
        match starter::consent(&reply) {
            Ok(enabled) => return Ok(enabled),
            Err(_) => hint("Enter y or n."),
        }
    }
}
