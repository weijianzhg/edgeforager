"use strict";

// Keep inherited roles null even when their effective model matches a
// separately selected one. Only explicit choices stay pinned across changes.
function teamPanel() {
  const form = $("team-form"), main = $("team-default"), status = $("team-status");
  const save = $("team-save"), discard = $("team-discard"), reset = $("team-inherit");
  const keys = ["chat", "planner", "research", "verifier"];
  const field = key => $("team-" + key);
  let saved, locals, busy = false;

  function notice(text, error = false) {
    status.textContent = text;
    status.classList.toggle("error", error);
    $("team-retry").hidden = !error;
  }
  function changed() {
    return saved && (main.value !== (saved.default || "") ||
      keys.some(key => field(key).value !== (saved.roles[key] || "")));
  }
  function refresh() {
    const model = saved.models.find(m => m.id === main.value);
    const local = locals.some(m => m.id === main.value);
    const pinned = keys.some(key => field(key).value);
    const valid = keys.every(key => !field(key).value || locals.some(m => m.id === field(key).value));
    const dirty = changed();
    main.disabled = busy || main.options.length <= 1;
    for (const key of keys) field(key).disabled = busy || !local;
    reset.hidden = !pinned;
    reset.disabled = busy;
    discard.hidden = !dirty;
    discard.disabled = busy;
    save.disabled = busy || !dirty || !local || !valid;
    save.textContent = busy ? "Saving…" : "Save changes";
    $("team-dirty").textContent = dirty ? "Unsaved changes" : "";
    $("team-route").textContent = !main.value ? "Choose an installed local model." :
      !local && pinned ? "Choose a local model or reset the roles to use the default." :
      !local && model?.backend === "bedrock" ? "Amazon Bedrock · AWS charges may apply." :
      !local && model?.backend === "external-openai" ? "Operator-managed endpoint" :
      !local || !valid ? "A selected model is unavailable. Choose an installed model." :
      pinned ? "Local model for roles using the default" : "Local model for all four roles";
  }
  function render(data) {
    saved = data;
    locals = data.models.filter(m => m.backend === "llama-server" && m.installed);
    for (const key of ["default", ...keys]) {
      const select = field(key), shared = key === "default";
      const id = shared ? data.default : data.roles[key];
      select.replaceChildren();
      if (!shared || !id) select.add(new Option(shared ? "Choose a model" : "Team default", ""));
      if (id && !locals.some(m => m.id === id)) {
        // Keep existing routes visible. A missing model must never silently
        // switch a role to the default or launch a new hosted route.
        const model = data.models.find(m => m.id === id);
        select.add(new Option(model?.name || id, id));
      }
      for (const m of locals) select.add(new Option(m.name, m.id));
      select.value = id || "";
    }
    form.hidden = false;
    refresh();
  }
  async function load() {
    if (busy || changed()) return;
    busy = true;
    form.hidden = true;
    notice("Checking models…");
    try {
      const data = await request("/api/team");
      busy = false;
      if (data.configured === false) {
        notice("Create a profile with " + document.body.dataset.cli + " setup to choose team models.");
        return;
      }
      render(data);
      notice(locals.length ? "" : "No installed local models found. Check available models with " +
        document.body.dataset.cli + " models list.");
    } catch (error) {
      busy = false;
      notice(error.message, true);
    }
  }
  form.onchange = () => { notice(""); refresh(); };
  reset.onclick = () => {
    for (const key of keys) field(key).value = "";
    form.onchange();
  };
  discard.onclick = () => { render(saved); notice(""); };
  $("team-retry").onclick = () => {
    if (changed() && !confirm("Discard unsaved team changes and reload?")) return;
    saved = null;
    load();
  };
  form.onsubmit = async e => {
    e.preventDefault();
    if (busy || save.disabled) return;
    const roles = Object.fromEntries(keys.map(key => [key, field(key).value || null]));
    busy = true;
    notice("");
    refresh();
    try {
      const data = await request("/api/team", {default:main.value, roles, revision:saved.revision});
      render(data);
      try {
        showActivity(await update());
        notice("Saved. New requests and runs will use these models.");
      } catch {
        notice("Saved. Reload the dashboard to see the new models.", true);
      }
    } catch (error) {
      notice(error.message, true);
    } finally {
      busy = false;
      refresh();
    }
  };
  return { load, changed };
}
