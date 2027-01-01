//! Inspect checks recorded by the watcher. Index files can be newer than the
//! log after interruption. A run with an older revision isn't current health.
use super::*;
use crate::{activity, analyst, control, digest, home, mandates, plan::Settings, profile};
use std::{
    io::{BufRead, BufReader, Read},
    os::unix::fs::OpenOptionsExt,
};

fn run_summary(r: &V) -> V {
    let mut row = project(
        r,
        &[
            "time",
            "mandate_id",
            "revision",
            "snapshot_id",
            "captured",
            "card_id",
            "status",
            "verdict",
            "feed_errors",
            "last_success",
            "failures",
            "stale",
            "missing",
        ],
    );
    if r["event_moves"].is_object() {
        let e = &r["event_moves"];
        let mut stats = project(
            e,
            &[
                "polymarket",
                "kalshi",
                "compared",
                "price_moves",
                "triggered",
                "sent",
                "delivery",
                "partial_prices",
                "thin",
                "depth_unavailable",
                "unverified_trades",
            ],
        );
        stats["news_missing"] = e["news_coverage"]["missing"].clone();
        stats["trade_gaps"] = project(
            &e["trade_gaps"],
            &["missing_history", "stale", "price_mismatch"],
        );
        row["event_moves"] = stats;
    }
    if r["provider_check"].is_object() {
        row["provider_check"] = project(&r["provider_check"], &["received", "requested"]);
    }
    row
}

fn recent(
    root: &Path,
    mandate: Option<&str>,
    snapshot: Option<&str>,
    limit: usize,
) -> Result<(Vec<V>, usize)> {
    let audit = root.join("audit");
    if !audit.try_exists()? {
        return Ok((vec![], 0));
    }
    ensure!(
        audit.symlink_metadata()?.is_dir(),
        "Expected a local audit directory."
    );
    let mut rows = std::collections::BTreeMap::new();
    let mut skipped = 0;
    let mut accept = |r: V| {
        let Some((time, id)) = stamp(&r["time"]).zip(r["mandate_id"].as_str()) else {
            return false;
        };
        if mandate.is_some_and(|m| id != m) || snapshot.is_some_and(|s| r["snapshot_id"] != s) {
            return true;
        }
        rows.insert((Reverse(time), id.to_owned()), run_summary(&r));
        if rows.len() > limit {
            rows.pop_last();
        }
        true
    };
    let log = audit.join("mandate_runs.jsonl");
    if log.try_exists()? {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(log)?;
        ensure!(file.metadata()?.is_file(), "Expected a regular watch log.");
        let mut reader = BufReader::new(file);
        let mut line = vec![];
        loop {
            line.clear();
            const MAX: u64 = 4 * 1024 * 1024;
            match reader.by_ref().take(MAX).read_until(b'\n', &mut line)? {
                0 => break,
                n if n as u64 == MAX && !line.ends_with(b"\n") => {
                    reader.skip_until(b'\n')?;
                    skipped += 1;
                }
                _ => {
                    if !serde_json::from_slice(&line).is_ok_and(&mut accept) {
                        skipped += 1;
                    }
                }
            }
        }
    }
    let runs = audit.join("runs");
    if runs.try_exists()? && runs.symlink_metadata()?.is_dir() {
        for entry in fs::read_dir(&runs)? {
            let file = entry?.file_name();
            let Some(name) = file.to_str().filter(|n| n.ends_with(".json")) else {
                continue;
            };
            if !reports::document(&runs, name).is_some_and(|(r, _)| {
                r["mandate_id"]
                    .as_str()
                    .is_some_and(|id| name == format!("{}.json", digest(id)))
                    && accept(r)
            }) {
                skipped += 1;
            }
        }
    }
    Ok((rows.into_values().collect(), skipped))
}

pub(super) fn history(root: &Path, mandate: Option<&str>, limit: usize) -> Result<V> {
    let (runs, skipped) = recent(root, mandate, None, limit)?;
    Ok(json!({"scans":runs,"skipped_checks":skipped}))
}

fn linked_card(root: &Path, row: &V) -> Option<V> {
    let card = one(root, row["card_id"].as_str()?).ok()?;
    (card["snapshot_id"].is_string()
        && card["snapshot_id"] == row["snapshot_id"]
        && card["mandate_id"] == row["mandate_id"]
        && card["mandate_revision"] == row["revision"])
        .then_some(card)
}

fn batch_outcome(e: &V) -> &'static str {
    let Some(receipts) = e["delivery"].as_array().filter(|r| !r.is_empty()) else {
        return "Qualifying moves recorded. No delivery receipt is available.";
    };
    let sent = receipts.iter().filter(|r| **r == "sent").count() as u64;
    if e["sent"].as_u64() != Some(sent) {
        return "Conflicting delivery counts. Check the destination before resending.";
    }
    if receipts.iter().any(|r| r != &receipts[0]) {
        return "The batches have different delivery results. A receipt covers a message, not a specific contract.";
    }
    match receipts[0].as_str() {
        Some("sent") => {
            "The delivery service confirmed the recorded messages. Each may include several moves."
        }
        Some("local") => "Qualifying moves stayed local because external alerts were off.",
        Some("digest-queued") => "Queued for a digest. Delivery is not confirmed.",
        Some("failed") => "The delivery service reported a failure.",
        Some("duplicate" | "stale-quote" | "unauthorized" | "cancelled" | "invalid-config") => {
            "The recorded checks withheld delivery. See the batch receipts."
        }
        _ => "Delivery is unknown. Check the destination before resending.",
    }
}

fn explain_check(root: &Path, mut row: V) -> Result<V> {
    let e = &row["event_moves"];
    let explanation = if row["card_id"].is_string() {
        if let Some(card) = linked_card(root, &row) {
            row["decision"] = detail(root, card)?;
            "See the saved decision and its delivery record."
        } else {
            "Matching decision unavailable. Delivery is unknown."
        }
    } else if e.is_object() {
        match (
            e["compared"].as_u64(),
            e["price_moves"].as_u64(),
            e["triggered"].as_u64(),
        ) {
            (_, _, Some(n)) if n > 0 => batch_outcome(e),
            (Some(0), _, Some(0)) => {
                "No comparable observations. Check for a new baseline or missing prices."
            }
            (_, Some(0), Some(0)) => "No compared move cleared the price and movement thresholds.",
            (_, Some(_), Some(0)) => {
                "No move cleared all checks. See liquidity, depth and trade verification counts."
            }
            _ => "Incomplete counts. The alert outcome is unknown.",
        }
    } else if row["provider_check"].is_object() {
        "Provider-only checks save readings without analyst alerts."
    } else {
        "No linked decision. Check the scan status. Delivery is unknown."
    };
    row["explanation"] = json!(explanation);
    Ok(row)
}

pub(super) fn explain(root: &Path, snapshot: Option<&str>) -> Result<V> {
    let (mut runs, skipped) = recent(root, None, snapshot, 1)?;
    let run = runs.pop().context(
        "No matching saved watch check. Try edgeforager history or edgeforager history --scans.",
    )?;
    let mut row = explain_check(root, run)?;
    row["skipped_checks"] = json!(skipped);
    Ok(row)
}

pub(super) fn status(root: &Path) -> Result<V> {
    let research = control::status()?;
    let active = activity::snapshot(&root.join("activity"))?;
    let mut out = json!({"research":research,"activity":{"collectors":active.collectors,"analyses":active.scans,"study":active.study},
        "mandates":[],"enabled":0});
    let (reviews, latest) = crate::dashboard::review_overview(root, &[])?;
    out["saved_reviews"] = reviews["reviews"].clone();
    out["latest_review_card"] = json!(latest);
    let p = if home().join("profile.json").try_exists()? {
        profile()
            .map_err(|_| anyhow::anyhow!("Cannot read the profile. Run edgeforager doctor."))?
    } else {
        V::Null
    };
    let model = crate::team::Role::Research.model(&p).ok();
    let resources = analyst::model_resources(model)?;
    out["resources"] = project(
        &resources,
        &[
            "memory_total_bytes",
            "memory_available_bytes",
            "thermal_temperature_c",
            "gpu_temperature_c",
        ],
    );
    if p.is_null() {
        return Ok(out);
    }
    let roster = Settings::load()
        .and_then(|s| mandates::entries(&p, s))
        .map_err(|_| anyhow::anyhow!("Cannot read the saved mandates. Run edgeforager doctor."))?;
    let enabled = roster.iter().filter(|m| m.enabled).count();
    out["enabled"] = json!(enabled);
    out["notifications"] = project(&p["notifications"], &["mode", "delivery"]);
    let backend = analyst::models()
        .ok()
        .and_then(|catalog| catalog.get(model?).cloned());
    let availability = match backend.as_ref() {
        _ if enabled == 0 || mandates::is_prices_only(&roster) => "not required",
        Some(spec) if spec["installed"] == true => "local files present",
        Some(spec)
            if matches!(
                spec["backend"].as_str(),
                Some("external-openai" | "bedrock")
            ) =>
        {
            "endpoint not probed"
        }
        Some(_) => "local files missing",
        None => "unavailable",
    };
    out["model"] = json!({"availability":availability,"backend":backend.as_ref().and_then(|s|s["backend"].as_str())});
    let mut rows = vec![];
    for m in roster {
        let revision = m.revision();
        let mut row = json!({"id":m.id,"name":m.name,"enabled":m.enabled,"interval_seconds":m.settings.interval,
            "provider_access":crate::sources::scheduled::check_access(&m.settings.plugins).is_ok()});
        if let Some(c) = &m.settings.calendar {
            row["calendar"] = json!(c);
            row["interval_seconds"] = V::Null;
            if m.enabled
                && research["mode"] == "enabled"
                && (research["watching"] == true || research["scheduled"] == true)
                && let Some(t) = c.next(chrono::Local::now())
            {
                row["next_estimate_utc"] = json!(t.to_utc().to_rfc3339());
                row["estimate_elapsed"] = json!(false);
            }
        }
        let filename = format!("{}.json", digest(&m.id));
        if let Some((run, _)) = reports::document(&root.join("audit/runs"), &filename)
            && run["mandate_id"] == m.id
            && run["revision"] == revision
            && stamp(&run["time"]).is_some()
        {
            row["latest"] = run_summary(&run);
            if let Some(card) = linked_card(root, &run) {
                row["latest"]["delivery"] = receipt(root, &text(&card["card_id"]));
            }
            if m.enabled
                && m.settings.calendar.is_none()
                && research["mode"] == "enabled"
                && research["hours"]["open"] == true
                && (research["watching"] == true || research["scheduled"] == true)
                && let Some(t) = stamp(&run["captured"])
                && let Some(estimate) =
                    t.checked_add_signed(chrono::Duration::seconds(m.settings.interval as i64))
            {
                row["next_estimate_utc"] = json!(estimate.to_rfc3339());
                row["estimate_elapsed"] = json!(estimate < chrono::Utc::now());
            }
        }
        rows.push(row);
    }
    out["mandates"] = json!(rows);
    Ok(out)
}

fn scan_line(row: &V) {
    println!(
        "{}  {}  {}  {}",
        text(&row["time"]),
        text(&row["mandate_id"]),
        text(&row["status"]),
        text(&row["snapshot_id"])
    );
    let e = &row["event_moves"];
    if e.is_object() {
        println!(
            "  Compared {} · price moves {} · qualified {} · messages sent {} · receipts {}",
            text(&e["compared"]),
            text(&e["price_moves"]),
            text(&e["triggered"]),
            text(&e["sent"]),
            text(&e["delivery"])
        );
        println!(
            "  Thin books {} · depth unavailable {} · unverified trades {} · missing news topics {}",
            text(&e["thin"]),
            text(&e["depth_unavailable"]),
            text(&e["unverified_trades"]),
            text(&e["news_missing"])
        );
    }
    if row["provider_check"].is_object() {
        println!(
            "  Provider readings {} of {}",
            text(&row["provider_check"]["received"]),
            text(&row["provider_check"]["requested"])
        );
    }
    if row["feed_errors"].is_number() {
        println!("  Feed errors {}", row["feed_errors"]);
    }
    for key in ["stale", "missing"] {
        if !row[key].is_null() {
            println!("  {key}  {}", text(&row[key]));
        }
    }
    if row["card_id"].is_string() {
        println!("  Decision {}", text(&row["card_id"]));
    }
}

pub(super) fn display(data: &V) {
    if let Some(rows) = data["mandates"].as_array() {
        let r = &data["research"];
        if r["configured"] != true {
            println!("No profile. Run edgeforager setup to configure a watch.");
        } else {
            let state = if r["mode"] != "enabled" {
                text(&r["mode"])
            } else if r["hours"]["open"] != true {
                "outside working hours".into()
            } else if r["watching"] == true || r["workers"] == true {
                "running".into()
            } else if r["scheduled"] == true {
                "scheduled".into()
            } else {
                "idle".into()
            };
            println!(
                "Research {state} · {} · {}",
                if r["watching"] == true {
                    "watcher running"
                } else {
                    "watcher off"
                },
                if r["scheduled"] == true {
                    "timer active"
                } else {
                    "no active timer"
                }
            );
            println!(
                "{} of {} enabled · {} saved reviews · model {} · alerts {}",
                data["enabled"],
                rows.len(),
                data["saved_reviews"],
                text(&data["model"]["availability"]),
                text(&data["notifications"]["mode"])
            );
        }
        let active = &data["activity"];
        println!(
            "{} collectors · {} analyses · {}",
            active["collectors"],
            active["analyses"],
            if active["study"] == true {
                "study running"
            } else {
                "no active study"
            }
        );
        if let Some(memory) = data["resources"]["memory_available_bytes"].as_u64() {
            println!(
                "{:.1} GiB of memory available",
                memory as f64 / (1u64 << 30) as f64
            );
        }
        for m in rows {
            println!(
                "\n{} · {} · {}s",
                text(&m["name"]),
                if m["enabled"] == true {
                    "enabled"
                } else {
                    "paused"
                },
                m["interval_seconds"]
            );
            if m["provider_access"] == false {
                println!("  Check provider access and inputs.");
            }
            let latest = &m["latest"];
            if latest.is_object() {
                scan_line(latest);
                println!("  Last success {}", text(&latest["last_success"]));
                if latest["delivery"].is_object() {
                    println!(
                        "  Alert {} ({})",
                        text(&latest["delivery"]["state"]),
                        text(&latest["delivery"]["reason"])
                    );
                }
                if m["next_estimate_utc"].is_string() {
                    let label = if m["estimate_elapsed"] == true {
                        "Estimated check time passed"
                    } else {
                        "Estimated next check"
                    };
                    println!("  {label} {}", text(&m["next_estimate_utc"]));
                }
            } else {
                println!(
                    "  {} · No recorded check for this revision.",
                    text(&m["id"])
                );
            }
        }
    } else if let Some(rows) = data["scans"].as_array() {
        if rows.is_empty() {
            println!("No matching watch checks.");
        }
        for r in rows {
            scan_line(r);
        }
    } else {
        scan_line(data);
        println!("{}", text(&data["explanation"]));
        if data["decision"].is_object() {
            super::display(&data["decision"]);
        }
    }
    if data["skipped_checks"].as_u64().unwrap_or(0) > 0 {
        println!(
            "Unreadable watch records skipped  {}",
            data["skipped_checks"]
        );
    }
}
