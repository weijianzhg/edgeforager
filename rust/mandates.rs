//! Named local research questions. The original profile and collection remain
//! the default for CLI compatibility. Only a projected Plan goes to the network.
use crate::{digest, home, plan::Settings, profile, read_json, save_json};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::fs::File;

pub const PRIMARY: &str = "default";
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mandate {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub built_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::templates::agent::Binding>,
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub question: String,
    pub settings: Settings,
}
impl Mandate {
    pub(crate) fn relative_rule(&self) -> Option<i64> {
        self.agent.as_ref()?.trails_bps
    }
    fn model_free(&self) -> bool {
        self.relative_rule().is_some() || self.settings.model_free()
    }
    pub(crate) fn accepts_files(&self) -> bool {
        !self.built_in
            && self.agent.is_none()
            && !self.settings.briefing
            && (!self.model_free() || (!self.enabled && self.settings.unconfigured()))
            && !self.settings.market_insights()
    }
    pub fn revision(&self) -> String {
        digest(json!(self).to_string())
    }
    // A private question or name is never an outbound message title. The
    // fallback stays stable across edits, pauses, reordering and restarts.
    pub(crate) fn alert_label(&self) -> String {
        if self.built_in && self.settings.market_insights() {
            "Market Insights".into()
        } else if self.built_in && self.settings.extras.iter().any(|x| x == "event-moves") {
            "Polymarket & Kalshi".into()
        } else if self.id == PRIMARY {
            "Main research".into()
        } else {
            format!("Watch {}", digest(&self.id)[..8].to_ascii_uppercase())
        }
    }
    pub fn view(&self) -> V {
        let mut v = json!(self);
        v["revision"] = json!(self.revision());
        v["alert_label"] = json!(self.alert_label());
        v["accepts_files"] = json!(self.accepts_files());
        v
    }
    pub fn for_analysis(&self, base: &V) -> V {
        let mut p = base.clone();
        p["research_mandate"] = json!(self.question);
        p["mandate_id"] = json!(self.id);
        p["mandate_enabled"] = json!(self.enabled);
        p["mandate_revision"] = json!(self.revision());
        p["mandate_name"] = json!(self.name);
        p
    }
    fn shared_retention(&mut self, main: &Settings) {
        self.settings.retention_days = main.retention_days;
    }
    fn inherit_schedule(&mut self, main: &Settings) {
        self.settings.calendar = main.calendar.clone();
        self.settings.interval = main.interval;
        self.settings.news_interval = main.news_interval;
        self.settings.retention_days = main.retention_days;
    }
}
pub(crate) fn lock() -> Result<File> {
    let file = File::options()
        .create(true)
        .append(true)
        .open(home().join("mandates.lock"))?;
    file.lock()?;
    Ok(file)
}
/// Setup owns the two built-ins. User-created copies have independent settings.
pub fn initialize_starter(mut profile: V, main: &Settings) -> Result<()> {
    use crate::starter;
    let _guard = lock()?;
    ensure!(starter::fresh(&home())?, "Setup changed. Run setup again.");
    let example = Mandate {
        agent: None,
        built_in: true,
        id: uuid::Uuid::new_v4().simple().to_string(),
        name: starter::NAME.into(),
        enabled: true,
        question: "Watch open politics, elections, geopolitics, AI and economic contracts on Polymarket and Kalshi. Flag a relative rise or fall over 15% between successive YES prices for the same contract on the same venue. Both prices must be at least 10¢ and below 90¢. Require at least $100 at each fresh best ask (YES and NO) before fees. Show prices, UTC times, liquidity and the market link. Include a relevant headline from the past 24 hours or venue background when available. Do not infer a cause or recommend a trade.".into(),
        settings: starter::settings(main.retention_days),
    };
    example.settings.plan("", true)?;
    let mut insights = crate::templates::market_starter(main.retention_days)?;
    insights.enabled = profile["active_chat_model"].is_string();
    profile["mandate_enabled"] = json!(false);
    main.save()?;
    save_json(home().join("profile.json"), &profile)?;
    save_json(home().join("mandates.json"), &json!([example, insights]))
}

pub(crate) fn entries(p: &V, main: Settings) -> Result<Vec<Mandate>> {
    let path = home().join("mandates.json");
    let mut extra: Vec<Mandate> = if path.try_exists()? {
        serde_json::from_value(read_json(path)?)?
    } else {
        vec![]
    };
    for m in &mut extra {
        // Bundled mandates follow the installed version. Leave user copies alone.
        if m.built_in && m.settings.market_insights() {
            m.question = crate::templates::market_instructions()?;
        }
        m.shared_retention(&main);
        m.settings.validate_project(!m.enabled)?;
    }
    extra.insert(
        0,
        Mandate {
            agent: None,
            built_in: false,
            id: PRIMARY.into(),
            name: p["mandate_name"].as_str().unwrap_or("Main research").into(),
            enabled: p["mandate_enabled"].as_bool().unwrap_or(true),
            question: p["research_mandate"].as_str().unwrap_or("").into(),
            settings: main,
        },
    );
    Ok(extra)
}
pub fn load() -> Result<Vec<Mandate>> {
    let _guard = lock()?;
    let p = if home().join("profile.json").try_exists()? {
        profile()?
    } else {
        V::Null
    };
    entries(&p, Settings::load()?)
}
// Hold the same lock as save through the file operation so a stale request
// cannot recreate attachments after a mandate has been deleted.
pub(crate) fn with_file_owner<T>(
    id: &str,
    revision: &str,
    operation: impl FnOnce(&Mandate) -> Result<T>,
) -> Result<T> {
    let _guard = lock()?;
    let roster = entries(&profile()?, Settings::load()?)?;
    let owner = roster
        .iter()
        .find(|m| m.id == id && m.revision() == revision)
        .context("Mandate changed or no longer exists. Reload before managing files.")?;
    operation(owner)
}

pub(crate) fn is_prices_only(roster: &[Mandate]) -> bool {
    let mut active = roster.iter().filter(|m| m.enabled).peekable();
    active.peek().is_some() && active.all(|m| m.model_free())
}

// Market Insights needs a model for each review, but can record a missing
// model per mandate without preventing independent price checks from running.
pub fn requires_model_at_start() -> Result<bool> {
    let roster = load()?;
    let independent = roster.iter().any(|m| m.enabled && m.model_free());
    Ok(!independent
        || roster
            .iter()
            .any(|m| m.enabled && !m.model_free() && !m.settings.market_insights()))
}

/// Recheck before starting an enqueued analysis and again before delivery.
pub fn current(id: &str, revision: &str) -> Result<Option<Mandate>> {
    Ok(load()?
        .into_iter()
        .find(|m| m.enabled && m.id == id && m.revision() == revision))
}
/// A template supplies a complete feed selection. Reuse the dashboard's
/// revision check, unique names, provider permissions and atomic roster write.
pub(crate) fn install_template(name: &str, question: &str, settings: Settings) -> Result<V> {
    install_bound(name, question, settings, None)
}
pub(crate) fn install_bound(
    name: &str,
    question: &str,
    settings: Settings,
    binding: Option<crate::templates::agent::Binding>,
) -> Result<V> {
    ensure!(
        home().join("profile.json").is_file(),
        "Run edgeforager setup before installing a mandate."
    );
    let revision = load()?[0].revision();
    save_with_template(
        &json!({
            "action": "create", "from": PRIMARY, "revision": revision,
            "name": name, "question": question
        }),
        Some((settings, binding)),
        false,
    )
}

pub fn save(data: &V) -> Result<V> {
    if data["action"] == "configure" {
        let settings: Settings = serde_json::from_value(data["settings"].clone())?;
        ensure!(!settings.unconfigured(), "Choose project feeds first.");
        crate::sources::scheduled::check_access(&settings.plugins)?;
        return save_with_template(data, Some((settings, None)), false);
    }
    save_with_template(data, None, false)
}

/// Approve a schedule on an existing, paused project in one roster write.
/// Never create a second project from a chat turn.
pub(crate) fn schedule(data: &V) -> Result<V> {
    ensure!(
        data["action"] == "activate",
        "Choose a project before scheduling."
    );
    let settings: Settings = serde_json::from_value(data["settings"].clone())?;
    ensure!(
        (60..=86400).contains(&settings.interval)
            && !settings.model_free()
            && !settings.market_insights(),
        "Choose a regular research interval of one minute to 24 hours."
    );
    if let Some(c) = &settings.calendar {
        c.check_hours()?;
    }
    crate::sources::scheduled::check_access(&settings.plugins)?;
    let mut edit = data.clone();
    edit["action"] = json!("edit");
    save_with_template(&edit, Some((settings, None)), true)
}

/// Keep identity, enabled state and attachments. The revision and write
/// share the same roster lock as the manual project editor.
pub(crate) fn update_schedule(data: &V) -> Result<V> {
    let settings: Settings = serde_json::from_value(data["settings"].clone())?;
    if let Some(c) = &settings.calendar {
        c.check_hours()?;
    }
    crate::sources::scheduled::check_access(&settings.plugins)?;
    let mut edit = data.clone();
    edit["action"] = json!("edit");
    save_with_template(&edit, Some((settings, None)), false)
}

fn save_with_template(
    data: &V,
    template: Option<(Settings, Option<crate::templates::agent::Binding>)>,
    approved_schedule: bool,
) -> Result<V> {
    let _guard = lock()?;
    let mut p = profile()?;
    let mut list = entries(&p, Settings::load()?)?;
    if approved_schedule {
        ensure!(
            data["model"] == crate::team::chat(&p)?,
            "Model changed. Review the schedule again."
        );
        let active: Vec<_> = list
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.revision())
            .collect();
        ensure!(
            json!(active) == data["active"],
            "Enabled projects changed. Review the schedule again."
        );
    }
    let action = data["action"].as_str().context("Choose an action")?;
    let updating_schedule = action == "edit" && template.is_some();
    let index = if action == "create" {
        // Ordinary creates and copies always start paused.
        let source = list
            .iter()
            .find(|m| m.id == data["from"])
            .context("Select a source mandate")?;
        ensure!(
            source.revision() == data["revision"],
            "The source changed. Reload and try again."
        );
        let mut m = source.clone();
        m.built_in = false;
        m.agent = None;
        m.id = uuid::Uuid::new_v4().simple().to_string();
        m.enabled = false;
        if data["blank"] == true {
            let mut s = Settings::defaults()?;
            s.markets.clear();
            s.stocks.clear();
            s.commodities.clear();
            s.base_status = false;
            s.hacker_news = false;
            s.retention_days = list[0].settings.retention_days;
            s.validate_project(true)?;
            m.settings = s;
        }
        list.push(m);
        list.len() - 1
    } else {
        let i = list
            .iter()
            .position(|m| m.id == data["id"])
            .context("Mandate no longer exists")?;
        ensure!(
            list[i].revision() == data["revision"],
            "This mandate changed. Reload before editing."
        );
        ensure!(
            !list[i].built_in || action == "enable",
            "Built-in mandates can only be paused or enabled. Make a copy to customize one."
        );
        ensure!(
            list[i].agent.is_none() || matches!(action, "enable" | "delete"),
            "Agent mandates are bound to an approved plan. Pause this one and create a new plan in the original conversation."
        );
        i
    };
    if approved_schedule {
        ensure!(
            index > 0 && !list[index].enabled,
            "Select a paused project to enable."
        );
        list[index].enabled = true;
    }
    match action {
        "create" | "edit" | "configure" => {
            if action == "configure" {
                ensure!(
                    index > 0 && !list[index].enabled && list[index].settings.unconfigured(),
                    "This project already has feeds. Review changes in Data feeds."
                );
            }
            let name = data["name"].as_str().unwrap_or("").trim();
            let q = data["question"]
                .as_str()
                .context("Expected project instructions")?
                .trim();
            ensure!(
                !name.is_empty()
                    && name.chars().count() <= 80
                    && !name.chars().any(char::is_control),
                "Use a name of 1 to 80 characters."
            );
            ensure!(
                !list
                    .iter()
                    .enumerate()
                    .any(|(i, m)| i != index && m.name.to_lowercase() == name.to_lowercase()),
                "A project already has this name. Choose a different name."
            );
            ensure!(
                (!list[index].enabled || !q.is_empty()) && q.len() <= 4096,
                "Scheduled projects need 1 to 4096 bytes of instructions."
            );
            if updating_schedule && index == 0 {
                // The CLI primary project's text lives in a different file.
                ensure!(
                    list[index].name == name && list[index].question == q,
                    "Edit the main project's text in Instructions."
                );
            }
            if let Some((mut settings, binding)) = template {
                list[index].agent = binding;
                if action == "configure" {
                    settings.interval = list[index].settings.interval;
                    settings.news_interval = list[index].settings.news_interval;
                    settings.calendar.clone_from(&list[index].settings.calendar);
                    settings.briefing = list[index].settings.briefing;
                }
                settings.retention_days = list[0].settings.retention_days;
                if settings.unconfigured() && !list[index].enabled && updating_schedule {
                    settings.validate_project(true)?;
                } else {
                    settings.plan("", true)?;
                }
                list[index].settings = settings;
            } else if action == "create"
                && data.get("plugins").is_some()
                && data["plugins"] != json!([])
            {
                let mut settings = Settings::defaults()?;
                settings.markets.clear();
                settings.base_status = false;
                settings.hacker_news = false;
                settings.plugins = serde_json::from_value(data["plugins"].clone())?;
                settings.interval = list[index].settings.interval;
                settings.news_interval = list[index].settings.news_interval;
                settings.retention_days = list[0].settings.retention_days;
                settings.plan("", true)?;
                list[index].settings = settings;
            } else if action == "create" && data["suggest_feeds"] == true {
                // Use only local deterministic suggestions for this paused
                // draft. Never silently import another mandate's public terms.
                let mut empty = Settings::defaults()?;
                empty.markets.clear();
                empty.hacker_news = false;
                empty.base_status = false;
                let needs = crate::evidence::requirements(q);
                let identified = needs["base"] == true
                    || needs["events"] == true
                    || ["stocks", "commodities"]
                        .iter()
                        .any(|k| needs[k].as_array().is_some_and(|a| !a.is_empty()));
                if identified {
                    let mut plan = crate::evidence::suggest(q, &empty, &V::Null)?;
                    list[index].settings = serde_json::from_value(plan["settings"].take())?;
                    let shared = list[0].settings.clone();
                    list[index].inherit_schedule(&shared);
                }
            }
            if action == "create" {
                // Check copied feeds too, including values saved by older versions.
                crate::sources::scheduled::check_access(&list[index].settings.plugins)?;
            }
            list[index].name = name.to_owned();
            list[index].question = q.to_owned();
        }
        "enable" => {
            if data["enabled"] == true {
                if let Some(binding) = &list[index].agent {
                    ensure!(
                        !list.iter().enumerate().any(|(i, m)| i != index
                            && m.enabled
                            && m.agent.as_ref().is_some_and(|x| x.scope == binding.scope)),
                        "Pause the existing conversation watch first."
                    );
                }
                ensure!(
                    !list[index].question.trim().is_empty(),
                    "Add instructions before enabling this schedule."
                );
                list[index].settings.plan("", true)?;
                crate::sources::scheduled::check_access(&list[index].settings.plugins)?;
            }
            list[index].enabled = data["enabled"]
                .as_bool()
                .context("Choose whether to run this mandate")?
        }
        "feeds" => {
            let s: Settings = serde_json::from_value(data["settings"].clone())?;
            s.plan("", true)?;
            if s.calendar != list[index].settings.calendar
                && let Some(c) = &s.calendar
            {
                c.check_hours()?;
            }
            crate::sources::scheduled::check_access(&s.plugins)?;
            if index > 0 {
                let root = &list[0].settings;
                ensure!(
                    s.retention_days == root.retention_days,
                    "Change public history retention on the default mandate."
                );
            }
            list[index].settings = s;
        }
        "delete" => {
            ensure!(index != 0, "The default mandate can be paused or renamed.");
            list.remove(index);
        }
        _ => anyhow::bail!("Unknown mandate operation"),
    }
    if index == 0 {
        let m = &list[0];
        if action == "feeds" || updating_schedule {
            m.settings.save()?
        } else {
            p["research_mandate"] = json!(m.question);
            p["mandate_name"] = json!(m.name);
            p["mandate_enabled"] = json!(m.enabled);
            save_json(home().join("profile.json"), &p)?;
        }
    } else {
        save_json(home().join("mandates.json"), &json!(&list[1..]))?;
    }
    if action == "delete" {
        crate::files::delete_mandate(data["id"].as_str().context("Missing mandate ID")?)?;
    }
    let selected = if action == "delete" { 0 } else { index };
    Ok(list[selected].view())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, enabled: bool, extras: &[&str]) -> Mandate {
        let mut settings = crate::starter::settings(0);
        settings.extras = extras.iter().map(|s| (*s).to_owned()).collect();
        Mandate {
            agent: None,
            built_in: false,
            id: id.into(),
            name: format!("Mandate {id}"),
            enabled,
            question: "Track contract moves".into(),
            settings,
        }
    }

    #[test]
    fn revision_is_deterministic_and_sensitive_to_changes() {
        let a = sample("one", true, &["event-moves"]);
        let mut b = a.clone();
        assert_eq!(a.revision(), b.revision());
        b.question.push('!');
        assert_ne!(a.revision(), b.revision());
        let view = a.view();
        assert_eq!(view["revision"], a.revision());
        assert_eq!(view["id"], "one");
    }

    #[test]
    fn for_analysis_projects_mandate_fields_without_mutating_base() {
        let m = sample("m1", true, &["event-moves"]);
        let base = json!({"active_chat_model": "inkling-2-mini", "research_mandate": "old"});
        let projected = m.for_analysis(&base);
        assert_eq!(projected["active_chat_model"], "inkling-2-mini");
        assert_eq!(projected["research_mandate"], m.question);
        assert_eq!(projected["mandate_id"], "m1");
        assert_eq!(projected["mandate_enabled"], true);
        assert_eq!(projected["mandate_revision"], m.revision());
        assert_eq!(base["research_mandate"], "old");
    }

    #[test]
    fn prices_only_requires_at_least_one_enabled_movement_mandate_and_no_other_active_mandates() {
        let moves = sample("moves", true, &["event-moves", "event-news"]);
        let paused_other = sample("other", false, &[]);
        let active_other = sample("other", true, &[]);
        let paused_moves = sample("moves", false, &["event-moves"]);

        assert!(!is_prices_only(&[]));
        assert!(!is_prices_only(std::slice::from_ref(&paused_moves)));
        assert!(is_prices_only(&[paused_other, moves.clone()]));
        let insights = crate::templates::market_starter(1).unwrap();
        assert!(!is_prices_only(&[insights, moves.clone()]));
        assert!(!is_prices_only(&[active_other, moves]));
    }

    #[test]
    fn inherit_schedule_copies_intervals_and_retention() {
        let mut main = crate::starter::settings(30);
        main.interval = 1800;
        main.news_interval = 7200;
        let mut draft = sample("draft", false, &[]);
        draft.inherit_schedule(&main);
        assert_eq!(draft.settings.interval, 1800);
        assert_eq!(draft.settings.news_interval, 7200);
        assert_eq!(draft.settings.retention_days, 30);
    }
}
