//! One allowlist for writing and reading. Private credentials, model routes,
//! jobs, pending deliveries and alert baselines never become recovery inputs.
use super::*;
use crate::{mandates::Mandate, plan::Settings};
use anyhow::bail;
use serde_json::{Value as V, json};
use std::{
    io::{BufRead, BufReader, BufWriter},
    sync::LazyLock,
};

pub(super) fn lock(root: &Path) -> Result<Vec<File>> {
    let mut locks = Vec::new();
    let state = root.join("state");
    if !state.try_exists()? {
        fs::create_dir(&state)?;
    }
    directory(&state)?;
    for name in [
        "state/research-workers.lock",
        "state/watch.lock",
        "state/research.lock",
        "state/validation.lock",
        "state/validation-followup.lock",
        "mandates.lock",
    ] {
        let path = root.join(name);
        // Take the normal worker gate even if the first watcher has never
        // started. Do not unlink a lock on release, a queued worker can
        // already hold a descriptor for that inode.
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let meta = file.metadata()?;
        ensure!(meta.is_file() && meta.nlink() == 1, "Invalid profile lock");
        file.try_lock()
            .context("Profile is busy. Stop research and finish saving changes before backup.")?;
        // The worker gate already prevents a new watch. Keeping watch.lock
        // would make status incorrectly report a running watcher.
        if name != "state/watch.lock" {
            locks.push(file);
        }
    }
    Ok(locks)
}

// Only enter directories which the app owns. User-created subfolders,
// model repositories and previous backups are never walked.
fn folder(parts: &[&str]) -> bool {
    match parts {
        ["state" | "sources"]
        | [
            "state",
            "cards" | "staged" | "validations" | "research" | "traces" | "delivery" | "memory"
            | "audit" | "event-moves",
        ]
        | ["state", "audit", "mandates" | "runs"]
        | ["state", "memory", "entries"]
        | ["state", "research", "daily"] => true,
        ["state", "research", id] => id.starts_with("study-"),
        ["state", "event-moves", id] => id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        _ => false,
    }
}
fn selected(parts: &[&str]) -> bool {
    match parts {
        [
            "profile.json" | "mandates.json" | "collection.json" | "edge_rules.json"
            | "validation.json",
        ]
        | [
            "sources",
            "providers.json" | "latest.json" | "history.sqlite",
        ]
        | [
            "state",
            "research-hours.json" | "news.sqlite3" | "warehouse.sqlite3",
        ]
        | ["state", "memory", "lessons.jsonl" | "settlements.jsonl"]
        | [
            "state",
            "audit",
            "mandate_runs.jsonl" | "collector_requests.jsonl" | "dex_alerts.jsonl",
        ]
        | ["state", "research", "register.json"] => true,
        ["state", "cards" | "traces" | "delivery", file] | ["state", "memory", "entries", file] => {
            file.starts_with("card-") && file.ends_with(".json")
        }
        ["state", "staged" | "validations", file]
        | ["state", "audit", "mandates" | "runs", file]
        | ["state", "research", "daily", file] => file.ends_with(".json"),
        ["state", "event-moves", _, file] => *file != "baseline.json" && file.ends_with(".json"),
        ["state", "research", id, file] if id.starts_with("study-") => {
            matches!(
                *file,
                "report.json"
                    | "study.json"
                    | "observations.json"
                    | "resources.json"
                    | "frozen.json"
                    | "quotes.jsonl"
                    | "news.jsonl"
                    | "pending-review.json"
            ) || (file.starts_with("board-") && file.ends_with(".json"))
        }
        _ => false,
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Stamp {
    file: (u64, u64, i64, i64),
    wal: Option<(u64, u64, i64, i64)>,
}

fn stamp(m: &fs::Metadata) -> (u64, u64, i64, i64) {
    (m.ino(), m.len(), m.ctime(), m.ctime_nsec())
}
pub(super) fn inventory(root: &Path, strict: bool) -> Result<BTreeMap<String, Stamp>> {
    fn walk(root: &Path, dir: &str, strict: bool, map: &mut BTreeMap<String, Stamp>) -> Result<()> {
        for entry in fs::read_dir(root.join(dir))? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                ensure!(!strict, "Non-UTF-8 archive path");
                continue;
            };
            let key = if dir.is_empty() {
                name.into()
            } else {
                format!("{dir}/{name}")
            };
            let parts: Vec<_> = key.split('/').collect();
            let valid = name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                && !name.starts_with('.');
            if valid && folder(&parts) {
                ensure!(
                    entry.file_type()?.is_dir(),
                    "Expected directory without links in research data"
                );
                walk(root, &key, strict, map)?;
            } else if valid && selected(&parts) {
                let m = entry.metadata()?;
                ensure!(
                    m.is_file() && m.nlink() == 1,
                    "Refusing links or special files in research data"
                );
                // Committed SQLite rows can change without touching the main
                // database file while a WAL writer remains open.
                let mut wal = None;
                if name.ends_with(".sqlite") || name.ends_with(".sqlite3") {
                    let path = root.join(format!("{key}-wal"));
                    match path.symlink_metadata() {
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Ok(meta) if meta.is_file() && meta.nlink() == 1 => {
                            if meta.len() > 0 {
                                wal = Some(stamp(&meta));
                            }
                        }
                        _ => bail!("Unexpected SQLite write-ahead log"),
                    }
                }
                map.insert(
                    key,
                    Stamp {
                        file: stamp(&m),
                        wal,
                    },
                );
                ensure!(map.len() <= 500_000, "Too many files in snapshot");
            } else {
                ensure!(!strict, "Unexpected file in backup data");
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    walk(root, "", strict, &mut files)?;
    Ok(files)
}

static SECRET: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
    r#"(?ix)(?:\b(?:api[_.-]?key|password|passwd|secret|bot[_.-]?token|access[_.-]?token|authorization|private[_.-]?key|credentials)["']?\s*[:=]\s*\S|\bbearer\s+[\w.+/-]{6,}|-----BEGIN\s+(?:\w+\s+)*PRIVATE\s+KEY-----|https?://[^\s/@]+:[^\s/@]+@|\bsk-[a-z0-9_-]{20,}|\b\d{6,12}:[\w-]{30,}|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b)"#
).unwrap()
});

pub(super) fn check_text(text: &str) -> Result<()> {
    ensure!(
        !SECRET.is_match(text),
        "Possible embedded credential. Remove it before continuing."
    );
    Ok(())
}

pub(super) fn check_json(v: &V) -> Result<()> {
    match v {
        V::Object(obj) => {
            for (name, value) in obj {
                let key = name.to_ascii_lowercase().replace(['-', '_', '.'], "");
                // Numeric venue token IDs on Polymarket are public instrument identifiers.
                let market_token = key == "token"
                    && obj.contains_key("price")
                    && value
                        .as_str()
                        .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()));
                ensure!(
                    market_token
                        || ![
                            "apikey",
                            "accesskey",
                            "privatekey",
                            "secret",
                            "password",
                            "passwd",
                            "credential",
                            "credentials",
                            "token",
                            "authorization",
                            "cookie",
                            "pairing",
                            "chatid"
                        ]
                        .iter()
                        .any(|k| key.ends_with(k)),
                    "Credential field found in research data. Remove it before continuing."
                );
                check_text(name)?;
                check_json(value)?;
            }
        }
        V::Array(rows) => {
            for row in rows {
                check_json(row)?;
            }
        }
        V::String(text) => check_text(text)?,
        _ => {}
    }
    Ok(())
}

fn sanitize(name: &str, v: &mut V) -> Result<()> {
    match name {
        "profile.json" => {
            crate::team::validate_saved(v)?;
            let obj = v.as_object_mut().context("Expected a profile object")?;
            obj.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "active_chat_model"
                        | "team_models"
                        | "active_decision_model"
                        | "use_decision_model"
                        | "interests"
                        | "venues"
                        | "owner_name"
                        | "research_mandate"
                        | "mandate_name"
                        | "mandate_enabled"
                        | "mandate_deleted"
                        | "portfolio"
                )
            });
            if let Some(portfolio) = obj.get_mut("portfolio") {
                portfolio
                    .as_object_mut()
                    .context("Invalid portfolio")?
                    .retain(|k, _| {
                        matches!(
                            k.as_str(),
                            "base_currency"
                                | "capital_usd"
                                | "max_position_usd"
                                | "min_move_pct_for_review"
                                | "order_size_weth"
                                | "min_net_edge_usd"
                                | "holdings"
                        )
                    });
            }
            v["notifications"] = json!({"mode":"local"});
        }
        "collection.json" => serde_json::from_value::<Settings>(v.clone())?.validate()?,
        "mandates.json" => {
            let mut ids = std::collections::BTreeSet::from([crate::mandates::PRIMARY.to_owned()]);
            for item in serde_json::from_value::<Vec<Mandate>>(v.clone())? {
                ensure!(ids.insert(item.id.clone()), "Duplicate mandate ID");
                ensure!(
                    item.id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                        && !item.id.is_empty(),
                    "Invalid mandate ID"
                );
                item.settings.validate_project(!item.enabled)?;
            }
        }
        _ => {}
    }
    check_json(v)
}

const LIMIT: u64 = 64 << 20;
pub(super) fn transfer(source: &Path, dest: &Path, name: &str) -> Result<()> {
    let path = source.join(name);
    let input = regular(&path)?;
    let modified = input.metadata()?.modified()?;
    let target = dest.join(name);
    fs::create_dir_all(target.parent().unwrap())?;
    if name.ends_with(".sqlite3") || name.ends_with(".sqlite") {
        database::copy(name, &path, &target)?;
    } else if name.ends_with(".jsonl") {
        let mut input = BufReader::new(input);
        let mut out = BufWriter::new(File::create_new(&target)?);
        let mut line = Vec::new();
        loop {
            line.clear();
            if input
                .by_ref()
                .take(LIMIT + 1)
                .read_until(b'\n', &mut line)?
                == 0
            {
                break;
            }
            ensure!(line.len() as u64 <= LIMIT, "Oversized record");
            if !line.iter().all(u8::is_ascii_whitespace) {
                let row = parse(&line)?;
                check_json(&row)?;
            }
            out.write_all(&line)?;
        }
        out.flush()?;
    } else {
        let mut bytes = Vec::new();
        input.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            bail!("Oversized research file");
        }
        let mut v = parse(&bytes)?;
        sanitize(name, &mut v)?;
        if name == "profile.json" {
            bytes = serde_json::to_vec_pretty(&v)?;
        }
        private_write(&target, &bytes)?;
        if name == "sources/providers.json" {
            crate::sources::enabled_providers(&dest.join("sources"))?;
        }
    }
    let file = regular(&target)?;
    file.set_modified(modified)?;
    file.sync_all()?;
    Ok(())
}

// Preserve exact record bytes (including hashes over study files). A normal
// Value parse would silently drop earlier duplicate keys during inspection.
fn parse(bytes: &[u8]) -> Result<V> {
    struct Unique;
    impl<'de> serde::Deserialize<'de> for Unique {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            d.deserialize_any(Unique)
        }
    }
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = Unique;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("JSON with distinct keys")
        }
        fn visit_unit<E>(self) -> std::result::Result<Unique, E> {
            Ok(self)
        }
        fn visit_str<E>(self, _: &str) -> std::result::Result<Unique, E> {
            Ok(self)
        }
        fn visit_bool<E>(self, _: bool) -> std::result::Result<Unique, E> {
            Ok(self)
        }
        fn visit_u64<E>(self, _: u64) -> std::result::Result<Unique, E> {
            Ok(self)
        }
        fn visit_i64<E>(self, _: i64) -> std::result::Result<Unique, E> {
            Ok(self)
        }
        fn visit_f64<E>(self, _: f64) -> std::result::Result<Unique, E> {
            Ok(self)
        }
        fn visit_seq<S: serde::de::SeqAccess<'de>>(
            self,
            mut seq: S,
        ) -> std::result::Result<Unique, S::Error> {
            while seq.next_element::<Unique>()?.is_some() {}
            Ok(self)
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Unique, M::Error> {
            let mut names = std::collections::BTreeSet::new();
            while let Some(name) = map.next_key::<String>()? {
                if !names.insert(name) {
                    return Err(serde::de::Error::custom("Duplicate JSON key"));
                }
                map.next_value::<Unique>()?;
            }
            Ok(self)
        }
    }
    serde_json::from_slice::<Unique>(bytes).context("Invalid or duplicate JSON fields")?;
    Ok(serde_json::from_slice(bytes)?)
}
