//! Resolve an existing schedule locally. Only the confirmation endpoint writes.
//! The model cannot select a project or substitute a new project's configuration.
use super::*;

static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)^(?:(?:can|could|would|will) you |please |i(?:'d| would) like to |i want to )*(?:move|reschedule|re-schedule|change|edit|modify|adjust|shift|update|switch|set|push|make)\b\s*"
).unwrap()
});
static WHEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:to|from|at|every|each|on|hourly|daily|weekdays|weekends|for)\b").unwrap()
});

pub(in crate::dashboard::chat) fn requested(data: &V) -> bool {
    if let Some(edit) = data.get("edit") {
        return edit.is_object();
    }
    let q = data["question"].as_str().unwrap_or("").trim();
    // Direct chat clients can use the same plain scheduling request.
    // A refinement of an unsaved creation is not an existing project edit.
    static EXISTING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^(?:(?:can|could|would|will) you |please )*(?:reschedule|re-schedule|move|edit|change|modify|adjust|shift)\b"
    ).unwrap()
    });
    EXISTING.is_match(q) && crate::rows(&data["history"]).is_empty()
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn day_part(time: &str) -> &'static str {
    if time < "12:00" {
        "morning"
    } else if time < "17:00" {
        "afternoon"
    } else {
        "evening"
    }
}

fn matches_target(m: &Mandate, tokens: &[String]) -> bool {
    let mut labels = words(&m.name);
    if m.built_in {
        labels.extend(words(&m.alert_label()));
    }
    if m.settings.briefing {
        labels.push("briefing".into());
    }
    if let Some(c) = &m.settings.calendar {
        if c.days == [1, 2, 3, 4, 5] {
            labels.push("weekday".into());
        }
        if c.days == [6, 7] {
            labels.push("weekend".into());
        }
        for time in &c.times {
            labels.push(day_part(time).into());
        }
    }
    tokens.iter().all(|w| labels.contains(w))
}

// Separate the name from the change before parsing the clock. In particular,
// "Weekday briefing" is a title, not a request to overwrite the saved days.
fn parts(q: &str) -> (&str, &str) {
    let rest = &q[COMMAND.find(q).map_or(0, |v| v.end())..];
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:(?:my|the|our)\s+|(?:schedule|time|frequency|interval) (?:of|for) )*")
            .unwrap()
    });
    let target = &rest[PREFIX.find(rest).unwrap().end()..];
    if let Some(quoted) = target.strip_prefix('"')
        && let Some((name, when)) = quoted.split_once('"')
    {
        return (name, when.trim());
    }
    static MOVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:from|to)\b").unwrap());
    let pos = MOVE
        .find(target)
        .or_else(|| WHEN.find(target))
        .map_or(target.len(), |v| v.start());
    (target[..pos].trim(), target[pos..].trim())
}

fn propose(saved: &Settings, text: &str, name: &str) -> Result<Settings> {
    let mut s = saved.clone();
    if text.is_empty() {
        return Ok(s);
    }
    let lower = text.to_lowercase();
    let (source, change) = if let Some((from, to)) = lower
        .strip_prefix("from ")
        .and_then(|v| v.split_once(" to "))
    {
        (Some(from), to)
    } else {
        (None, lower.as_str())
    };
    let change = change
        .trim_start_matches("to ")
        .trim_start_matches("for ")
        .trim_start_matches("run ");
    let change = match change.trim_end_matches(['.', '?', '!']) {
        "hourly" => "every hour",
        "daily" => "every day",
        other => other,
    };
    let old = saved.calendar.as_ref();
    if let Some(c) = &mut s.calendar
        && matches!(change, "every day" | "each day")
    {
        c.days = (1..=7).collect();
        return Ok(s);
    }
    if let Some(mut cal) = calendar_with_defaults(change, old)? {
        if let Some(old) = old
            && old.times != cal.times
        {
            // Do not accidentally erase the other runs of a multi-time task.
            let replace = if let Some(from) = source {
                let at = calendar(from)?.context("Which saved time should I move?")?;
                ensure!(
                    at.times.len() == 1 && old.times.contains(&at.times[0]),
                    "That time isn't on this schedule. Choose the time to move on the card."
                );
                Some(at.times[0].clone())
            } else if old.times.len() > 1 && cal.times.len() == 1 {
                let labels = words(name);
                let slots = old
                    .times
                    .iter()
                    .filter(|t| labels.iter().any(|w| w == day_part(t)))
                    .collect::<Vec<_>>();
                ensure!(
                    slots.len() == 1,
                    "This schedule has several times. Choose which one to move on the card."
                );
                Some(slots[0].clone())
            } else {
                None
            };
            if let Some(t) = replace {
                cal.times
                    .extend(old.times.iter().filter(|x| **x != t).cloned());
                cal.times.sort();
                cal.validate()?;
            }
        }
        s.calendar = Some(cal);
        if old.is_none() {
            s.interval = 86400;
            s.news_interval = 86400;
        }
    } else {
        let interval = cadence(change, None)?;
        if s.news_interval == s.interval {
            s.news_interval = interval;
        }
        s.interval = interval;
        s.calendar = None;
    }
    Ok(s)
}

pub(in crate::dashboard::chat) fn draft(data: &V) -> Result<V> {
    let q = data["question"].as_str().unwrap_or("").trim();
    ensure!(
        !q.is_empty() && q.len() <= 4096,
        "Enter a schedule change of up to 4096 bytes."
    );
    let roster = crate::mandates::load()?;
    resolve(data, &roster, q)
}

fn resolve(data: &V, roster: &[Mandate], q: &str) -> Result<V> {
    let (target, when) = parts(q);
    let edit = &data["edit"];
    let tokens = words(target);
    let filtered = tokens
        .iter()
        .filter(|w| {
            !matches!(
                w.as_str(),
                "schedule"
                    | "project"
                    | "time"
                    | "frequency"
                    | "interval"
                    | "run"
                    | "scheduled"
                    | "check"
                    | "watch"
            )
        })
        .cloned()
        .collect::<Vec<_>>();
    let mut candidates = if let Some(id) = edit["id"].as_str() {
        // Explicit selection from a list of matches. Reject a stale selection.
        let m = roster
            .iter()
            .find(|m| m.id == id)
            .context("That project no longer exists.")?;
        ensure!(
            edit["revision"] == m.revision(),
            "This project changed. Ask again to see its current schedule."
        );
        vec![m]
    } else if let Some(m) = roster
        .iter()
        .find(|m| m.name.to_lowercase() == target.to_lowercase())
    {
        vec![m]
    } else if filtered.is_empty()
        || matches!(
            filtered.join(" ").as_str(),
            "it" | "this" | "that" | "current" | "this one" | "that one"
        )
    {
        let id = edit["context"]
            .as_str()
            .filter(|_| !filtered.is_empty())
            .or(data["id"].as_str());
        roster
            .iter()
            .filter(|m| Some(m.id.as_str()) == id)
            .collect()
    } else {
        roster
            .iter()
            .filter(|m| matches_target(m, &filtered))
            .collect()
    };
    if candidates.len() != 1 {
        let msg = if candidates.is_empty() {
            candidates = roster
                .iter()
                .filter(|m| !m.built_in && m.agent.is_none() && !m.question.is_empty())
                .collect();
            if candidates.is_empty() {
                return Ok(
                    json!({"answer":"I couldn't find an editable schedule. Nothing changed."}),
                );
            }
            "I couldn't match that name. Which existing schedule did you mean?"
        } else {
            "Which schedule do you want to change?"
        };
        let choices = candidates
            .iter()
            .map(|m| {
                json!({"id":m.id,"revision":m.revision(),"name":m.name,"enabled":m.enabled,
            "settings":{"interval":m.settings.interval,"calendar":m.settings.calendar}})
            })
            .collect::<Vec<_>>();
        return Ok(json!({"answer":msg,"choices":choices}));
    }
    let m = candidates[0];
    if m.built_in || m.agent.is_some() {
        let note = if m.built_in {
            "This built-in schedule is fixed. You can pause it or make a copy in Projects."
        } else {
            "This schedule is managed by its original agent conversation."
        };
        return Ok(json!({"answer":format!("{} · {note}",m.name)}));
    }
    let mut base = m.settings.clone();
    let mut change = when;
    if edit["follow"] == true {
        // Keep unsaved day/time edits while refining a pending card.
        if edit["calendar"].is_object() {
            let calendar: crate::calendar::Calendar =
                serde_json::from_value(edit["calendar"].clone())?;
            calendar.validate()?;
            base.calendar = Some(calendar);
        }
        if change.is_empty() {
            change = q;
        }
    }
    let (settings, note) = match propose(&base, change, target) {
        Ok(s) => (s, "Review your changes before saving.".to_owned()),
        Err(e) => (base, format!("{e} You can edit the schedule below.")),
    };
    Ok(
        json!({"answer":note,"existing":m.view(),"settings":settings,"name":m.name,"question":m.question}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn task(id: &str, name: &str, clock: &str) -> Result<Mandate> {
        let mut settings = Settings::defaults()?;
        settings.calendar = calendar(clock)?;
        settings.briefing = true;
        settings.interval = 86400;
        settings.news_interval = 86400;
        Ok(Mandate {
            id: id.into(),
            name: name.into(),
            settings,
            enabled: false,
            built_in: false,
            agent: None,
            question: "Keep this instruction.".into(),
        })
    }
    #[test]
    fn ambiguous_reference_requires_a_choice_and_a_current_revision() -> Result<()> {
        let a = task("a", "Weekday market briefing", "weekdays at 8 am")?;
        let b = task("b", "Morning digest", "Saturdays at 10 am")?;
        let roster = [a, b];
        let q = "Could you move my morning briefing to 9 am?";
        let prompt = resolve(&json!({"id":"b"}), &roster, q)?;
        assert_eq!(prompt["choices"].as_array().unwrap().len(), 2);
        assert!(prompt.get("settings").is_none());
        let picked = json!({"id":"b","edit":{"id":"a","revision":roster[0].revision()}});
        let plan = resolve(&picked, &roster, q)?;
        assert_eq!(plan["existing"]["id"], "a");
        assert_eq!(plan["existing"]["enabled"], false);
        assert_eq!(
            plan["settings"]["calendar"],
            json!({"days":[1,2,3,4,5],"times":["09:00"]})
        );
        assert!(resolve(&json!({"edit":{"id":"a","revision":"old"}}), &roster, q).is_err());
        let missing = resolve(&picked["edit"], &roster, "Move my missing briefing to 9 am")?;
        assert!(missing.get("existing").is_none() && missing["choices"].is_array());
        Ok(())
    }

    #[test]
    fn named_and_relative_edits_keep_unmentioned_fields() -> Result<()> {
        let roster = [
            task(
                "one",
                "Daily market briefing",
                "Mondays and Thursdays at 08:15 and 16:00",
            )?,
            task("two", "News digest", "weekends at 13:00")?,
        ];
        for (q, days, times) in [
            (
                "Move my daily market briefing from 08:15 to 09:45",
                vec![1, 4],
                vec!["09:45", "16:00"],
            ),
            (
                "Move my morning briefing to 9am",
                vec![1, 4],
                vec!["09:00", "16:00"],
            ),
            (
                "Change this schedule to Tuesdays and Fridays",
                vec![2, 5],
                vec!["08:15", "16:00"],
            ),
            (
                "Move it to daily",
                vec![1, 2, 3, 4, 5, 6, 7],
                vec!["08:15", "16:00"],
            ),
        ] {
            let plan = resolve(&json!({"id":"one"}), &roster, q)?;
            let mut expected = json!(roster[0].settings);
            expected["calendar"] = json!({"days":days,"times":times});
            assert_eq!(plan["settings"], expected, "{q}");
        }
        let plan = resolve(
            &json!({"id":"one","edit":{"context":"two"}}),
            &roster,
            "Move it to noon",
        )?;
        assert_eq!(plan["existing"]["id"], "two");
        assert_eq!(plan["settings"]["calendar"]["days"], json!([6, 7]));
        let mut interval = Settings::defaults()?;
        interval.news_interval = 3600;
        let changed = propose(&interval, "to every ten minutes", "")?;
        assert_eq!((changed.interval, changed.news_interval), (600, 3600));
        Ok(())
    }
}
