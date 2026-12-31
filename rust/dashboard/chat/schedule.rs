//! Planning is read-only. The model never sees collector responses, attachments,
//! credentials or assistant turns and cannot call the scheduler.
use super::*;
use crate::{evidence, mandates::Mandate};
use regex::Regex;
use std::sync::LazyLock;

const PLAN: &str = r#"Write a draft for one recurring market research task. Return ONLY a JSON object:
{"name":"NVIDIA price watch","instructions":"Check NVDA and report the price, change and observation time.","minutes":10,"symbols":["NVDA"],"feeds":[],"clarification":""}
Use the user's request and only relevant earlier user questions to resolve 'this' or 'it'. Never include unrelated prior requests. Write a short unique title and standalone recurring instructions in the user's language. Never put the run interval in the instructions or name, only in minutes. Preserve the user's comparisons, thresholds and output preferences. Do not promise delivery, execute commands, or invent trades or alerts. minutes is an integer from 1 to 1440. Honor explicit intervals. If omitted, choose a sensible interval, e.g. 5 for fast price moves, 15 for regular quotes, 60 for news. Only list confident public Yahoo symbols of named assets (futures end in =F). feeds may contain news, events (Polymarket), base (Base WETH/USDC), fed, releases or macro. No personal strings, URLs or search terms. If the topic is missing, the user is only asking about existing schedules, or the request needs calendar times, specific days or one-off reminders, return just {"clarification":"a short question explaining which recurring interval or market is needed"}. The scheduler supports fixed intervals within shared working hours only."#;

// Numbers in the user's recurrence take priority over model suggestions. Avoid
// interpreting observation windows ("over the last 5 minutes") as frequency.
fn cadence(text: &str, suggested: Option<u64>) -> Result<u64> {
    static EVERY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)\b(?:every|each|once (?:a|an|per))\s+(?:(\d+|one|two|three|four|five|six|seven|eight|nine|ten|fifteen|twenty|thirty|sixty)\s*)?(seconds?|secs?|s|minutes?|mins?|m|hours?|hrs?|h|days?|d|weeks?|months?)\b"
    ).unwrap()
    });
    let mut minutes = suggested;
    let mut prior = None;
    for c in EVERY.captures_iter(text) {
        let n = match c.get(1).map(|x| x.as_str().to_lowercase()).as_deref() {
            None | Some("one") => 1,
            Some("two") => 2,
            Some("three") => 3,
            Some("four") => 4,
            Some("five") => 5,
            Some("six") => 6,
            Some("seven") => 7,
            Some("eight") => 8,
            Some("nine") => 9,
            Some("ten") => 10,
            Some("fifteen") => 15,
            Some("twenty") => 20,
            Some("thirty") => 30,
            Some("sixty") => 60,
            Some(x) => x.parse::<u64>().unwrap_or(0),
        };
        let unit = c[2].to_ascii_lowercase();
        let m = match unit.as_str() {
            "month" | "months" => 0,
            _ if unit.starts_with('m') => n,
            _ if unit.starts_with('h') => n.saturating_mul(60),
            _ if unit.starts_with('d') => n.saturating_mul(1440),
            _ => 0,
        };
        ensure!(
            prior.is_none_or(|p| p == m),
            "Choose one interval for this schedule."
        );
        prior = Some(m);
        minutes = Some(m);
    }
    Ok(minutes
        .filter(|n| (1..=1440).contains(n))
        .context("Choose an interval from one minute to 24 hours.")?
        * 60)
}

fn mentions_market(text: &str) -> bool {
    let needs = evidence::requirements(text);
    needs["base"] == true
        || needs["events"] == true
        || ["stocks", "commodities"]
            .iter()
            .any(|k| !crate::rows(&needs[k]).is_empty())
}

fn settings(input: &Question, draft: &V, project: &Mandate, managed: bool) -> Result<Settings> {
    // Only the managed local route may expand symbols. The planner cannot
    // select custom providers or supply request URLs, topics or event IDs.
    let hints = if managed {
        json!({"symbols":draft["symbols"],"feeds":draft["feeds"]})
    } else {
        V::Null
    };
    // Follow-ups like "schedule this" refer to the most recent user topic.
    // Never pass model prose to the deterministic event ID / ticker parser.
    let text = std::iter::once(&input.question)
        .chain(input.history.iter().rev().map(|q| &q.question))
        .find(|q| mentions_market(q))
        .unwrap_or(&input.question);
    let identified = mentions_market(text)
        || hints["symbols"].as_array().is_some_and(|a| !a.is_empty())
        || crate::rows(&hints["feeds"])
            .iter()
            .any(|v| v == "base" || v == "events");
    let mut s = if identified {
        let mut empty = Settings::defaults()?;
        empty.markets.clear();
        empty.stocks.clear();
        empty.commodities.clear();
        empty.base_status = false;
        empty.hacker_news = false;
        let mut plan = evidence::suggest(text, &empty, &hints)?;
        serde_json::from_value(plan["settings"].take())?
    } else {
        ensure!(
            !project.settings.model_free()
                && !project.settings.market_insights()
                && project.agent.is_none(),
            "Which market or symbol should I check? For example, ask me to check NVDA every ten minutes."
        );
        project.settings.clone()
    };
    s.retention_days = project.settings.retention_days;
    crate::sources::scheduled::check_access(&s.plugins)?;
    Ok(s)
}

pub(super) fn draft(
    model: &analyst::Analyst,
    input: &Question,
    project: &Mandate,
    managed: bool,
) -> Result<V> {
    let prior: Vec<_> = input.history.iter().map(|t| &t.question).collect();
    let request = json!({"earlier_questions":prior,"request":input.question});
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)\b(?:weekdays?|weekends?|every (?:morning|evening|night|monday|tuesday|wednesday|thursday|friday|saturday|sunday)|at (?:noon|midnight|\d{1,2}(?::\d\d)?\s*(?:am|pm|utc|gmt))|at \d{1,2}:\d\d)\b"
    ).unwrap()
    });
    if CLOCK.is_match(&input.question) {
        return Ok(
            json!({"clarification":"I can repeat a check at a fixed interval during your shared working hours. What interval would you like instead?"}),
        );
    }
    let proposal = model.review_json(PLAN, &request)?;
    if let Some(q) = proposal["clarification"]
        .as_str()
        .filter(|q| !q.trim().is_empty())
    {
        return Ok(json!({"clarification":q}));
    }
    let name = proposal["name"].as_str().unwrap_or("").trim();
    let question = proposal["instructions"].as_str().unwrap_or("").trim();
    ensure!(
        !name.is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control)
            && !question.is_empty()
            && question.len() <= 4096,
        "Could not draft a schedule. Try naming the market and interval."
    );
    let interval = cadence(&input.question, proposal["minutes"].as_u64())?;
    let mut settings = settings(input, &proposal, project, managed)?;
    settings.interval = interval;
    settings.news_interval = interval;
    settings.plan("", true)?;
    Ok(json!({"name":name,"question":question,"settings":settings}))
}

// A separate authenticated POST, never a tool available to the model. Check
// what the confirmation button described before changing any shared state.
pub(in crate::dashboard) fn confirm(data: &V) -> Result<V> {
    use crate::{control, mandates};
    let state = control::status()?;
    let action = match state["mode"].as_str() {
        Some("paused") => "resume",
        Some("stopped") => "restart",
        _ if state["watching"] == true || state["scheduled"] == true => "add",
        _ => "start",
    };
    ensure!(
        data["confirm"] == action
            && data["window"] == state["hours"]["window"]
            && profile()?["notifications"]["mode"] == data["alerts"],
        "Research settings changed. Review the schedule again."
    );
    if action != "add" {
        let id = data["model"].as_str().context("Choose a model first.")?;
        ensure!(
            analyst::models()?[id]["backend"] != "bedrock",
            "Start Bedrock research in a terminal with an authorized region first."
        );
    }
    let saved = mandates::schedule(data)?;
    if action != "add"
        && let Err(e) = control::change(&json!({"action":action,"previous":state["mode"]}))
    {
        let paused = mandates::save(
            &json!({"action":"enable","id":saved["id"],"revision":saved["revision"],"enabled":false}),
        )?;
        return Ok(json!({"project":paused,"error":format!("Saved paused. {e}")}));
    }
    Ok(json!({"project":saved}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_interval_beats_the_model() {
        for (s, m) in [
            ("every 5 minutes", 5),
            ("every ten minutes", 10),
            ("every 2h", 120),
            ("once an hour", 60),
            ("every day", 1440),
            ("track the last 5 minutes", 30),
        ] {
            assert_eq!(cadence(s, Some(30)).unwrap(), m * 60);
        }
        for s in [
            "every 0 minutes",
            "every 2 days",
            "every 5 seconds",
            "every week",
            "every 5 minutes and every hour",
        ] {
            assert!(cadence(s, Some(5)).is_err());
        }
    }
}
