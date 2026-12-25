//! Shared desktop commands. Only the private analyst can start OpenShell workers.
#[cfg(analyst_host)]
mod private;

use crate::{
    home,
    plan::{self, Settings, split},
    research,
};
use anyhow::{Result, ensure};
use clap::{Args, Parser, Subcommand};
use serde_json::Value as V;
use std::io;

const ABOUT: &str = if cfg!(analyst_host) {
    "Private market research with OpenShell and OpenClaw"
} else {
    "EdgeForager — guided market research with automatic hardware detection"
};

#[cfg(analyst_host)]
#[derive(Parser)]
#[command(
    name = "edgeforager",
    version,
    about = ABOUT
)]
enum Analyst {
    #[command(flatten)]
    Private(private::Cmd),
    #[command(flatten)]
    Shared(Cmd),
}

#[derive(Parser)]
#[command(
    name = "edgeforager",
    version,
    about = ABOUT,
    after_help = "For OpenShell scans and Telegram alerts, install the private analyst on Linux or Apple silicon."
)]
enum Desktop {
    /// Run the guided setup wizard (detects your GPU and connects a model)
    #[command(alias = "init")]
    Setup {
        /// Skip the prediction-market watch on first setup
        #[arg(long)]
        no_starter: bool,
        /// Show hardware guidance and OpenClaw routes without starting setup
        #[arg(long, conflicts_with_all=["symbol","no_starter"])]
        check: bool,
        /// Public ticker to verify with, e.g. NVDA, GC=F or BTC-USD
        #[arg(long)]
        symbol: Option<String>,
    },
    /// Start the saved dashboard or print its private link
    Dashboard,
    /// Analyze the saved public ticker once with the selected OpenClaw model
    Run,
    /// Start the background dashboard with your saved prediction-market watch
    Watch,
    #[command(flatten)]
    Shared(Cmd),
}

#[derive(Subcommand)]
enum Cmd {
    #[command(flatten)]
    Maintenance(crate::live::Maintenance),
    /// Guided live quote analysis through your OpenClaw models
    Live(crate::live::Live),
    /// Public market data, topic snapshots and MCP (optional)
    Sources(crate::sources::Sources),
    /// Plan public inputs privately. Reads stdin when the question is omitted.
    Evidence {
        #[arg(long)]
        question: Option<String>,
        #[cfg(analyst_host)]
        /// Optional managed local model for semantic extraction
        #[arg(long)]
        model: Option<String>,
    },
    /// Show or edit the public collection plan
    Collection(Collection),
    /// Preview public requests with --dry-run or collect through OpenShell (private analyst)
    Collect {
        #[arg(long, default_value = "")]
        asset_class: String,
        #[arg(long)]
        #[cfg_attr(not(analyst_host), arg(required = true))]
        dry_run: bool,
        #[cfg(analyst_host)]
        #[arg(long)]
        live_decision: bool,
    },
    /// Replay a declarative idea on historical data
    Backtest(research::BacktestArgs),
    /// Score a signal and target against common controls offline
    ScorePanel(research::ScorePanel),
    /// Validate a Base hypothesis (--offline for host-only replay)
    Validate(research::validation::Args),
}
#[derive(Args, Default, PartialEq)]
struct Collection {
    /// Comma-separated stocks, commodities, prediction-markets or crypto
    #[arg(long, alias = "interests")]
    markets: Option<String>,
    #[arg(long)]
    venues: Option<String>,
    #[arg(long)]
    stocks: Option<String>,
    #[arg(long)]
    commodities: Option<String>,
    #[arg(long)]
    event_ids: Option<String>,
    #[arg(long)]
    event_limit: Option<usize>,
    /// Public search terms separated by commas. An empty list uses market defaults
    #[arg(long)]
    topics: Option<String>,
    #[arg(long)]
    hacker_news: Option<bool>,
    /// Supplemental feeds (macro,releases,books,execution,reference,tech-index,downloads,event-moves,event-news)
    /// Use event-moves alone for venue context. Add event-news for Google News on every catalogue scan.
    #[arg(long)]
    extras: Option<String>,
    /// Approved news feeds (fed,cpi,jobs,markets,hn,openai,anthropic,google-ai,huggingface,coreweave,oracle,lab-usage). Use an empty string to disable
    #[arg(long)]
    rss: Option<String>,
    #[arg(long)]
    base_status: Option<bool>,
    /// Target scan interval in seconds
    #[arg(long)]
    interval: Option<u64>,
    /// Target discussion, status and RSS interval in seconds
    #[arg(long)]
    news_interval: Option<u64>,
    /// Expire this runtime's public snapshots and news on successful scans. 0 keeps history
    #[arg(long)]
    retention_days: Option<u64>,
    /// Show the resulting public settings without writing
    #[arg(long)]
    dry_run: bool,
}
impl Collection {
    fn base(&self) -> Result<Settings> {
        // An explicit selection repairs pre-migration profiles where setup
        // stored the default Base venue alongside a different interest.
        if (self.markets.is_some() || self.venues.is_some())
            && !home().join("collection.json").try_exists()?
        {
            return Settings::defaults();
        }
        Settings::load()
    }
    fn apply(&self, s: &mut Settings) -> Result<()> {
        if self.markets.is_some() || self.venues.is_some() {
            let markets = self
                .markets
                .as_deref()
                .map(split)
                .unwrap_or_else(|| vec!["all".into()]);
            s.markets = plan::select(&markets, &split(self.venues.as_deref().unwrap_or_default()))?;
        }
        for (value, out) in [
            (&self.stocks, &mut s.stocks),
            (&self.commodities, &mut s.commodities),
            (&self.event_ids, &mut s.event_ids),
            (&self.topics, &mut s.topics),
            (&self.rss, &mut s.rss),
            (&self.extras, &mut s.extras),
        ] {
            if let Some(v) = value {
                *out = split(v);
            }
        }
        s.event_limit = self.event_limit.unwrap_or(s.event_limit);
        s.base_status = self.base_status.unwrap_or(s.base_status);
        s.hacker_news = self.hacker_news.unwrap_or(s.hacker_news);
        s.interval = self.interval.unwrap_or(s.interval);
        s.news_interval = self.news_interval.unwrap_or(s.news_interval);
        s.retention_days = self.retention_days.unwrap_or(s.retention_days);
        s.validate()?;
        let plan = s.plan("", true)?;
        if let Some(input) = &self.venues {
            let venues = split(input);
            let has = |key: &str| venues.iter().any(|v| v == key);
            ensure!(
                !has("kalshi") || plan.event_moves(),
                "Kalshi requires the event-moves preset together with Polymarket."
            );
            ensure!(
                !plan.event_moves() || venues.is_empty() || (has("polymarket") && has("kalshi")),
                "This preset scans both venues. Omit --venues or select polymarket,kalshi."
            );
        }
        Ok(())
    }
    fn run(&self) -> Result<()> {
        let mut s = self.base()?;
        let old = serde_json::to_value(&s)?;
        self.apply(&mut s)?;
        let changed =
            old != serde_json::to_value(&s)? || self.markets.is_some() || self.venues.is_some();
        if changed && !self.dry_run {
            s.save()?;
            eprintln!("Saved public settings. Providers can see requested symbols and topics.")
        }
        println!("{}", serde_json::to_string_pretty(&s)?);
        Ok(())
    }
}

pub fn run() -> Result<()> {
    // The analyst launcher runs the checkout/package binary. Its
    // installed desktop copy uses the shared desktop commands.
    #[cfg(analyst_host)]
    if !crate::live::is_installed_desktop() {
        let command = Analyst::parse();
        let _resources = crate::live::installed_analyst()
            .map(|_| crate::bundle::unpack())
            .transpose()?;
        return match command {
            Analyst::Private(command) => private::run(command),
            Analyst::Shared(command) => shared(command),
        };
    }
    use crate::live::Live;
    match Desktop::parse() {
        Desktop::Setup { check: true, .. } => Live::for_check().run(),
        Desktop::Setup {
            no_starter, symbol, ..
        } => Live::for_setup(no_starter, symbol).run(),
        Desktop::Dashboard => crate::live::start_dashboard(),
        Desktop::Run => Live::default().run(),
        Desktop::Watch => crate::live::start_watch(),
        Desktop::Shared(command) => shared(command),
    }
}

fn shared(command: Cmd) -> Result<()> {
    match command {
        Cmd::Maintenance(command) => return command.run(),
        Cmd::Live(args) => args.run()?,
        Cmd::Sources(args) => args.run()?,
        Cmd::Evidence {
            question,
            #[cfg(analyst_host)]
            model,
        } => {
            use std::io::Read;
            let q = match question {
                Some(s) => s,
                None => io::read_to_string(io::stdin().take(4097))?,
            };
            ensure!(
                !q.trim().is_empty() && q.len() <= 4096,
                "Supply a question of 1 to 4096 bytes"
            );
            let hints = V::Null;
            #[cfg(analyst_host)]
            let hints = match model {
                Some(id) => crate::analyst::Analyst::new(&id, None)?.evidence_hints(q.trim())?,
                None => hints,
            };
            println!(
                "{:#}",
                crate::evidence::suggest(q.trim(), &Settings::load()?, &hints)?
            );
        }
        Cmd::Collection(c) => c.run()?,
        Cmd::Collect {
            asset_class,
            dry_run,
            #[cfg(analyst_host)]
            live_decision,
        } => {
            let settings = Settings::load()?;
            let p = settings.plan(&asset_class, true)?;
            if dry_run {
                println!("{}", serde_json::to_string_pretty(&p)?)
            } else {
                #[cfg(analyst_host)]
                private::collect(&settings, &p, live_decision)?;
                #[cfg(not(analyst_host))]
                anyhow::bail!(
                    "Collection requires the private analyst and OpenShell. Use --dry-run to preview."
                );
            }
        }
        Cmd::Validate(a) => research::validation::cli(a)?,
        Cmd::Backtest(a) => research::backtest(a)?,
        Cmd::ScorePanel(a) => research::score_panel(a)?,
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_contract() {
        use clap::CommandFactory;
        Desktop::command().debug_assert();
        #[cfg(analyst_host)]
        {
            Analyst::command().debug_assert();
            for args in [
                &["setup"][..],
                &["dashboard"],
                &["run"],
                &["watch"],
                &["alerts", "pair"],
                &["alerts", "test"],
            ] {
                let input = std::iter::once("edgeforager").chain(args.iter().copied());
                assert!(matches!(
                    Analyst::try_parse_from(input).unwrap(),
                    Analyst::Private(_)
                ));
            }
        }
    }
}
