//! Read-only estimates for the private dashboard. A watcher owns monotonic
//! deadlines. Only the wall-clock projection is shared across processes.
use super::*;
use crate::control::hours::Hours;
use chrono::{DateTime, Local, Timelike};

type Deadlines = HashMap<String, (u64, i64)>;

pub(super) fn publish(slots: &HashMap<String, Slot>, clock: Instant, wall: i64) {
    let deadlines: Deadlines = slots
        .iter()
        .map(|(id, slot)| {
            let seconds = slot.next.saturating_duration_since(clock).as_secs();
            (id.clone(), (slot.interval, wall + seconds as i64))
        })
        .collect();
    // This file never drives a dispatch and is safe to lose on a restart.
    if let Err(e) = save_json(state().join("watch-next.json"), &json!(deadlines)) {
        eprintln!("Could not publish next check times. {e:#}");
    }
}

pub(crate) fn estimates(roster: &[Mandate], status: &V) -> HashMap<String, DateTime<Local>> {
    if status["configured"] != true
        || status["mode"] != "enabled"
        || (status["watching"] != true && status["scheduled"] != true)
    {
        return HashMap::new();
    }
    let timer = status["scheduled"] == true;
    let live = if timer {
        HashMap::new()
    } else {
        crate::read_json(state().join("watch-next.json"))
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    };
    let hours = Hours::parse(&status["hours"]["window"]).ok().flatten();
    forecast(
        roster,
        Local::now(),
        hours,
        timer,
        &PersistedSchedule::load(),
        live,
    )
}

fn forecast(
    roster: &[Mandate],
    now: DateTime<Local>,
    hours: Option<Hours>,
    timer: bool,
    saved: &PersistedSchedule,
    live: Deadlines,
) -> HashMap<String, DateTime<Local>> {
    let mut estimates = HashMap::new();
    let mut intervals = vec![];
    // A watcher may still claim the current minute on its next poll.
    let before = now - Duration::new(now.second() as u64 + 1, now.nanosecond());
    for m in roster.iter().filter(|m| m.enabled) {
        if let Some(c) = &m.settings.calendar {
            if let Some(next) =
                c.next_available(before, saved.calendar.get(&m.id).copied(), |time| {
                    hours.is_none_or(|h| h.contains(time))
                })
            {
                estimates.insert(m.id.clone(), next);
            }
        } else {
            intervals.push(m.clone());
        }
    }
    if intervals.is_empty() {
        return estimates;
    }

    // Use the dispatch algorithm itself for staggered plans, changes in
    // interval, the timer's persisted last check and its early wake grace.
    let project = |at: DateTime<Local>, deadlines: Deadlines| {
        let clock = Instant::now();
        let mut cadence = Cadence::default();
        for (id, (interval, ts)) in deadlines {
            let remaining = ts.saturating_sub(at.timestamp()).clamp(0, 86400);
            cadence.slots.insert(
                id,
                Slot {
                    interval,
                    next: clock + Duration::from_secs(remaining as u64),
                },
            );
        }
        let due = cadence.due(
            intervals.clone(),
            clock,
            at.timestamp(),
            timer.then_some(&saved.mandates),
            None,
            !timer,
        );
        let mut next = HashMap::new();
        for (id, slot) in cadence.slots {
            next.insert(id, at + slot.next.saturating_duration_since(clock));
        }
        for m in due {
            next.insert(m.id, at);
        }
        next
    };
    let mut next = project(now, live);
    if let Some(h) = hours {
        if timer {
            // The timer preserves elapsed time across closed windows.
            for t in next.values_mut().filter(|t| !h.contains(t.time())) {
                if let Some(start) = h.next_change(*t) {
                    *t = start;
                }
            }
            next.retain(|_, t| h.contains(t.time()));
        } else {
            // Continuous watchers start a fresh roster when hours reopen.
            let close = if h.contains(now.time()) {
                h.next_change(now)
            } else {
                Some(now)
            };
            if let Some(close) = close {
                next.retain(|_, t| *t < close);
                if next.len() < intervals.len()
                    && let Some(start) = h.next_change(close)
                {
                    for (id, t) in project(start, HashMap::new()) {
                        if h.contains(t.time()) {
                            next.entry(id).or_insert(t);
                        }
                    }
                }
            }
        }
    }
    estimates.extend(next);
    estimates
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn clock(day: u32, hour: u32, min: u32, sec: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 1, day, hour, min, sec)
            .unwrap()
    }

    #[test]
    fn interval_edits_and_timer_restarts_follow_dispatch_state() -> Result<()> {
        let m = crate::templates::market_starter(0)?;
        let now = clock(2, 9, 0, 0);
        let mut saved = PersistedSchedule::default();
        saved.mandates.insert(m.id.clone(), now.timestamp() - 120);
        let timer = |now| {
            forecast(
                std::slice::from_ref(&m),
                now,
                None,
                true,
                &saved,
                HashMap::new(),
            )[&m.id]
        };
        assert_eq!(timer(now), clock(2, 9, 3, 0));
        assert_eq!(timer(clock(2, 9, 2, 55)), clock(2, 9, 2, 55));
        let watch = |step, secs| {
            forecast(
                std::slice::from_ref(&m),
                now,
                None,
                false,
                &saved,
                HashMap::from([(m.id.clone(), (step, now.timestamp() + secs))]),
            )[&m.id]
        };
        assert_eq!(watch(300, 75), clock(2, 9, 1, 15));
        assert_eq!(watch(600, 500), clock(2, 9, 5, 0));
        assert_eq!(watch(60, 45), clock(2, 9, 0, 45));
        Ok(())
    }

    #[test]
    fn reopening_staggers_groups_and_resets_old_watch_deadlines() -> Result<()> {
        let first = crate::templates::market_starter(0)?;
        let mut second = first.clone();
        second.id = "events".into();
        second.settings = crate::starter::settings(0);
        let mut shared = first.clone();
        shared.id = "shared".into();
        let mut off = first.clone();
        off.enabled = false;
        off.id = "paused".into();
        let roster = vec![first.clone(), second, shared, off];
        for (start, end, now, opening) in [
            ("08:00", "21:00", clock(2, 20, 59, 0), clock(3, 8, 0, 0)),
            ("08:00", "21:00", clock(2, 7, 30, 0), clock(2, 8, 0, 0)),
            ("21:00", "08:00", clock(2, 7, 59, 0), clock(2, 21, 0, 0)),
        ] {
            let h = Hours::parse(&json!({"start":start,"end":end}))?;
            let live = roster
                .iter()
                .map(|m| (m.id.clone(), (m.settings.interval, now.timestamp() + 60)))
                .collect();
            let next = forecast(&roster, now, h, false, &PersistedSchedule::default(), live);
            assert_eq!(next[&first.id], opening);
            assert_eq!(next["shared"], opening);
            assert_eq!(next["events"], opening + Duration::from_secs(90));
            assert!(!next.contains_key("paused"));
        }
        Ok(())
    }

    #[test]
    fn timer_deadlines_in_a_closed_window_roll_forward_to_open() -> Result<()> {
        let mut m = crate::templates::market_starter(0)?;
        m.settings.interval = 86400;
        let hours = Hours::parse(&json!({"start":"08:00","end":"21:00"}))?;
        let mut saved = PersistedSchedule::default();
        for (last, expected) in [
            (clock(2, 19, 0, 0), clock(3, 19, 0, 0)),
            (clock(2, 21, 0, 0), clock(4, 8, 0, 0)),
        ] {
            saved.mandates.insert(m.id.clone(), last.timestamp());
            let next = forecast(
                std::slice::from_ref(&m),
                clock(2, 22, 0, 0),
                hours,
                true,
                &saved,
                HashMap::new(),
            );
            assert_eq!(next[&m.id], expected);
        }
        Ok(())
    }

    #[test]
    fn calendar_excludes_claimed_minutes_closed_times_and_weekends() -> Result<()> {
        let mut m = crate::templates::market_starter(0)?;
        let calendar = crate::calendar::Calendar {
            days: vec![1, 2, 3, 4, 5],
            times: vec!["08:00".into(), "21:00".into()],
        };
        let now = clock(2, 8, 0, 15); // Friday
        m.settings.calendar = Some(calendar.clone());
        let hours = Hours::parse(&json!({"start":"08:00","end":"21:00"}))?;
        let mut saved = PersistedSchedule::default();
        let next = |saved: &PersistedSchedule| {
            forecast(
                std::slice::from_ref(&m),
                now,
                hours,
                false,
                saved,
                HashMap::new(),
            )[&m.id]
        };
        assert_eq!(next(&saved), now.with_second(0).unwrap());
        saved
            .calendar
            .insert(m.id.clone(), calendar.slot(now).unwrap());
        assert_eq!(next(&saved), clock(5, 8, 0, 0));
        Ok(())
    }

    #[test]
    fn do_not_advertise_runs_when_the_scheduler_is_off() -> Result<()> {
        let roster = vec![crate::templates::market_starter(0)?];
        for (mode, watching, configured) in [
            ("paused", true, true),
            ("stopped", true, true),
            ("enabled", false, true),
            ("enabled", true, false),
        ] {
            let status =
                json!({"configured":configured,"mode":mode,"watching":watching,"scheduled":false});
            assert!(estimates(&roster, &status).is_empty());
        }
        Ok(())
    }
}
