//! Terminal controls for analyst setup.
mod mo;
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

pub const BOLD: &str = "\x1b[1m";
pub const RESET: &str = "\x1b[0m";

fn rich_color() -> bool {
    std::env::var("TERM").is_ok_and(|s| s.contains("256color"))
        || std::env::var("COLORTERM").is_ok_and(|s| matches!(s.as_str(), "truecolor" | "24bit"))
}

// Keep all instructions in the user's foreground color. Only decorative
// markers borrow Mo's lavender, so a light terminal stays legible too.
pub fn marker(symbol: &str) -> String {
    if rich_color() {
        format!("\x1b[38;5;141m{symbol}{RESET}")
    } else {
        symbol.to_owned()
    }
}

pub fn step(number: u8, name: &str) {
    eprintln!(
        "  │\n  {}  {number} of 3   {BOLD}{name}{RESET}",
        marker("◆")
    );
}

pub fn status(text: &str) {
    eprintln!("  │  {text}");
}

pub fn hint(text: &str) {
    eprintln!("  │  {BOLD}!{RESET}  {text}");
}

pub fn ask(label: &str) -> Result<String> {
    anstream::eprint!("  {}  {BOLD}{label}{RESET} ", marker("◇"));
    io::stderr().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        bail!(SetupCancelled);
    }
    Ok(line.trim().to_owned())
}

pub fn header() {
    mo::welcome();
    let hardware = system::detect();
    eprintln!(
        "  ╭─ {}  ·  {}",
        hardware.platform_label(),
        hardware.hardware_summary()
    );
}

pub fn tip(text: &str) {
    eprintln!("  │  {} {BOLD}Mo{RESET}  {text}", marker("✦"));
}

pub fn watch_prompt() -> Result<bool> {
    status("Two optional starter watches");
    status("Market Insights  ·  22 Yahoo Finance symbols every 5 minutes");
    status("Polymarket and Kalshi  ·  every 10 minutes with Google News");
    status(
        "Scans can make hundreds of public requests. Polymarket and Kalshi runs without a model; Market Insights uses your configured chat model. Neither trades.",
    );
    loop {
        let reply = ask("Enable both watches? [Y/n]")?;
        if matches!(reply.to_ascii_lowercase().as_str(), "q" | "quit") {
            bail!(SetupCancelled);
        }
        match starter::consent(&reply) {
            Ok(enabled) => return Ok(enabled),
            Err(_) => hint("Enter y or n."),
        }
    }
}
