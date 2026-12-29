//! Opt-in Telegram delivery. Evaluate only public scan bars, using the exact
//! dashboard rules. Keep authorization, dispatch and receipts on the host.
use super::*;
use crate::{
    control,
    mandates::{self, Mandate},
    now, state,
};
pub(crate) fn notify(
    m: &Mandate,
    before: &Value,
    scan: &Value,
    reviewed: Option<&Value>,
    row: &mut Value,
    epoch: i64,
) -> Result<()> {
    let n = notifications(&crate::profile()?["notifications"])?;
    if !crate::market_insights::telegram_enabled(&n)
        || n["channel"] != "telegram"
        || n["delivery"] != "instant"
        || n["mode"] == "local"
    {
        return Ok(());
    }
    let result = match reviewed {
        Some(result) => result,
        None => &crate::attention::run(&json!({"before":before,"scan":scan}))?,
    };
    let stats = &mut row["market_insights"];
    stats["groups"] = result["total"].clone();
    stats["sent"] = json!(0);
    let clock = now();
    let age = n["max_age_seconds"].as_i64().unwrap_or_default().min(1200);
    let items: Vec<_> = rows(&result["items"])
        .iter()
        .filter(|v| {
            v["t"]
                .as_i64()
                .is_some_and(|t| (0..age).contains(&(clock - t * 300)))
        })
        .collect();
    stats["new"] = json!(items.len());
    if items.is_empty() {
        return Ok(());
    }
    let title = telegram::title(m, &n);
    let mut message = format!("{title}\nYahoo Finance · Quotes may lag");
    let mut deadline = clock + age;
    let mut keys = vec![];
    for item in &items {
        let line = item["line"].as_str().context("Missing alert details")?;
        if message.len() + line.len() > 3200 {
            break;
        }
        message.push_str("\n\n");
        message.push_str(line);
        keys.push(strval(&item["key"]));
        deadline = deadline.min(item["t"].as_i64().unwrap() * 300 + age);
    }
    ensure!(!keys.is_empty(), "Empty alert batch");
    if items.len() > keys.len() {
        message.push_str(&format!(
            "\n\n{} more on the dashboard.",
            items.len() - keys.len()
        ));
    }
    if n["scheduled_only"] == true {
        message = telegram::reminder(&title);
    }
    if crate::stopping()
        || !control::enabled()?
        || epoch != control::epoch()
        || mandates::current(&m.id, &m.revision())?.is_none()
        || notifications(&crate::profile()?["notifications"])? != n
    {
        stats["delivery"] = json!(["cancelled"]);
        return Ok(());
    }
    keys.sort_unstable();
    let topic = format!("market-insights/{}", crate::digest(keys.join("/")));
    let status = if telegram::authorized(&n) {
        alerts::dispatch(
            &state().join("alerts.sqlite3"),
            &n,
            &topic,
            clock,
            false,
            Some(deadline),
            || alerts::send_before(&n, &message, Some(deadline)),
        )?
    } else {
        "unauthorized"
    };
    stats["delivery"] = json!([status]);
    stats["sent"] = json!(usize::from(status == "sent"));
    if !matches!(status, "sent" | "duplicate" | "cooldown" | "stale-quote") {
        row["status"] = json!("Alert delivery incomplete");
    }
    Ok(())
}
