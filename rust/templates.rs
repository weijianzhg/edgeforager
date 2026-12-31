//! An offline catalogue and a narrow import format, separate from the profile
//! and the internal Settings schema. Agent writes require explicit commands.
pub(crate) mod agent;
use crate::{
    mandates,
    plan::{Benchmark, RSS, Settings},
    sources::scheduled::Plugin,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(clap::Subcommand)]
pub(crate) enum Commands {
    /// Private local agent adapter. Read one JSON request from stdin.
    Agent,
    /// Write the bundled Pi extension and OpenClaw plugin to a new directory
    ExportAgent { directory: PathBuf },
    /// Search bundled templates by name, question, author or feed
    Search {
        query: Option<String>,
        /// Search a local directory of JSON templates instead
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Validate a template and show instructions, public requests and requirements
    Preview {
        /// Built-in ID or local .json file
        source: String,
        /// Show the template and exact public plan as JSON
        #[arg(long)]
        json: bool,
    },
    /// Add a paused copy to the current profile. Review it before enabling.
    Install {
        /// Built-in ID or local .json file
        source: String,
    },
}

macro_rules! catalogue {
    ($($id:literal),*) => {
        &[$(($id, include_bytes!(concat!("../mandates/", $id, ".json")) as &[u8])),*]
    };
}
const BUILTIN: &[(&str, &[u8])] = catalogue!(
    "base-price-gap",
    "gold-silver",
    "inflation-surprises",
    "market-insights",
    "prediction-prices",
    "semiconductors"
);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    version: u8,
    name: String,
    author: String,
    license: String,
    question: String,
    method: String,
    invalidation: String,
    example_output: String,
    interval_seconds: u64,
    feeds: Feeds,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Feeds {
    Quotes {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        market_insights: bool,
        #[serde(default)]
        stocks: Vec<String>,
        #[serde(default)]
        commodities: Vec<String>,
        #[serde(default)]
        benchmark: Option<Benchmark>,
        #[serde(default)]
        rss: Vec<String>,
        #[serde(default)]
        fred: Vec<String>,
    },
    PriceAlerts {
        news: bool,
    },
    Base {},
}

impl Template {
    fn instructions(&self) -> String {
        format!(
            "{}\n\n{}\n\n{}",
            self.question, self.method, self.invalidation
        )
    }

    fn settings(&self) -> Result<Settings> {
        ensure!(self.version == 1, "Use template version 1.");
        // Allow international text but keep terminal controls, direction
        // overrides, links and markup out of the review screen.
        static UNSAFE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"[\p{C}\p{Zl}\p{Zp}<>`]|://|\$\(").unwrap()
        });
        for (field, text) in [
            ("name", &self.name),
            ("author", &self.author),
            ("license", &self.license),
            ("question", &self.question),
            ("method", &self.method),
            ("invalidation", &self.invalidation),
            ("example_output", &self.example_output),
        ] {
            ensure!(
                !text.is_empty()
                    && text.trim() == text
                    && !UNSAFE.is_match(text)
                    && !crate::public_text::hostile(text),
                "Use plain single-line research text for {field}. Remove commands, markup, hidden characters and surrounding spaces."
            );
        }
        ensure!(
            self.name.chars().count() <= 80 && self.instructions().len() <= 4096,
            "Use up to 80 characters for the name and 4096 bytes for the combined instructions."
        );
        let min = if matches!(self.feeds, Feeds::PriceAlerts { .. }) {
            600
        } else {
            60
        };
        ensure!(
            (min..=86400).contains(&self.interval_seconds),
            "Choose a scan interval of {min}–86400 seconds."
        );
        let mut settings = Settings {
            markets: vec![],
            stocks: vec![],
            commodities: vec![],
            event_ids: vec![],
            event_limit: 30,
            hacker_news: false,
            topics: vec![],
            rss: vec![],
            extras: vec![],
            benchmark: Benchmark::default(),
            plugins: vec![],
            base_status: false,
            interval: self.interval_seconds,
            briefing: false,
            calendar: None,
            news_interval: self.interval_seconds,
            retention_days: 0, // Set from the current profile under the roster lock.
        };
        match &self.feeds {
            Feeds::Quotes {
                market_insights,
                stocks,
                commodities,
                benchmark,
                rss,
                fred,
            } => {
                ensure!(
                    !stocks.is_empty() || !commodities.is_empty(),
                    "Supply stocks or commodities."
                );
                if *market_insights {
                    settings.extras.push("market-insights".into());
                }
                if !stocks.is_empty() {
                    settings.markets.push("stocks".into());
                    settings.stocks = stocks.clone();
                }
                if !commodities.is_empty() {
                    settings.markets.push("commodities".into());
                    settings.commodities = commodities.clone();
                }
                if let Some(symbol) = benchmark {
                    ensure!(!stocks.is_empty(), "A benchmark needs a stock or ETF.");
                    settings.benchmark = *symbol;
                    settings.extras.push("tech-index".into());
                }
                settings.rss = rss.clone();
                for id in fred {
                    ensure!(
                        (1..=32).contains(&id.len())
                            && id
                                .bytes()
                                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_'),
                        "Use a FRED series ID of 1–32 uppercase letters, digits or underscores."
                    );
                    settings.plugins.push(Plugin {
                        provider: "fred".into(),
                        action: "fred_signal".into(),
                        params: serde_json::Map::from_iter([("series_id".into(), json!(id))]),
                    });
                }
            }
            Feeds::PriceAlerts { news } => {
                settings.markets.push("prediction-markets".into());
                settings.extras.push("event-moves".into());
                if *news {
                    settings.extras.push("event-news".into());
                }
            }
            Feeds::Base {} => settings.markets.push("crypto".into()),
        }
        settings.plan("", true)?;
        Ok(settings)
    }

    fn disclosures(&self) -> Vec<String> {
        let mut notes = vec!["Live scans require OpenShell. Providers see public requests, your IP address and timing.".into()];
        match &self.feeds {
            Feeds::Quotes {
                market_insights,
                stocks,
                commodities,
                benchmark,
                rss,
                fred,
            } => {
                let mut symbols = stocks.clone();
                symbols.extend_from_slice(commodities);
                if let Some(symbol) = benchmark {
                    symbols.push(symbol.symbol().into());
                }
                notes.push(format!("Yahoo Finance quotes for {}", symbols.join(", ")));
                if *market_insights {
                    notes.push("Market Insights collects five-minute bars and uses your configured chat model to prioritize and review findings against the instructions.".into());
                    return notes;
                }
                for (key, url) in RSS {
                    if rss.iter().any(|id| id == key) {
                        notes.push(format!("RSS from {url}"));
                    }
                }
                if !fred.is_empty() {
                    notes.push(format!("FRED access for {}", fred.join(", ")));
                }
            }
            Feeds::PriceAlerts { news } => {
                notes.push("Polymarket and Kalshi price and depth checks can make hundreds of requests per scan. Fixed rules run without a model. Template text cannot change thresholds.".into());
                if *news {
                    notes.push(format!(
                        "Google News searches for {}",
                        crate::feed::NEWS_TOPICS.join(", ")
                    ));
                }
                return notes;
            }
            Feeds::Base {} => notes.push(format!(
                "WETH/USDC quotes from {} with extra checks after price gaps.",
                crate::feed::BASE
            )),
        }
        notes.push("Requires a configured model. Hosted models can receive private instructions and evidence and may incur charges.".into());
        notes
    }

    fn preview(&self, settings: &Settings, json_output: bool) -> Result<()> {
        let notes = self.disclosures();
        if json_output {
            let plan = settings.plan("", true)?;
            println!(
                "{:#}",
                json!({"template":self, "public_plan":plan, "disclosures":notes, "enabled":false})
            );
        } else {
            println!("{} · {} · {}", self.name, self.author, self.license);
            println!(
                "\nQuestion\n{}\n\nMethod\n{}\n\nWhen to reconsider\n{}\n\nExample output\n{}",
                self.question, self.method, self.invalidation, self.example_output
            );
            println!("\nEvery {} seconds once enabled", self.interval_seconds);
            for note in notes {
                println!("  • {note}");
            }
            println!(
                "Installs paused. Review the instructions, feeds and your existing alert settings before enabling."
            );
        }
        Ok(())
    }
}

pub(crate) fn market_instructions() -> Result<String> {
    Ok(read_template("market-insights")?.instructions())
}

pub(crate) fn market_starter(retention_days: u64) -> Result<mandates::Mandate> {
    let entry = read_template("market-insights")?;
    let mut settings = entry.settings()?;
    settings.retention_days = retention_days;
    Ok(mandates::Mandate {
        agent: None,
        built_in: true,
        id: uuid::Uuid::new_v4().simple().to_string(),
        enabled: true,
        question: entry.instructions(),
        name: entry.name,
        settings,
    })
}

fn read_template(source: &str) -> Result<Template> {
    if let Some((_, raw)) = BUILTIN.iter().find(|(id, _)| *id == source) {
        return Ok(serde_json::from_slice(raw)?);
    }
    let path = Path::new(source);
    ensure!(
        source.ends_with(".json") && !source.contains("://"),
        "Use a built-in ID or a local .json file. Run edgeforager mandates search."
    );
    let file = fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .context("Could not open local template. Use a regular file.")?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 16384,
        "Use a regular JSON file no larger than 16 KiB."
    );
    let mut data = vec![];
    file.take(16385).read_to_end(&mut data)?;
    ensure!(data.len() <= 16384, "Template exceeds 16 KiB.");
    // Do not echo uncontrolled field names or terminal escape sequences.
    serde_json::from_slice(&data).map_err(|err| anyhow::anyhow!(
        "Invalid template at line {}, column {}. Check field names and types in docs/mandates.md.",
        err.line(), err.column()
    ))
}

fn search(query: String, dir: Option<PathBuf>) -> Result<()> {
    let sources = if let Some(dir) = dir {
        let mut paths = vec![];
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "json") {
                paths.push(
                    path.into_os_string()
                        .into_string()
                        .ok()
                        .context("Use UTF-8 file names.")?,
                );
            }
        }
        paths.sort();
        paths
    } else {
        BUILTIN.iter().map(|(id, _)| id.to_string()).collect()
    };
    let query = query.to_lowercase();
    let mut count = 0;
    for source in sources {
        let entry = read_template(&source).with_context(|| format!("Checking {source:?}"))?;
        entry
            .settings()
            .with_context(|| format!("Checking {source:?}"))?;
        if source.to_lowercase().contains(&query)
            || serde_json::to_string(&entry)?
                .to_lowercase()
                .contains(&query)
        {
            println!(
                "{}  {}\n  {}",
                source.escape_debug(),
                entry.name,
                entry.question
            );
            count += 1;
        }
    }
    if count == 0 {
        println!("No matching templates.");
    }
    Ok(())
}

impl Commands {
    pub(crate) fn run(self) -> Result<()> {
        match self {
            Self::Agent => agent::run(),
            Self::ExportAgent { directory } => agent::export(&directory),
            Self::Search { query, dir } => search(query.unwrap_or_default(), dir),
            Self::Preview { source, json } => {
                let entry = read_template(&source)?;
                entry.preview(&entry.settings()?, json)
            }
            Self::Install { source } => {
                let entry = read_template(&source)?;
                let settings = entry.settings()?;
                entry.preview(&settings, false)?;
                mandates::install_template(&entry.name, &entry.instructions(), settings)?;
                println!(
                    "\nInstalled paused. Open Projects → {} in the dashboard to review it.",
                    entry.name
                );
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bundled_templates_validate_and_keep_instructions_private() -> Result<()> {
        for (id, _) in BUILTIN {
            let entry = read_template(id)?;
            let settings = entry.settings()?;
            let plan = serde_json::to_string(&settings.plan("", true)?)?;
            for private in [
                entry.question,
                entry.method,
                entry.invalidation,
                entry.example_output,
                entry.author,
            ] {
                assert!(!plan.contains(&private), "{id}");
            }
        }
        Ok(())
    }
}
