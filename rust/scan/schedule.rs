//! Forward-only handoff. Neither the analyst nor an alert can request a quote.
//! Keep only the newest unstarted scan and a short window of public Base heads.
use super::*;
pub(crate) mod forecast;
use crate::mandates::{self, Mandate};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Sample {
    pub number: u64,
    pub observations: Vec<Observation>,
}
pub(super) struct Observation {
    pub mandates: Vec<Option<Mandate>>,
    pub plan: Plan,
    pub result: Result<V>,
    background: Option<thread::JoinHandle<Result<V>>>,
}
impl Observation {
    pub(super) fn finish(&mut self) {
        if let Some(worker) = self.background.take() {
            self.result = worker
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Event collector panicked")));
        }
    }
}
impl Drop for Observation {
    fn drop(&mut self) {
        // Even a superseded sample owns its sandbox until cleanup finishes.
        self.finish();
    }
}
struct Group {
    full: Plan,
    quiet: Plan,
    mandates: Vec<Option<Mandate>>,
    key: String,
    news_interval: u64,
}
fn plan_key(plan: &Plan) -> Result<String> {
    if plan.market_insights() {
        let mut normalized = plan.clone();
        normalized.stocks.sort();
        normalized.commodities.sort();
        return Ok(serde_json::to_string(&normalized)?);
    }
    Ok(serde_json::to_string(plan)?)
}
fn groups(roster: Vec<Mandate>) -> Result<Vec<Group>> {
    let mut groups: Vec<Group> = Vec::new();
    let mut index = HashMap::<String, usize>::new();
    for m in roster.into_iter().filter(|m| m.enabled) {
        let full = m.settings.plan("", true)?;
        let key = plan_key(&full)?;
        let news_interval = m.settings.news_interval;
        if let Some(&i) = index.get(&key) {
            groups[i].news_interval = groups[i].news_interval.min(news_interval);
            groups[i].mandates.push(Some(m));
        } else {
            let quiet = m.settings.plan("", false)?;
            index.insert(key.clone(), groups.len());
            groups.push(Group {
                full,
                quiet,
                mandates: vec![Some(m)],
                key,
                news_interval,
            });
        }
    }
    // Capture deadline-sensitive Base prices last, then analyze them first.
    groups.sort_by_key(|g| g.full.asset() == "crypto");
    Ok(groups)
}

// Use the same grouping and ordering as the first scheduled scan.
pub(super) fn public_plans() -> Result<Vec<Plan>> {
    Ok(groups(mandates::load()?)?
        .into_iter()
        .map(|g| g.full)
        .collect())
}

const STAGGER_SECONDS: u64 = 90;
const TIMER_JITTER_GRACE_SECONDS: u64 = 5;

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct PersistedSchedule {
    #[serde(default)]
    mandates: HashMap<String, i64>,
    #[serde(default)]
    news: HashMap<String, i64>,
    #[serde(default)]
    calendar: HashMap<String, i64>,
}

impl PersistedSchedule {
    fn path() -> std::path::PathBuf {
        state().join("schedule.json")
    }
    fn load() -> Self {
        let path = Self::path();
        if !path.is_file() {
            return Self::default();
        }
        crate::read_json(&path)
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }
    fn save(&self) {
        if let Ok(v) = serde_json::to_value(self)
            && let Err(err) = save_json(Self::path(), &v)
        {
            eprintln!("Could not save schedule state. {err:#}");
        }
    }
}

#[derive(Clone, PartialEq)]
struct Slot {
    interval: u64,
    next: Instant,
}

#[derive(Default)]
struct Cadence {
    slots: HashMap<String, Slot>,
    calendar: HashMap<String, i64>,
    polled: HashMap<String, i64>,
}

impl Cadence {
    fn reset(&mut self) {
        self.slots.clear();
        self.polled.clear();
    }
    fn due(
        &mut self,
        roster: Vec<Mandate>,
        clock: Instant,
        wall_clock: i64,
        persisted: Option<&HashMap<String, i64>>,
        override_interval: Option<u64>,
        stagger: bool,
    ) -> Vec<Mandate> {
        let mut active: Vec<Mandate> = roster.into_iter().filter(|m| m.enabled).collect();
        // Calendar projects are never staggered, started on open, or advanced
        // by elapsed seconds. Only bridge short delays during active collection.
        let mut ready = Vec::new();
        self.polled.retain(|id, _| {
            active
                .iter()
                .any(|m| &m.id == id && m.settings.calendar.is_some())
        });
        active.retain(|m| {
            let Some(c) = &m.settings.calendar else {
                return true;
            };
            let minute = wall_clock.div_euclid(60);
            let prev = self.polled.insert(m.id.clone(), minute).unwrap_or(minute);
            for t in (prev.clamp(minute - 5, minute)..=minute).rev() {
                let Some(local) = chrono::DateTime::from_timestamp(t * 60, 0)
                    .map(|d| d.with_timezone(&chrono::Local))
                else {
                    continue;
                };
                if let Some(key) = c.slot(local)
                    && self.calendar.get(&m.id).is_none_or(|&last| key > last)
                    && crate::control::hours::allows(local.time()).unwrap_or(false)
                {
                    self.calendar.insert(m.id.clone(), key);
                    ready.push(m.clone());
                    break;
                }
            }
            false
        });
        active.sort_by(|a, b| {
            a.settings
                .interval
                .cmp(&b.settings.interval)
                .then_with(|| a.id.cmp(&b.id))
        });
        self.slots
            .retain(|id, _| active.iter().any(|m| m.id == *id));
        // Stagger public plans, not individual questions. Matching plans start on
        // one phase, then each mandate advances by its own interval.
        let mut starts = HashMap::new();
        if stagger && active.iter().any(|m| !self.slots.contains_key(&m.id)) {
            let mut phases = HashMap::new();
            for m in &active {
                let key = m
                    .settings
                    .plan("", true)
                    .and_then(|p| plan_key(&p))
                    .unwrap_or_else(|_| m.id.clone());
                let index = phases.len() as u64;
                let phase = phases.entry(key).or_insert_with(|| {
                    self.slots
                        .get(&m.id)
                        .map(|s| s.next.max(clock))
                        .unwrap_or_else(|| {
                            clock
                                + Duration::from_secs(
                                    (index * STAGGER_SECONDS).min(m.settings.interval / 2),
                                )
                        })
                });
                starts.insert(m.id.clone(), *phase);
            }
        }
        for m in active {
            let step = override_interval.unwrap_or(m.settings.interval).max(1);
            let slot = self.slots.entry(m.id.clone()).or_insert_with(|| {
                let remaining = persisted
                    .and_then(|map| map.get(&m.id).copied())
                    .map(|last_ts| {
                        let elapsed = (wall_clock - last_ts).max(0) as u64;
                        let grace = if step >= 60 {
                            TIMER_JITTER_GRACE_SECONDS
                        } else {
                            0
                        };
                        if elapsed + grace >= step {
                            0
                        } else {
                            step - elapsed
                        }
                    });
                let next = match remaining {
                    Some(rem) => clock + Duration::from_secs(rem),
                    None => starts.get(&m.id).copied().unwrap_or(clock),
                };
                Slot {
                    interval: step,
                    next,
                }
            });
            if slot.interval != step {
                slot.interval = step;
                slot.next = slot.next.min(clock + Duration::from_secs(step));
            }
            if clock >= slot.next {
                let elapsed = clock.saturating_duration_since(slot.next).as_secs();
                slot.next += Duration::from_secs((elapsed / slot.interval + 1) * slot.interval);
                ready.push(m);
            }
        }
        ready
    }
}
#[derive(Default)]
pub(super) struct Feed {
    pub pending: Mutex<Option<Sample>>,
    // In timer mode the collector and consumer agree on which public
    // collection started last. None closes admission, not Base rechecks.
    timer: Option<Mutex<Option<u64>>>,
    heads: Mutex<VecDeque<V>>,
    pub closed: AtomicBool,
    pub shutdown: AtomicBool,
}
impl Feed {
    pub fn new(until_idle: bool) -> Self {
        Self {
            timer: until_idle.then(|| Mutex::new(Some(0))),
            ..Self::default()
        }
    }
    fn begin(&self, number: u64) -> bool {
        if let Some(timer) = &self.timer {
            let mut latest = timer.lock().unwrap_or_else(|e| e.into_inner());
            if latest.is_none() {
                return false;
            }
            *latest = Some(number);
        }
        true
    }
    pub fn caught_up(&self, number: u64) -> bool {
        let Some(timer) = &self.timer else {
            return false;
        };
        let mut latest = timer.lock().unwrap_or_else(|e| e.into_inner());
        if *latest != Some(number) {
            return false;
        }
        *latest = None;
        true
    }
    pub fn draining(&self) -> bool {
        self.timer
            .as_ref()
            .is_some_and(|t| t.lock().unwrap_or_else(|e| e.into_inner()).is_none())
    }
    // Keep each question's turn in the current round, but take its newest
    // unstarted capture exactly once. Other questions can share that capture.
    pub fn newer(&self, m: &Mandate) -> Option<(u64, Plan, V)> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let sample = pending.as_mut()?;
        let mut found = None;
        for o in &mut sample.observations {
            if let Some(i) = o.mandates.iter().position(|other| {
                other
                    .as_ref()
                    .is_some_and(|x| x.id == m.id && x.revision() == m.revision())
            }) {
                let bundle = o.result.as_ref().ok()?;
                o.mandates.remove(i);
                found = Some((sample.number, o.plan.clone(), bundle.clone()));
                break;
            }
        }
        if found.is_some() {
            sample.observations.retain(|o| !o.mandates.is_empty());
            if sample.observations.is_empty() {
                *pending = None;
            }
        }
        found
    }
    fn publish(&self, sample: Sample) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut prev) = pending.take() else {
            *pending = Some(sample);
            return;
        };
        for new_obs in &sample.observations {
            for old_obs in &mut prev.observations {
                old_obs.mandates.retain(|old_m| {
                    !new_obs.mandates.iter().any(|new_m| match (old_m, new_m) {
                        (Some(a), Some(b)) => a.id == b.id,
                        (None, None) => true,
                        _ => false,
                    })
                });
            }
        }
        prev.observations.retain(|o| !o.mandates.is_empty());
        prev.observations.extend(sample.observations);
        prev.observations
            .sort_by_key(|o| o.plan.asset() != "crypto");
        prev.number = sample.number;
        *pending = Some(prev);
    }
    fn record(&self, bundle: &V) {
        let mut heads = self.heads.lock().unwrap_or_else(|e| e.into_inner());
        if heads.len() == 32 {
            heads.pop_front();
        }
        heads.push_back(bundle.clone());
    }
    fn eligible(&self, start: i64, decision: i64, block: u64, clock: i64) -> Option<V> {
        self.heads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|v| {
                let raw = &v["raw_quotes"];
                raw["b"].as_u64().is_some_and(|b| b > block)
                    && raw["t"].as_i64().is_some_and(|t| {
                        t > decision
                            && t >= start + decisions::RECHECK_SECONDS
                            && t <= clock
                            && clock - t < decisions::CAPTURE_AGE
                    })
            })
            .cloned()
    }
    pub fn confirmation(&self, card: &V) -> Option<V> {
        let ts = |k: &str| {
            chrono::DateTime::parse_from_rfc3339(card[k].as_str()?)
                .ok()
                .map(|d| d.timestamp())
        };
        let start = ts("observed_utc")?;
        let decision = ts("created_utc")?;
        let block = card["block"].as_u64()?;
        while !crate::stopping() && now() < start + decisions::RECHECK_AGE {
            let done = self.closed.load(Ordering::Acquire);
            if let Some(v) = self.eligible(start, decision, block, now()) {
                return Some(v);
            }
            if done {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        None
    }
}

// The last successful primary starts a public confirmation window. A regular
// observation at least a minute later can itself serve as the next check.
#[derive(Default)]
struct Checkpoints {
    origin: Option<i64>,
    next: Option<i64>,
}
impl Checkpoints {
    fn primary(&mut self, t: i64) {
        self.origin = Some(t);
        self.next = Some(t + decisions::RECHECK_SECONDS + 1);
    }
    fn due(&mut self, clock: i64) -> bool {
        let (Some(start), Some(next)) = (self.origin, self.next) else {
            return false;
        };
        if clock < next {
            return false;
        }
        let end = start + decisions::RECHECK_AGE;
        let last = end - decisions::CAPTURE_AGE + 1;
        // Skip missed slots if provider or sandbox startup took too long.
        let elapsed = clock - next;
        let step = decisions::RECHECK_SECONDS;
        self.next = (clock < last).then_some((next + (elapsed / step + 1) * step).min(last));
        clock < end
    }
}

pub(super) fn produce(
    feed: &Feed,
    market: &str,
    cycles: u64,
    interval: Option<u64>,
    specialist: bool,
    watch: bool,
    mut check_admission: impl FnMut(bool) -> Result<V>,
) -> Result<()> {
    let mut bursts = collection::Bursts::default();
    let mut checkpoints = Checkpoints::default();
    let mut cadence = Cadence::default();
    let mut published = HashMap::new();
    let roster_mode = watch && market.is_empty();
    let timer_mode = feed.timer.is_some();
    let persist = roster_mode && timer_mode && cycles == 0 && interval.is_none();
    let stagger = roster_mode && cycles == 0 && !timer_mode && interval.is_none();
    let mut persisted = if roster_mode {
        PersistedSchedule::load()
    } else {
        PersistedSchedule::default()
    };
    cadence.calendar.clone_from(&persisted.calendar);
    let mut last_news = std::collections::HashMap::<String, i64>::new();
    if persist {
        last_news = persisted.news.clone();
    }
    let mut next = Instant::now();
    let mut next_roster_poll = Instant::now();
    let mut count = 0;
    let mut parked = false;
    while !crate::stopping() && !feed.shutdown.load(Ordering::Relaxed) {
        let paused = watch && crate::control::paused()?;
        let finished = (cycles != 0 && count >= cycles) || feed.draining();
        if finished && checkpoints.next.is_none() {
            break;
        }
        if parked && !paused {
            next = Instant::now();
            next_roster_poll = Instant::now();
            cadence.reset();
        }
        parked = paused;
        if paused && (cycles == 1 || timer_mode) && count == 0 {
            break;
        }
        let check_now = Instant::now();
        let ready = !finished
            && !paused
            && if roster_mode {
                check_now >= next_roster_poll
            } else {
                check_now >= next
            };
        if ready {
            let start = Instant::now();
            let wall = now();
            let s = Settings::load()?;
            let (requested, active_keys, active_ids) = if roster_mode {
                next_roster_poll = start + Duration::from_secs(1);
                let roster = mandates::load()?;
                let enabled_groups = groups(roster.clone())?;
                let active_ids: std::collections::HashSet<String> = roster
                    .iter()
                    .filter(|m| m.enabled)
                    .map(|m| m.id.clone())
                    .collect();
                let active_keys: std::collections::HashSet<String> =
                    enabled_groups.into_iter().map(|g| g.key).collect();
                // Poll an empty roster too. Clear inactive deadlines and polling
                // gaps so resuming cannot backfill a slot missed while paused.
                let due = cadence.due(
                    roster,
                    start,
                    wall,
                    persist.then_some(&persisted.mandates),
                    interval,
                    stagger,
                );
                if !timer_mode && cycles == 0 && cadence.slots != published {
                    forecast::publish(&cadence.slots, start, wall);
                    published.clone_from(&cadence.slots);
                }
                if active_ids.is_empty() {
                    if cycles != 0 || timer_mode {
                        break;
                    }
                    next_roster_poll = start + Duration::from_secs(2);
                    continue;
                }
                if due.is_empty() {
                    if (timer_mode || cycles != 0)
                        && count == 0
                        && (timer_mode || cadence.slots.is_empty())
                    {
                        // An early wake just before the next slot must not lose
                        // an entire timer period. Poll through the short gap.
                        if cadence.slots.values().any(|slot| {
                            slot.next.saturating_duration_since(start) <= Duration::from_secs(15)
                        }) {
                            continue;
                        }
                        break;
                    }
                    continue;
                }
                (groups(due)?, active_keys, active_ids)
            } else {
                let full = s.plan(market, true)?;
                let key = plan_key(&full)?;
                let mut active_keys = std::collections::HashSet::new();
                active_keys.insert(key.clone());
                (
                    vec![Group {
                        key,
                        full,
                        quiet: s.plan(market, false)?,
                        mandates: vec![None],
                        news_interval: s.news_interval,
                    }],
                    active_keys,
                    std::collections::HashSet::new(),
                )
            };
            if !feed.begin(count + 1) {
                continue;
            }
            last_news.retain(|key, _| active_keys.contains(key));
            if cadence.calendar != persisted.calendar {
                cadence.calendar.retain(|id, _| active_ids.contains(id));
                persisted.calendar.clone_from(&cadence.calendar);
                // Claim this local slot before dispatch so a restart within
                // this minute cannot issue a second copy of the same job.
                save_json(PersistedSchedule::path(), &json!(persisted))?;
            }
            if persist {
                persisted.mandates.retain(|id, _| active_ids.contains(id));
                persisted.news.retain(|key, _| active_keys.contains(key));
            }
            count += 1;
            let mut observations = vec![];
            let admission = if requested.iter().all(|group| {
                group.full.event_moves()
                    || group
                        .mandates
                        .iter()
                        .all(|m| m.as_ref().is_some_and(|m| m.relative_rule().is_some()))
                    || group.full.market_insights()
                    || group.full.providers_only()
            }) {
                V::Null
            } else {
                check_admission(persist)?
            };
            // A large event catalogue can take several minutes. Fetch it alongside
            // other scheduled groups so a Base quote can go straight to analysis.
            let concurrent = persist && requested.len() > 1;
            for g in requested {
                if crate::stopping() || feed.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                let news_grace = if timer_mode && g.news_interval >= 60 {
                    TIMER_JITTER_GRACE_SECONDS
                } else {
                    0
                };
                let news = admission.is_null()
                    && (g
                        .mandates
                        .iter()
                        .flatten()
                        .any(|m| m.settings.calendar.is_some())
                        || last_news.get(&g.key).is_none_or(|&t| {
                            (wall - t).max(0) as u64 + news_grace >= g.news_interval
                        }));
                let plan = if news { g.full } else { g.quiet };
                eprintln!("Public cycle {count} · {} · news {news}", plan.asset());
                if concurrent && plan.event_moves() {
                    let request = plan.clone();
                    for m in g.mandates.iter().flatten() {
                        persisted.mandates.insert(m.id.clone(), wall);
                    }
                    observations.push(Observation {
                        mandates: g.mandates,
                        plan,
                        result: Err(anyhow::anyhow!("Event collection pending")),
                        background: Some(thread::spawn(move || collection::live(&request, false))),
                    });
                    continue;
                }
                let mut result = bursts.collect(&plan, specialist, !admission.is_null());
                // Capacity is host-only. The public receipt was already staged.
                if !admission.is_null()
                    && let Ok(b) = &mut result
                {
                    b["deferred"] = admission.clone();
                }
                if let Ok(b) = &result {
                    if news {
                        last_news.insert(g.key.clone(), wall);
                        if persist {
                            persisted.news.insert(g.key.clone(), wall);
                        }
                    }
                    if persist {
                        for m in g.mandates.iter().flatten() {
                            persisted.mandates.insert(m.id.clone(), wall);
                        }
                    }
                    if plan.asset() == "crypto"
                        && let Some(t) = b["raw_quotes"]["t"].as_i64()
                        && (now() - decisions::CAPTURE_AGE..=now()).contains(&t)
                    {
                        checkpoints.primary(t);
                        feed.record(b);
                    }
                }
                observations.push(Observation {
                    mandates: g.mandates,
                    background: None,
                    plan,
                    result,
                });
            }
            if persist {
                persisted.save();
            }
            observations.sort_by_key(|o| (o.plan.asset() != "crypto", !o.plan.event_moves()));
            // Observe a pause that arrived during collection before handing
            // the result to the consumer (which may immediately resume).
            parked = watch && crate::control::paused()?;
            feed.publish(Sample {
                number: count,
                observations,
            });
            if !roster_mode {
                // Anchor to the public clock, skipping missed slots on slow feeds.
                let step = interval.unwrap_or(s.interval);
                next = start + Duration::from_secs((start.elapsed().as_secs() / step + 1) * step);
            }
            collection::expire(s.retention_days)?;
        }
        if checkpoints.due(now()) {
            match collection::live(&Plan::base_only(None), false) {
                Ok(b) => feed.record(&b),
                Err(err) => eprintln!("Public Base checkpoint unavailable: {err:#}"),
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_drains_only_after_overlapping_collections_finish() {
        let timer = Feed::new(true);
        assert!(timer.begin(1));
        assert!(timer.begin(2));
        assert!(!timer.caught_up(1));
        assert!(!timer.draining());
        assert!(timer.caught_up(2));
        assert!(!timer.begin(3));
        assert!(!timer.shutdown.load(Ordering::Relaxed));
        let continuous = Feed::new(false);
        assert!(continuous.begin(1));
        assert!(!continuous.caught_up(1));
        assert!(continuous.begin(2));
    }
    #[test]
    fn many_mandates_refresh_without_duplicate_work_or_starvation() -> Result<()> {
        let base = Settings::defaults()?;
        let roster = (0..300)
            .map(|i| Mandate {
                agent: None,
                built_in: false,
                starter: None,
                id: i.to_string(),
                name: format!("Study {i}"),
                question: format!("Private question {i}"),
                enabled: true,
                settings: base.clone(),
            })
            .collect::<Vec<_>>();
        let mut grouped = groups(roster.clone())?;
        assert_eq!(grouped.len(), 1);
        let shared = grouped.pop().unwrap();
        let feed = Feed::new(true);
        for number in [2, 3] {
            feed.publish(Sample {
                number,
                observations: vec![Observation {
                    mandates: shared.mandates.clone(),
                    plan: shared.full.clone(),
                    background: None,
                    result: Ok(json!({"fresh":number})),
                }],
            });
        }
        let mut changed = roster[1].clone();
        changed.question = "edited".into();
        assert!(feed.newer(&changed).is_none());
        for m in roster.iter().skip(1) {
            let (n, _, v) = feed.newer(m).unwrap();
            assert_eq!(n, 3);
            assert_eq!(v["fresh"], 3);
            assert!(feed.newer(m).is_none());
        }
        let round = feed.pending.lock().unwrap().take().unwrap();
        assert_eq!(round.observations[0].mandates.len(), 1);
        assert_eq!(round.observations[0].mandates[0].as_ref().unwrap().id, "0");
        Ok(())
    }
    #[test]
    fn separate_questions_share_only_identical_public_plans() -> Result<()> {
        let m = Mandate {
            agent: None,
            built_in: false,
            starter: None,
            id: "a".into(),
            name: "Private title".into(),
            enabled: true,
            question: "Private canary".into(),
            settings: Settings::defaults()?,
        };
        let mut other = m.clone();
        other.question = "Another question".into();
        other.id = "b".into();
        let mut markets = m.clone();
        markets.settings.markets = vec!["commodities".into(), "prediction-markets".into()];
        let mut paused = m.clone();
        paused.enabled = false;
        paused.settings.markets = vec!["stocks".into()];
        let mut with_provider = other.clone();
        with_provider.settings.plugins =
            serde_json::from_value(json!([{"provider":"fred","action":"fred_signal"}]))?;
        let separate = groups(vec![m.clone(), with_provider])?;
        assert_eq!(separate.len(), 2);
        assert!(separate.iter().any(|g| !g.quiet.plugins.is_empty()));
        let runs = groups(vec![m, other, markets, paused])?;
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].full.asset(), "all");
        assert_eq!(runs[1].full.asset(), "crypto");
        assert_eq!(runs[1].mandates.len(), 2);
        assert!(runs.iter().all(|g| !g.key.contains("Private")));
        Ok(())
    }
    #[test]
    fn fixed_deadlines_and_no_decision_feedback() {
        let mut c = Checkpoints::default();
        c.primary(1000);
        let times: Vec<_> = (1000..1350).filter(|t| c.due(*t)).collect();
        assert_eq!(times, [1061, 1121, 1181, 1241, 1286]);
        assert_eq!(c.next, None);
        c.primary(1400);
        c.primary(1460);
        assert!(!c.due(1461));
        assert!(c.due(1521));
        assert!(!c.due(1800));
        c.primary(2000);
        assert!(c.due(2160));
        assert_eq!(c.next, Some(2181));
    }
    #[test]
    fn only_fresh_later_heads_and_latest_pending_primary() {
        let feed = Feed::default();
        for n in [1, 2, 3] {
            feed.publish(Sample {
                number: n,
                observations: vec![],
            });
        }
        assert_eq!(feed.pending.lock().unwrap().take().unwrap().number, 3);
        for (b, t) in [(2, 159), (3, 160), (4, 161), (5, 165), (6, 169)] {
            feed.record(&json!({"raw_quotes":{"b":b,"t":t}}));
        }
        assert!(feed.eligible(100, 120, 1, 159).is_none());
        assert_eq!(
            feed.eligible(100, 161, 1, 168).unwrap()["raw_quotes"]["b"],
            5
        );
        assert!(feed.eligible(100, 165, 1, 168).is_none());
        assert!(feed.eligible(100, 120, 1, 185).is_none());
    }
    #[test]
    fn calendar_only_runs_at_selected_local_minutes_even_after_restart() -> Result<()> {
        use chrono::TimeZone;
        let mut task = crate::templates::market_starter(0)?;
        task.built_in = false;
        task.settings.calendar = Some(crate::calendar::Calendar {
            days: vec![1, 2, 3, 4, 5],
            times: vec!["08:00".into(), "16:30".into()],
        });
        let mut c = Cadence::default();
        let due = |c: &mut Cadence, day, h, m, s| {
            let wall = chrono::Local
                .with_ymd_and_hms(2026, 6, day, h, m, s)
                .unwrap()
                .timestamp();
            c.due(vec![task.clone()], Instant::now(), wall, None, None, true)
                .len()
        };
        assert_eq!(due(&mut c, 5, 7, 59, 59), 0);
        assert_eq!(due(&mut c, 5, 8, 0, 0), 1);
        assert_eq!(due(&mut c, 5, 8, 0, 17), 0);
        let mut restarted = Cadence {
            calendar: c.calendar,
            ..Default::default()
        };
        assert_eq!(due(&mut restarted, 5, 8, 0, 33), 0);
        assert_eq!(due(&mut restarted, 5, 16, 29, 57), 0);
        // A slow collector in a running watcher can cross the minute boundary.
        assert_eq!(due(&mut restarted, 5, 16, 31, 1), 1);
        assert_eq!(due(&mut restarted, 6, 8, 0, 0), 0);
        assert_eq!(due(&mut restarted, 7, 8, 0, 0), 0);
        assert_eq!(due(&mut restarted, 8, 8, 0, 5), 1);
        assert_eq!(due(&mut Cadence::default(), 8, 8, 1, 0), 0);
        Ok(())
    }

    #[test]
    fn resuming_after_all_projects_pause_skips_calendar_slots_during_the_pause() -> Result<()> {
        use chrono::TimeZone;
        let mut task = crate::templates::market_starter(0)?;
        task.settings.calendar = Some(crate::calendar::Calendar {
            days: vec![5],
            times: vec!["08:00".into(), "08:03".into()],
        });
        let mut cadence = Cadence::default();
        let mut poll = |enabled, h, m| {
            task.enabled = enabled;
            let wall = chrono::Local
                .with_ymd_and_hms(2026, 6, 5, h, m, 0)
                .unwrap()
                .timestamp();
            cadence
                .due(vec![task.clone()], Instant::now(), wall, None, None, true)
                .len()
        };
        assert_eq!(poll(true, 7, 59), 0);
        assert_eq!(poll(false, 8, 0), 0);
        assert_eq!(poll(true, 8, 2), 0);
        assert_eq!(poll(true, 8, 3), 1);
        Ok(())
    }

    #[test]
    fn shared_plan_keeps_independent_five_minute_and_hourly_turns() -> Result<()> {
        let fast = crate::templates::market_starter(0)?;
        let mut hourly = fast.clone();
        hourly.id = "hourly".into();
        hourly.built_in = false;
        hourly.settings.interval = 3600;
        hourly.settings.stocks.reverse();
        let mut other = fast.clone();
        other.id = "other".into();
        other.built_in = false;
        other.question = "Another watch".into();
        let roster = vec![fast, hourly, other];
        let t = Instant::now();
        let mut cadence = Cadence::default();
        for minute in 0..=120 {
            let due = cadence.due(
                roster.clone(),
                t + Duration::from_secs(minute * 60),
                1000 + minute as i64 * 60,
                None,
                None,
                true,
            );
            assert_eq!(due.iter().any(|m| m.id == "hourly"), minute % 60 == 0);
            assert_eq!(
                due.len(),
                if minute % 60 == 0 {
                    3
                } else if minute % 5 == 0 {
                    2
                } else {
                    0
                }
            );
            assert_eq!(groups(due)?.len(), usize::from(minute % 5 == 0));
        }
        Ok(())
    }
    #[test]
    fn per_mandate_cadence_and_staggering() -> Result<()> {
        let mut base = Settings::defaults()?;
        base.interval = 300;
        let dex = Mandate {
            agent: None,
            built_in: false,
            starter: None,
            id: "dex".into(),
            name: "Base DEX".into(),
            enabled: true,
            question: "Base".into(),
            settings: base.clone(),
        };
        let mut comm = dex.clone();
        comm.id = "comm".into();
        comm.settings.interval = 1200;
        comm.settings.markets = vec!["commodities".into()];
        let mut ai = dex.clone();
        ai.id = "ai".into();
        ai.settings.interval = 1800;
        ai.settings.markets = vec!["stocks".into()];
        let roster = vec![ai.clone(), comm.clone(), dex.clone()];
        let t0 = Instant::now();
        let mut cadence = Cadence::default();
        let ids = |list: Vec<Mandate>| list.into_iter().map(|m| m.id).collect::<Vec<_>>();
        // At t0 only the shortest-interval mandate fires immediately; others stagger.
        assert_eq!(
            ids(cadence.due(roster.clone(), t0, 1000, None, None, true)),
            ["dex"]
        );
        assert_eq!(
            ids(cadence.due(
                roster.clone(),
                t0 + Duration::from_secs(89),
                1089,
                None,
                None,
                true
            )),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(cadence.due(
                roster.clone(),
                t0 + Duration::from_secs(90),
                1090,
                None,
                None,
                true
            )),
            ["comm"]
        );
        assert_eq!(
            ids(cadence.due(
                roster.clone(),
                t0 + Duration::from_secs(180),
                1180,
                None,
                None,
                true
            )),
            ["ai"]
        );
        // At t0+300 only dex fires again; comm and ai stay on their staggered phases.
        assert_eq!(
            ids(cadence.due(
                roster.clone(),
                t0 + Duration::from_secs(300),
                1300,
                None,
                None,
                true
            )),
            ["dex"]
        );
        assert_eq!(
            ids(cadence.due(
                roster.clone(),
                t0 + Duration::from_secs(1200),
                2200,
                None,
                None,
                true
            )),
            ["dex"]
        );
        assert_eq!(
            ids(cadence.due(
                roster.clone(),
                t0 + Duration::from_secs(1290),
                2290,
                None,
                None,
                true
            )),
            ["comm"]
        );
        // Shortening an interval clamps next_due so the edit takes effect promptly.
        let mut faster_ai = ai.clone();
        faster_ai.settings.interval = 60;
        let updated = vec![dex.clone(), comm.clone(), faster_ai];
        assert_eq!(
            ids(cadence.due(
                updated.clone(),
                t0 + Duration::from_secs(1300),
                2300,
                None,
                None,
                true
            )),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(cadence.due(
                updated,
                t0 + Duration::from_secs(1360),
                2360,
                None,
                None,
                true
            )),
            ["ai"]
        );
        // Persisted schedule across separate systemd timer invocations (--until-idle).
        let mut persisted = HashMap::new();
        persisted.insert("dex".into(), 1000);
        persisted.insert("comm".into(), 1000);
        persisted.insert("ai".into(), 1000);
        let mut fresh_process = Cadence::default();
        // 296s later (within 5s timer jitter grace): only dex (300s) is due.
        assert_eq!(
            ids(fresh_process.due(roster.clone(), t0, 1296, Some(&persisted), None, false)),
            ["dex"]
        );
        // 1200s later: dex and comm are due; ai (1800s) is still skipped.
        let mut fresh_process_2 = Cadence::default();
        assert_eq!(
            ids(fresh_process_2.due(roster.clone(), t0, 2200, Some(&persisted), None, false)),
            ["dex", "comm"]
        );
        // 1800s later: all three are due.
        let mut fresh_process_3 = Cadence::default();
        assert_eq!(
            ids(fresh_process_3.due(roster, t0, 2800, Some(&persisted), None, false)),
            ["dex", "comm", "ai"]
        );
        Ok(())
    }
    #[test]
    fn publish_merges_distinct_mandates_without_dropping_pending() -> Result<()> {
        let mut comm_settings = Settings::defaults()?;
        comm_settings.markets = vec!["commodities".into()];
        let comm = Mandate {
            agent: None,
            built_in: false,
            starter: None,
            id: "comm".into(),
            name: "Commodities".into(),
            enabled: true,
            question: "Gold".into(),
            settings: comm_settings,
        };
        let dex = Mandate {
            agent: None,
            built_in: false,
            starter: None,
            id: "dex".into(),
            name: "Base DEX".into(),
            enabled: true,
            question: "Base".into(),
            settings: Settings::defaults()?,
        };
        let feed = Feed::default();
        feed.publish(Sample {
            number: 1,
            observations: vec![Observation {
                mandates: vec![Some(comm.clone())],
                plan: comm.settings.plan("", true)?,
                background: None,
                result: Ok(json!({"n": 1})),
            }],
        });
        feed.publish(Sample {
            number: 2,
            observations: vec![Observation {
                mandates: vec![Some(dex.clone())],
                plan: dex.settings.plan("", true)?,
                background: None,
                result: Ok(json!({"n": 2})),
            }],
        });
        // A newer DEX scan supersedes only the older DEX scan, keeping Commodities intact.
        feed.publish(Sample {
            number: 3,
            observations: vec![Observation {
                mandates: vec![Some(dex.clone())],
                plan: dex.settings.plan("", true)?,
                background: None,
                result: Ok(json!({"n": 3})),
            }],
        });
        let pending = feed.pending.lock().unwrap().take().unwrap();
        assert_eq!(pending.number, 3);
        assert_eq!(pending.observations.len(), 2);
        // Crypto is sorted first for deadline-sensitive analysis.
        assert_eq!(pending.observations[0].plan.asset(), "crypto");
        assert_eq!(pending.observations[0].result.as_ref().unwrap()["n"], 3);
        assert_eq!(pending.observations[1].plan.asset(), "commodities");
        assert_eq!(pending.observations[1].result.as_ref().unwrap()["n"], 1);
        Ok(())
    }
}
