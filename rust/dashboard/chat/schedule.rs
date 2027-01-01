//! Planning is read-only. The model never sees collector responses, attachments,
//! credentials or assistant turns and cannot call the scheduler.
pub(super) mod edit;
use super::*;
use crate::{evidence, mandates::Mandate};
use regex::Regex;
use std::sync::LazyLock;

const PLAN: &str = r#"Write a draft for one recurring market research task. Return ONLY a JSON object:
{"name":"NVIDIA price watch","instructions":"Check NVDA and report the price, change and observation time.","minutes":10,"symbols":["NVDA"],"feeds":[],"clarification":""}
Use the user's request and only relevant earlier user questions to resolve 'this' or 'it'. Never include unrelated prior requests. Write a short unique title and standalone recurring instructions in the user's language. Never put the run interval in the instructions or name, only in minutes. Preserve the user's comparisons, thresholds and output preferences. Do not promise delivery, execute commands, or invent trades or alerts. minutes is an integer from 1 to 1440. Honor explicit intervals. If omitted, choose a sensible interval, e.g. 5 for fast price moves, 15 for regular quotes, 60 for news. Only list confident public Yahoo symbols of named assets (futures end in =F). feeds may contain news, events (Polymarket), base (Base WETH/USDC), fed, releases or macro. No personal strings, URLs or search terms. If the topic is missing, the user is only asking about existing schedules, or the request needs a one-off reminder, return just {"clarification":"a short question explaining which recurring interval or market is needed"}. Specific days and clock times are supported and handled separately, so omit them from instructions and use minutes=1440. A market briefing is a valid topic. For a general market briefing, summarize SPY, QQQ and market headlines, distinguishing previous closes from live prices, and use feeds=["news"]."#;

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

// Resolve explicit wall-clock constraints locally. This keeps a model's
// interval suggestion from overriding a user's selected weekdays or times.
fn calendar(text: &str) -> Result<Option<crate::calendar::Calendar>> {
    calendar_with_defaults(text, None)
}

fn calendar_with_defaults(
    text: &str,
    saved: Option<&crate::calendar::Calendar>,
) -> Result<Option<crate::calendar::Calendar>> {
    static DAY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(mon(?:day)?|tue(?:s(?:day)?)?|wed(?:nesday)?|thu(?:rs?(?:day)?)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?)s?\b").unwrap()
    });
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:(\d{1,2})(?::(\d{2}))?\s*([ap])\.?m\.?|(\d{1,2}):(\d{2})|noon|midnight)\b",
        )
        .unwrap()
    });
    static REPEAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(every|each|daily|weekly|schedule|repeat|recurring|weekdays?|weekends?|mornings?|evenings?|nights?|mondays|tuesdays|wednesdays|thursdays|fridays|saturdays|sundays)\b").unwrap()
    });
    static ZONE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:[epcm][sd]?t|bst|jst|ist|aest|aedt|hkt|sgt|cet|cest|eastern|pacific|london|new york|tokyo|singapore|(?:utc|gmt)\s*[+-]\d+)\b").unwrap()
    });
    let lower = text.to_lowercase();
    let mut days = vec![];
    let mut times = vec![];
    if lower.contains("weekday") {
        days.extend(1..=5);
    }
    if lower.contains("weekend") {
        days.extend([6, 7]);
    }
    let mut last = None;
    for d in DAY.find_iter(&lower) {
        let day = match &d.as_str()[..3] {
            "mon" => 1,
            "tue" => 2,
            "wed" => 3,
            "thu" => 4,
            "fri" => 5,
            "sat" => 6,
            _ => 7,
        };
        if let Some((end, prev)) = last
            && matches!(
                lower[end..d.start()].trim(),
                "-" | "–" | "to" | "through" | "thru"
            )
        {
            let mut i = prev;
            while i != day {
                days.push(i);
                i = i % 7 + 1;
            }
        }
        days.push(day);
        last = Some((d.end(), day));
    }
    for c in CLOCK.captures_iter(&lower) {
        let (hour, min) = if let Some(h) = c.get(1) {
            let h = h.as_str().parse::<u8>()?;
            ensure!((1..=12).contains(&h), "Use a time like 8 am or 16:30.");
            (
                h % 12 + if &c[3] == "p" { 12 } else { 0 },
                c.get(2).map_or("0", |m| m.as_str()).parse::<u8>()?,
            )
        } else if c.get(4).is_some() {
            (c[4].parse::<u8>()?, c[5].parse::<u8>()?)
        } else if &c[0] == "noon" {
            (12, 0)
        } else {
            (0, 0)
        };
        ensure!(hour < 24 && min < 60, "Use a time like 8 am or 16:30.");
        times.push(format!("{hour:02}:{min:02}"));
    }
    static INTERVAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"\b(?:(?:each|every)\s+(?:[a-z0-9]+\s*)?(?:minutes?|mins?|hours?|hrs?|seconds?|[mh])|hourly)\b").unwrap()
    });
    if (!days.is_empty() || !times.is_empty()) && INTERVAL.is_match(&lower) {
        anyhow::bail!("Choose specific times on selected days, or a fixed interval on all days.");
    }
    if let (Some(first), Some(last)) = (CLOCK.find(&lower), CLOCK.find_iter(&lower).last())
        && first.end() < last.start()
    {
        let between = &lower[first.end()..last.start()];
        ensure!(
            !DAY.is_match(between) && !between.contains("weekend") && !between.contains("weekday"),
            "Use a separate schedule for each set of days with different times."
        );
    }
    if !days.is_empty() && (lower.contains("except ") || lower.contains("excluding ")) {
        anyhow::bail!("Which days should I include? List the weekdays and run time.");
    }
    let morning = lower.contains("morning");
    let evening = lower.contains("evening") || lower.contains("night");
    if times.is_empty() && days.is_empty() && !(REPEAT.is_match(&lower) && (morning || evening)) {
        return Ok(None);
    }
    ensure!(
        !ZONE.is_match(&lower)
            && (!(lower.contains("utc") || lower.contains("gmt"))
                || chrono::Local::now().offset().local_minus_utc() == 0),
        "Use the research machine’s local clock for this schedule."
    );
    ensure!(
        !lower.contains("tomorrow")
            && !lower.contains("tonight")
            && !lower.contains("today at")
            && !lower.contains("every other")
            && !lower.contains("monthly"),
        "Choose recurring days of the week and a time."
    );
    if (lower.contains("weekly") || lower.contains("every week ")) && days.is_empty() {
        anyhow::bail!("Which day of the week should I use?");
    }
    if days.is_empty()
        && !lower.contains("daily")
        && !lower.contains("every day")
        && !lower.contains("each day")
        && let Some(saved) = saved
    {
        days.clone_from(&saved.days);
    }
    if days.is_empty() {
        days.extend(1..=7);
    }
    if times.is_empty() {
        static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bat\s+(\d{1,2})\b").unwrap());
        if let Some(c) = BARE.captures(&lower) {
            let h = c[1].parse::<u8>()?;
            times.push(format!("{h:02}:00"));
        } else if let Some(saved) = saved
            && !morning
            && !evening
        {
            times.clone_from(&saved.times);
        } else {
            times.push(if evening { "18:00" } else { "08:00" }.into());
        }
    }
    days.sort_unstable();
    days.dedup();
    times.sort();
    times.dedup();
    let calendar = crate::calendar::Calendar { days, times };
    calendar.validate()?;
    Ok(Some(calendar))
}

fn briefing(q: &str) -> bool {
    static BRIEF: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(briefings?|market brief|digest|roundup|recap|market summary|market overview)\b",
        )
        .unwrap()
    });
    BRIEF.is_match(q)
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
        .find(|q| mentions_market(q) || briefing(q))
        .unwrap_or(&input.question);
    let general =
        briefing(text) && !mentions_market(text) && text.to_lowercase().contains("market");
    let hints = if general && (!managed || crate::rows(&hints["symbols"]).is_empty()) {
        json!({"symbols":["SPY","QQQ"], "feeds":["news"]})
    } else {
        hints
    };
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
    s.briefing = briefing(text) || briefing(&input.question);
    if general && !s.rss.iter().any(|r| r == "markets") {
        s.rss.push("markets".into());
    }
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
    let calendar = match calendar(&input.question) {
        Ok(c) => c,
        Err(e) => return Ok(json!({"clarification":e.to_string()})),
    };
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
    let interval = if calendar.is_some() {
        86400
    } else {
        cadence(&input.question, proposal["minutes"].as_u64())?
    };
    let mut settings = settings(input, &proposal, project, managed)?;
    settings.calendar = calendar;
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
    if data["action"] == "update" {
        ensure!(
            data["confirm"] == "update"
                && data["window"] == state["hours"]["window"]
                && profile()?["notifications"]["mode"] == data["alerts"],
            "Research settings changed. Review the schedule again."
        );
        // Updating a project never enables it or changes the shared watcher.
        return Ok(json!({"project":mandates::update_schedule(data)?}));
    }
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
    fn calendar_requests_preserve_weekdays_times_and_ranges() -> Result<()> {
        for (text, days, times) in [
            (
                "Give me a market briefing every weekday at 8 am",
                vec![1, 2, 3, 4, 5],
                vec!["08:00"],
            ),
            (
                "Check NVDA Monday through Friday at 8:15 AM",
                vec![1, 2, 3, 4, 5],
                vec!["08:15"],
            ),
            (
                "Check AMD on Mondays and Fridays at 2 pm and 09:30",
                vec![1, 5],
                vec!["09:30", "14:00"],
            ),
            ("Check oil every weekend at noon", vec![6, 7], vec!["12:00"]),
            (
                "Repeat Fri-Mon at midnight and 12:30pm",
                vec![1, 5, 6, 7],
                vec!["00:00", "12:30"],
            ),
            ("Daily at 8am", vec![1, 2, 3, 4, 5, 6, 7], vec!["08:00"]),
            ("Every Wednesday morning", vec![3], vec!["08:00"]),
        ] {
            let c = calendar(text)?.unwrap();
            assert_eq!(c.days, days, "{text}");
            assert_eq!(c.times, times, "{text}");
        }
        for bad in [
            "every weekday at 25:00",
            "weekends at 13 pm",
            "every weekday at 8 am ET",
            "Mondays at 9am and Fridays at 3pm",
            "every 15 minutes on weekdays",
            "weekly at 8 am",
        ] {
            assert!(calendar(bad).is_err(), "{bad}");
        }
        assert!(calendar("every ten minutes")?.is_none());
        Ok(())
    }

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
