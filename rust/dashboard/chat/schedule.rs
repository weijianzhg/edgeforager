use super::*;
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
    ensure!(
        data["action"] == "activate",
        "Choose a project before scheduling."
    );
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
        let p = profile()?;
        let id = crate::team::Role::Research.model(&p)?;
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
