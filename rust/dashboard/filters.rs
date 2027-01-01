//! Select saved decisions before applying any display limit. Cache only
//! metadata, never private notes, rendered HTML or open file handles.
use super::*;
use crate::mandates::Mandate;
use std::{collections::HashMap, os::unix::fs::MetadataExt, path::Path};

#[derive(Clone)]
struct Entry {
    version: (u64, i64, i64),
    id: String,
    completed: i64,
    mandate: String,
    name: String,
    scope: Option<(String, String)>,
    review: bool,
    score: f64,
    degraded: bool,
    alert: Option<String>,
    observation: Option<(String, String, i64)>,
}

fn mandate(card: &V) -> &str {
    card["mandate_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("unassigned")
}

fn scope(card: &V) -> Option<(String, String)> {
    if card["source_mode"] != "live-openshell-a" {
        return None;
    }
    Some((
        card["mandate_revision"].as_str()?.into(),
        card["strategy_id"].as_str()?.into(),
    ))
}

// Share the metadata scan across all rendered findings on a page. Restrict
// comparisons to the last decision already completed at collection time.
#[derive(Default)]
pub(super) struct History(std::cell::OnceCell<Vec<Entry>>);
impl History {
    pub(super) fn previous(&self, root: &Path, card: &V) -> Option<V> {
        let id = card["mandate_id"].as_str()?;
        let key = scope(card)?;
        let seen = chrono::DateTime::parse_from_rfc3339(card["first_seen_utc"].as_str()?)
            .ok()?
            .timestamp_millis();
        let item = self
            .0
            .get_or_init(|| index(root).unwrap_or_default())
            .iter()
            .filter(|e| e.mandate == id && e.scope.as_ref() == Some(&key) && e.completed < seen)
            .max_by_key(|e| e.completed)?;
        let (prev, _) = reports::saved_card(root, &item.id)?;
        let created = chrono::DateTime::parse_from_rfc3339(prev["created_utc"].as_str()?)
            .ok()?
            .timestamp_millis();
        (created < seen
            && prev["mandate_id"] == id
            && scope(&prev)? == key
            && prev["snapshot_id"] != card["snapshot_id"])
            .then_some(prev)
    }
}

fn index(root: &Path) -> Result<Vec<Entry>> {
    static CACHE: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);
    let dir = root.join("cards");
    if !dir.try_exists()? || !dir.symlink_metadata()?.is_dir() {
        return Ok(vec![]);
    }
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let mut previous = guard.take().unwrap_or_default();
    let mut next = HashMap::new();
    for file in fs::read_dir(dir)?.flatten() {
        let path = file.path();
        let Some(id) = path.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        if !reports::card_id(id) || path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Ok(meta) = file.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let version = (meta.ino(), meta.ctime(), meta.ctime_nsec());
        let entry = match previous.remove(&path) {
            Some(old) if old.version == version => old,
            _ => {
                let Some((card, modified)) = reports::saved_card(root, id) else {
                    continue;
                };
                Entry {
                    version,
                    id: id.to_string(),
                    completed: reports::completed(&card, modified),
                    mandate: mandate(&card).into(),
                    name: card["mandate_name"]
                        .as_str()
                        .unwrap_or("No recorded project")
                        .chars()
                        .take(80)
                        .collect(),
                    scope: scope(&card),
                    review: card["verdict"] == "REVIEW",
                    score: score(&card),
                    degraded: degraded(&card),
                    alert: None,
                    observation: observation_key(&card),
                }
            }
        };
        next.insert(path, entry);
    }
    let entries = next.values().cloned().collect();
    *guard = Some(next);
    Ok(entries)
}

fn newest_first(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    b.completed.cmp(&a.completed).then_with(|| a.id.cmp(&b.id))
}

// Alerts are observations, never scored trading decisions. Merge them only
// into the review feed, outside the card cache and comparison history.
fn recent_alerts(root: &Path, roster: &[Mandate]) -> Vec<Entry> {
    let mut entries = vec![];
    let now = crate::now();
    let window = now - 86400..=now;
    for m in roster {
        let key = crate::digest(&m.id);
        let mut add = |time: i64, id: String, line: &str| {
            if !window.contains(&time) || line.trim().is_empty() {
                return;
            }
            entries.push(Entry {
                version: (0, 0, 0),
                id,
                completed: time * 1000,
                mandate: m.id.clone(),
                name: m.name.clone(),
                scope: None,
                review: true,
                score: 0.,
                degraded: false,
                observation: None,
                alert: Some(line.to_owned()),
            });
        };
        if m.settings.market_insights() {
            if let Some(saved) = crate::market_insights::saved_review(m) {
                for alert in crate::rows(&saved["alerts"]) {
                    if let Some(time) = alert["t"].as_i64().and_then(|t| t.checked_mul(300)) {
                        add(
                            time,
                            format!("market-{key}-{}", txt(&alert["key"])),
                            txt(&alert["line"]),
                        );
                    }
                }
            }
            continue;
        }
        if !m.settings.extras.iter().any(|e| e == "event-moves") {
            continue;
        }
        let base = root.join("event-moves");
        if !base.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let dir = base.join(key);
        if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        let revision = m.revision();
        for file in files.flatten() {
            let name = file.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(id) = name.strip_suffix(".json") else {
                continue;
            };
            let time = id
                .strip_prefix("events-rust-")
                .and_then(|s| s.split_once('-'))
                .and_then(|(ts, _)| ts.parse::<i64>().ok());
            if !time.is_some_and(|t| window.contains(&t)) {
                continue;
            }
            let Some((record, _)) = reports::document(&dir, name) else {
                continue;
            };
            if record["revision"] != revision || record["snapshot_id"] != id {
                continue;
            }
            for (i, item) in crate::rows(&record["moves"]).iter().enumerate() {
                if let Some(time) = item["observed_ts"].as_i64() {
                    add(time, format!("{id}-{i}"), txt(&item["line"]));
                }
            }
        }
    }
    entries
}

fn alert_detail(line: &str) -> String {
    let label = if line.starts_with("https://polymarket.com/event/")
        || line.starts_with("https://kalshi.com/markets/")
    {
        "Open market"
    } else if line.starts_with("https://news.google.com/rss/articles/") {
        "Read related news"
    } else {
        return html_escape::encode_text(line).into_owned();
    };
    format!(
        r#"<a target="_blank" rel="noopener noreferrer" href="{}">{label} ↗</a>"#,
        html_escape::encode_double_quoted_attribute(line)
    )
}

fn review_item(entry: &Entry, title: &str, source: &str, action: String) -> String {
    use html_escape::encode_text;
    let time = chrono::DateTime::from_timestamp_millis(entry.completed)
        .map(|t| t.format("%d %b %Y · %H:%M UTC").to_string())
        .unwrap_or_else(|| "Time unavailable".into());
    format!(
        r#"<li class="review-item"><div><strong>{}</strong><small>{} · {} · {time}</small></div>{action}</li>"#,
        encode_text(title),
        encode_text(&entry.name),
        encode_text(source)
    )
}

fn render_alert(entry: &Entry, line: &str) -> String {
    let (headline, details) = line.split_once('\n').unwrap_or((line, ""));
    if entry.id.starts_with("market-") {
        return review_item(
            entry,
            headline,
            "AI alert · Values checked",
            format!(
                r#"<a href="/market-insights/{}">Market Insights →</a>"#,
                crate::digest(&entry.mandate)
            ),
        );
    }
    // Price alerts have no saved decision. Keep their original context and
    // vetted links available on demand without manufacturing a report.
    let action = if details.trim().is_empty() {
        String::new()
    } else {
        format!(
            r#"<details data-key="{}"><summary>View alert</summary><p>{}</p></details>"#,
            crate::digest(&entry.id),
            details
                .lines()
                .map(alert_detail)
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    review_item(entry, headline, "Price alert · Cause unverified", action)
}

fn render_review(entry: &Entry, card: &V) -> String {
    let title = card["alpha_metrics"]["instrument"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Research decision");
    let source = findings::source_label(card["source_mode"].as_str());
    // Only indexed, validated card IDs can become report paths.
    review_item(
        entry,
        title,
        source,
        format!(r##"<a href="#/reports/{}">View report →</a>"##, entry.id),
    )
}

pub(crate) fn overview(root: &Path, roster: &[Mandate]) -> Result<(V, Option<String>)> {
    let items = index(root)?;
    let latest_review = items
        .iter()
        .filter(|i| i.review)
        .min_by(|a, b| newest_first(a, b))
        .map(|i| i.id.clone());
    let mut by_mandate = std::collections::BTreeMap::new();
    let mut total = 0;
    for item in items.into_iter().chain(recent_alerts(root, roster)) {
        let count = usize::from(item.review);
        total += count;
        let entry = by_mandate
            .entry(item.mandate)
            .or_insert((0, i64::MIN, String::new()));
        entry.0 += count;
        if item.completed > entry.1 {
            entry.1 = item.completed;
            entry.2 = item.name;
        }
    }
    let mandates = by_mandate
        .into_iter()
        .map(|(id, (reviews, _, name))| json!({"id":id,"reviews":reviews,"name":name}))
        .collect::<Vec<_>>();
    Ok((json!({"reviews":total,"mandates":mandates}), latest_review))
}

pub(super) fn page(root: &Path, query: &str, limit: usize, roster: &[Mandate]) -> Result<Vec<u8>> {
    let mut page = 1;
    let mut reviews = false;
    let mut selected = String::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "page" => page = value.parse::<usize>()?,
            "reviews" => reviews = value.parse::<bool>()?,
            "mandate" => selected = value.into_owned(),
            _ => anyhow::bail!("Invalid filter"),
        }
    }
    let mut items = index(root)?;
    if reviews {
        items.extend(recent_alerts(root, roster));
    }
    items.retain(|i| (selected.is_empty() || selected == i.mandate) && (!reviews || i.review));
    items.sort_unstable_by(newest_first);
    if !reviews {
        // Use the same ranking window, scoped to this mandate.
        items.truncate(100);
        let mut seen = std::collections::HashSet::new();
        items.retain(|i| {
            i.observation
                .as_ref()
                .is_none_or(|k| seen.insert(k.clone()))
        });
        items.sort_by(|a, b| {
            a.degraded
                .cmp(&b.degraded)
                .then_with(|| b.score.total_cmp(&a.score))
        });
    }
    let size = limit.clamp(1, 100);
    let pages = items.len().div_ceil(size).max(1);
    let page = page.clamp(1, pages);
    let staged = root.join("staged");
    let history = History::default();
    let html = items
        .iter()
        .skip((page - 1) * size)
        .take(size)
        .filter_map(|i| {
            if let Some(line) = &i.alert {
                return Some(render_alert(i, line));
            }
            let (card, _) = reports::saved_card(root, &i.id)?;
            ((selected.is_empty() || mandate(&card) == selected)
                && (!reviews || card["verdict"] == "REVIEW"))
                .then(|| {
                    if reviews {
                        render_review(i, &card)
                    } else {
                        findings::render(&card, &staged, &history)
                    }
                })
        })
        .collect::<String>();
    Ok(serde_json::to_vec(
        &json!({"count":items.len(),"page":page,"pages":pages,"html":html}),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_links_are_limited_to_known_sources_and_escape_attributes() {
        assert!(!alert_detail("https://kalshi.com.example.com/markets/").contains("<a"));
        assert!(!alert_detail("<script>alert(1)</script>").contains("<script>"));
        let link = alert_detail(r#"https://kalshi.com/markets/test" onclick="alert(1)"#);
        assert!(link.contains("Open market") && !link.contains(r#"onclick=""#));
    }

    #[test]
    fn review_rows_link_to_reports_and_leave_the_details_there() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        save_json(
            root.join("cards/card-demo.json"),
            &json!({
                "card_id":"card-demo","verdict":"REVIEW","source_mode":"archive",
                "mandate_name":"<script>","alpha_metrics":{"instrument":"ABC & DEF"},
                "analyst_summary":"private summary","strongest_objection":"private objection"
            }),
        )?;
        let result: V = serde_json::from_slice(&page(root, "reviews=true", 10, &[])?)?;
        let html = txt(&result["html"]);
        assert!(html.contains("ABC &amp; DEF") && html.contains("&lt;script&gt;"));
        assert!(html.contains("Archive replay") && html.contains("#/reports/card-demo"));
        assert!(
            !html.contains("private") && !html.contains("<article") && !html.contains("<details")
        );
        Ok(())
    }

    #[test]
    fn filters_precede_ranking_and_pagination() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let put = |id: &str, m: Option<&str>, verdict: &str, year: u16, score: u8| {
            let c = json!({"card_id":id, "verdict":verdict,"mandate_id":m,
                "created_utc":format!("{year}-12-21T14:00:00Z"), "alpha_metrics":{"alpha_score":score}});
            save_json(root.join(format!("cards/{id}.json")), &c)
        };
        put("card-old", Some("a"), "REVIEW", 2023, 43)?;
        put("card-recent", Some("a"), "REVIEW", 2024, 42)?;
        put("card-legacy", None, "REVIEW", 2022, 40)?;
        for i in 0..101 {
            put(
                &format!("card-other-{i}"),
                Some("b"),
                "INSUFFICIENT_EVIDENCE",
                2025,
                100,
            )?;
        }
        put("card-reject", Some("a"), "REJECT", 2026, 98)?;
        std::os::unix::fs::symlink(
            root.join("cards/card-old.json"),
            root.join("cards/card-link.json"),
        )?;
        let get = |query| -> Result<V> { Ok(serde_json::from_slice(&page(root, query, 1, &[])?)?) };
        let (counts, latest) = overview(root, &[])?;
        assert_eq!(counts["reviews"], 3);
        assert_eq!(latest.as_deref(), Some("card-recent"));
        let first = get("mandate=a&reviews=true&page=1")?;
        // The project overview shows the full review count, even when
        // only one result fits on the first page.
        assert_eq!(counts["mandates"][0]["id"], "a");
        assert_eq!(counts["mandates"][0]["reviews"], first["count"]);
        assert_eq!(first["count"], 2);
        assert_eq!(first["pages"], 2);
        assert!(txt(&first["html"]).contains("#/reports/card-recent"));
        let second = get("reviews=true&mandate=a&page=2")?;
        assert!(txt(&second["html"]).contains("#/reports/card-old"));
        assert_eq!(get("reviews=true&mandate=b")?["count"], 0);
        assert_eq!(get("reviews=true&mandate=unassigned")?["count"], 1);
        assert!(txt(&get("mandate=a&reviews=false")?["html"]).contains("#/reports/card-reject"));
        fs::remove_file(root.join("cards/card-old.json"))?;
        put("card-recent", Some("a"), "EXPIRED", 2024, 42)?;
        let (counts, latest) = overview(root, &[])?;
        assert_eq!(counts["reviews"], 1);
        assert_eq!(latest.as_deref(), Some("card-legacy"));
        assert_eq!(get("mandate=a&reviews=true")?["count"], 0);
        Ok(())
    }
}
