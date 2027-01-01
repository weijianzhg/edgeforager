//! Private, host-local weekly schedules. ISO weekdays start at Monday = 1.
use anyhow::{Context, Result, ensure};
use chrono::NaiveTime;
#[cfg(analyst_host)]
use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Calendar {
    pub days: Vec<u8>,
    pub times: Vec<String>,
}

impl Calendar {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.days.is_empty()
                && self.days.windows(2).all(|p| p[0] < p[1])
                && self.days.iter().all(|d| (1..=7).contains(d)),
            "Select one or more distinct weekdays in order."
        );
        ensure!(
            (1..=12).contains(&self.times.len()) && self.times.windows(2).all(|p| p[0] < p[1]),
            "Choose 1 to 12 distinct times in order."
        );
        for t in &self.times {
            ensure!(
                Self::parse(t)?.format("%H:%M").to_string() == *t,
                "Use 24-hour HH:MM times."
            );
        }
        Ok(())
    }
    fn parse(t: &str) -> Result<NaiveTime> {
        NaiveTime::parse_from_str(t, "%H:%M").context("Use 24-hour HH:MM times.")
    }
}
#[cfg(analyst_host)]
impl Calendar {
    pub fn check_hours(&self) -> Result<()> {
        self.validate()?;
        for t in &self.times {
            ensure!(
                crate::control::hours::allows(Self::parse(t)?)?,
                "{t} is outside shared working hours. Change the time or update working hours."
            );
        }
        Ok(())
    }
    // A local minute key prevents duplicate runs after restarts and when
    // the clock falls back. Never synthesize a missing spring-forward hour.
    pub fn slot<T: TimeZone>(&self, now: DateTime<T>) -> Option<i64> {
        if !self
            .days
            .contains(&(now.weekday().number_from_monday() as u8))
        {
            return None;
        }
        let minute = now.hour() * 60 + now.minute();
        let time = format!("{:02}:{:02}", now.hour(), now.minute());
        self.times
            .contains(&time)
            .then_some(now.num_days_from_ce() as i64 * 1440 + minute as i64)
    }

    pub fn next(&self, now: DateTime<Local>) -> Option<DateTime<Local>> {
        self.next_available(now, None, |time| {
            crate::control::hours::allows(time).unwrap_or(false)
        })
    }

    pub(crate) fn next_available(
        &self,
        now: DateTime<Local>,
        last: Option<i64>,
        allowed: impl Fn(NaiveTime) -> bool,
    ) -> Option<DateTime<Local>> {
        for offset in 0..=14 {
            let date = now
                .date_naive()
                .checked_add_days(chrono::Days::new(offset))?;
            if !self
                .days
                .contains(&(date.weekday().number_from_monday() as u8))
            {
                continue;
            }
            let mut earliest = None;
            for t in &self.times {
                let time = Self::parse(t).ok()?;
                if !allowed(time) {
                    continue;
                }
                let local = Local.from_local_datetime(&date.and_time(time));
                for next in [local.earliest(), local.latest()].into_iter().flatten() {
                    if next > now && last.is_none_or(|key| self.slot(next).is_some_and(|k| k > key))
                    {
                        earliest =
                            Some(earliest.map_or(next, |prev: DateTime<Local>| prev.min(next)));
                    }
                }
            }
            if earliest.is_some() {
                return earliest;
            }
        }
        None
    }
}

#[cfg(all(test, analyst_host))]
mod tests {
    use super::*;
    #[test]
    fn invalid_or_duplicate_slots_cannot_be_saved() {
        for (days, times) in [
            (vec![], vec!["08:00"]),
            (vec![1], vec![]),
            (vec![1, 1], vec!["08:00"]),
            (vec![0, 1], vec!["08:00"]),
            (vec![7], vec!["08:00", "08:00"]),
            (vec![1], vec!["8:00"]),
            (vec![1], vec!["24:00"]),
        ] {
            assert!(
                Calendar {
                    days,
                    times: times.into_iter().map(String::from).collect()
                }
                .validate()
                .is_err()
            );
        }
    }

    #[test]
    fn fall_back_is_one_slot_and_public_requests_are_unchanged() -> Result<()> {
        let mut settings = crate::plan::Settings::defaults()?;
        let plan = serde_json::to_value(settings.plan("", true)?)?;
        let c = Calendar {
            days: vec![7],
            times: vec!["01:30".into()],
        };
        let first = c.slot(DateTime::parse_from_rfc3339("2026-11-01T01:30:00-04:00")?);
        let second = c.slot(DateTime::parse_from_rfc3339("2026-11-01T01:30:00-05:00")?);
        assert!(first.is_some());
        assert_eq!(first, second);
        settings.calendar = Some(c);
        settings.briefing = true;
        assert_eq!(plan, serde_json::to_value(settings.plan("", true)?)?);
        Ok(())
    }
}
