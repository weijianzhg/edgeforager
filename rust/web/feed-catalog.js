"use strict";

// Both the new-mandate dialog and Settings use the same connector catalogue.
// Edits stay local until the enclosing mandate is explicitly saved.
function feedCatalog({ $, request, preset, changed }) {
  const paths = {
    Markets: "M3 19h18M5 15l5-6 4 3 6-8m-5 0h5v5",
    Predictions: "M12 3a9 9 0 1 0 9 9h-9zM16 2v6h6a9 9 0 0 0-6-6",
    Economy: "M2 9h20L12 3zM5 12v6m5-6v6m5-6v6m5-6v6M2 21h20",
    Crypto: "M12 2l9 5v10l-9 5-9-5V7zM3 7l9 5 9-5m-9 5v10",
    Commodities: "M3 20h18l-3-7H6zM8 10l2-6h4l2 6",
    News: "M6 20h13a2 2 0 0 0 2-2V4H6v14a2 2 0 0 1-4 0V8m8 1h7m-7 4h7m-7 4h4",
    "AI & tech": "M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3",
  };
  const categories = {
    "Prediction markets and research": "Predictions", "Stocks, options and filings": "Markets",
    "Rates, credit and housing": "Economy", "Commodities and China": "Commodities",
    Crypto: "Crypto", "Computing costs": "AI & tech",
  };
  const highlights = ["stocks","fred","prediction-markets","coingecko","edgar","commodities",
    "kalshi","yahoo","openrouter","tech-index","polymarket","releases"];
  const hints = {
    fred: "Economic indicators and time series", coingecko: "Token prices and market caps",
    edgar: "Company reports and filing search", kalshi: "Event contracts and order books",
    yahoo: "Price history and market signals", polymarket: "Events, prices and liquidity",
    openrouter: "Model availability and token prices", web: "Public web search",
  };
  function node(tag, text, className) {
    const el = document.createElement(tag);
    if (text) el.textContent = text;
    if (className) el.className = className;
    return el;
  }
  function button(text, click, css) {
    const b = node("button", text, css);
    b.type = "button";
    b.onclick = click;
    return b;
  }
  function icon(group) {
    const ns = "http://www.w3.org/2000/svg";
    const el = document.createElementNS(ns, "svg"), path = document.createElementNS(ns, "path");
    el.setAttribute("viewBox","0 0 24 24");
    el.setAttribute("aria-hidden","true");
    path.setAttribute("d", paths[group]);
    el.append(path);
    return el;
  }
  const human = id => id.replace(/_/g, " ").replace(/^./, c => c.toUpperCase())
    .replace(/\b(fred|usd|cik|id|ids|btc|gpu|cftc|cboe|nyfed|finra)\b/gi, s => s.toUpperCase().replace("IDS","IDs"));
  const native = [...$("native-feeds").querySelectorAll(".feed")].map(feed => {
    const label = feed.querySelector(".check"), box = label.querySelector("input");
    const id = box.value === "on" ? box.name : box.value;
    return {id, feed, box, name: label.childNodes[1].textContent.trim(),
      group: id === "commodities" || id === "reference" ? "Commodities" : feed.parentNode.dataset.category,
      hint: feed.querySelector("small")?.textContent || (box.name === "rss" ? "News feed" : "Public topics")};
  });
  let providers = [], plugins = [], draft = [], limit, issue = "";
  const providerName = id => providers.find(p => p.id === id)?.name || id;
  const describe = p => [human(p.action), ...Object.entries(p.params).map(([k,v]) =>
    human(k) + " = " + (Array.isArray(v) ? v.join(", ") : v))].join(" · ");
  function publicInputs(p) {
    const action = providers.find(item => item.id === p.provider)?.actions.find(a => a.id === p.action);
    const params = action?.params.filter(spec => !(spec.name in p.params)) || [];
    const defaults = params.map(spec => defaultValue(action,spec.name)).filter(Boolean);
    return describe(p) + (defaults.length ? " · Defaults " + defaults.join(", ") : "");
  }
  const dialog = $("feed-dialog"), fields = $("feed-fields"), editor = $("feed-editor");
  const add = $("feed-add"), remove = $("feed-remove"), error = $("feed-error");
  let refreshEditor;
  $("feed-close").onclick = () => dialog.close();
  function edit(title, existing, save, drop) {
    refreshEditor = undefined;
    fields.replaceChildren();
    $("feed-title").textContent = title;
    error.textContent = "";
    add.disabled = false;
    add.textContent = existing ? "Apply changes" : "Add feed";
    remove.hidden = !existing;
    remove.onclick = () => { dialog.close(); drop(); };
    editor.oninput = () => { if (!add.disabled) error.textContent = ""; };
    editor.onsubmit = e => {
      e.preventDefault();
      if (!add.disabled && save()) dialog.close();
    };
  }
  function standard() {
    if (!preset.checked) return true;
    if (!confirm("Switch from standalone price alerts to standard feeds? This takes effect when you save.")) return false;
    preset.checked = false;
    return true;
  }
  function editNative(item) {
    const {feed,box,name} = item;
    const current = box.checked && !box.disabled;
    const fragment = feed.cloneNode(true);
    const inputs = [...fragment.querySelectorAll("input")];
    for (const el of fragment.querySelectorAll("[id]")) el.removeAttribute("id");
    for (const el of inputs) el.disabled = false;
    fragment.querySelector(".check").hidden = true;
    for (const el of fragment.querySelectorAll("[hidden]:not(.check)")) el.hidden = false;
    edit(name, current, () => {
      if (box === preset) {
        if (!current && !confirm("Use price alerts only? Saving will replace the other feeds and manual event IDs.")) return false;
      } else if (!standard()) return false;
      const originals = [...feed.querySelectorAll("input")];
      inputs.forEach((el, i) => {
        if (el.type === "checkbox" || el.type === "radio") originals[i].checked = el.checked;
        else originals[i].value = el.value;
      });
      box.checked = true;
      changed();
      return true;
    }, () => { box.checked = false; changed(); });
    const blocked = box.disabled && !preset.checked;
    if (blocked) add.disabled = true;
    fields.append(node("p", item.hint), fragment);
    if (inputs.length === 1 && !blocked && !current && box !== preset) {
      editor.requestSubmit();
      return;
    }
    dialog.showModal();
  }
  function defaultValue(action, name) {
    const match = action.signature.match(new RegExp("\\b" + name + "=(\\([^)]*\\)|[^,)]+)"));
    const value = match?.[1].replace(/[()']/g,"");
    return value && value !== "None" ? value : "";
  }
  function editAction(provider, creating, existing) {
    const list = creating ? draft : plugins;
    const done = creating ? drawNew : changed;
    let action, params;
    edit(provider.name, existing, () => {
      const values = {};
      for (const {name, kind, choices} of action.params) {
        const el = params.querySelector('[name="' + name + '"]'), v = el.value.trim();
        if (v && choices && !choices.includes(v)) {
          error.textContent = human(name) + " must be one of " + choices.join(", ") + ".";
          el.focus();
          return false;
        }
        if (kind === "boolean") {
          if (el.checked) values[name] = true;
        } else if (v) values[name] = kind === "integer" ? Number(v) :
          kind === "list" ? v.split(",").map(x => x.trim()).filter(Boolean) : v;
      }
      const result = {provider: provider.id, action: action.id, params: values};
      if (list.some(p => p !== existing && p.provider === result.provider && p.action === result.action &&
          action.params.every(({name}) => JSON.stringify(p.params[name]) === JSON.stringify(values[name])))) {
        error.textContent = "This action is already selected with these inputs.";
        return false;
      }
      if (!existing && list.length >= limit) {
        error.textContent = "Choose up to " + limit + " actions per project.";
        return false;
      }
      if (!creating && !standard()) return false;
      if (existing) list[list.indexOf(existing)] = result;
      else list.push(result);
      done();
      return true;
    }, () => { list.splice(list.indexOf(existing), 1); done(); });
    const actions = node("div", "", "action-options");
    params = node("div");
    const note = node("p");
    const saved = list.filter(p => p.provider === provider.id);
    if (saved.length) {
      fields.append(node("p","Selected actions"));
      const links = node("div","","action-options");
      for (const p of saved) {
        const b = button(describe(p), () => {
          if (p !== existing) editAction(provider, creating, p);
        });
        b.setAttribute("aria-pressed",String(p === existing));
        links.append(b);
      }
      if (existing) links.append(button("+ Add another", () => editAction(provider,creating)));
      fields.append(links);
    }
    fields.append(node("p",existing ? "Edit this action or remove it from the project." :
      "Choose an action to run each scan."), actions, params, note);
    refreshEditor = () => {
      const latest = providers.find(p => p.id === provider.id)?.actions.find(a => a.id === action.id);
      if (!latest) {
        add.disabled = true;
        error.textContent = "This action is no longer available.";
        return;
      }
      action = latest;
      if (add.disabled || action.missing.length) error.textContent = "";
      add.disabled = !!action.missing.length;
      if (add.disabled) {
        const link = node("a","Manage access ↗","report-link");
        link.href = "/providers"; link.target = "_blank"; link.rel = "noopener";
        error.append("Enable " + action.missing.map(providerName).join(", ") + " to use this action. ",link);
      }
    };
    function select(a) {
      if (a.id === action?.id) return;
      action = a;
      error.textContent = "";
      for (const b of actions.children) b.setAttribute("aria-pressed",String(b.value === a.id));
      params.replaceChildren();
      for (const spec of a.params) {
        const label = node("label", human(spec.name) + (spec.required ? " *" : ""));
        const el = node("input");
        el.name = spec.name;
        el.type = {boolean:"checkbox",integer:"number"}[spec.kind] || "text";
        el.required = spec.required;
        el.autocomplete = "off";
        const value = existing?.action === a.id ? existing.params[spec.name] : undefined;
        if (spec.kind === "boolean") { el.checked = !!value; label.className = "check"; }
        else {
          el.value = Array.isArray(value) ? value.join(", ") : value ?? "";
          const hint = defaultValue(a, spec.name);
          el.placeholder = hint ? "Default · " + hint : spec.required ? "Required" : "Optional";
          if (spec.kind === "list") label.append(node("small"," · Separate with commas"));
          if (spec.range) [el.min,el.max] = spec.range;
        }
        label.append(el);
        params.append(label);
      }
      note.textContent = a.params.length ? "Use public inputs only. Blank optional fields use the provider defaults." : "No inputs required.";
      const deps = a.requires.filter(id => id !== provider.id);
      if (deps.length) note.textContent += " Also uses " + deps.map(providerName).join(", ") + ".";
      refreshEditor();
    }
    for (const a of provider.actions) {
      const b = button(human(a.id), () => select(a));
      b.value = a.id;
      actions.append(b);
    }
    select(provider.actions.find(a => a.id === existing?.action) || provider.actions[0]);
    if (!dialog.open) dialog.showModal();
  }
  function picked(container, list, creating) {
    container.replaceChildren();
    function row(item, description, click) {
      const b = button("", click, "chosen");
      b.append(icon(item.group),node("span", item.name),node("small",description));
      container.append(b);
    }
    if (!creating) for (const item of native) {
      if (item.box.checked && !item.box.disabled) row(item, item.hint, () => editNative(item));
    }
    for (const p of list) {
      const provider = providers.find(item => item.id === p.provider);
      if (provider) row(provider, describe(p), () => editAction(provider, creating, p));
      else container.append(button("Remove " + p.provider + " · " + describe(p), () => {
        list.splice(list.indexOf(p),1);
        if (creating) drawNew(); else changed();
      }));
    }
    return container.childElementCount;
  }
  function gallery(host, creating) {
    const search = node("input"), bar = node("div","","catalog-bar"), filters = node("div","","catalog-tabs"),
      chips = node("div","","catalog-categories"), cards = node("div","","catalog-grid"), info = node("small","","catalog-info");
    let mode = creating ? "MCP" : "All", category = "All topics", max = 12;
    search.type = "search";
    search.placeholder = "Search feeds and actions";
    search.setAttribute("aria-label",search.placeholder);
    search.onkeydown = e => { if (e.key === "Enter") e.preventDefault(); };
    search.oninput = () => { max = 12; draw(); };
    const more = button("Show more", () => { max += 12; draw(); }, "show-more");
    for (const key of creating ? ["MCP","Selected"] : ["All","MCP","Selected"]) {
      const b = button(key, () => { mode = key; reset(); });
      b.value = key;
      filters.append(b);
    }
    for (const key of ["All topics",...Object.keys(paths)]) {
      const b = button(key, () => { category = key; max = 12; draw(); });
      b.value = key;
      chips.append(b);
    }
    bar.append(filters,search);
    host.append(bar,chips,info,cards,more);
    function reset() {
      category = "All topics"; search.value = ""; max = 12; draw();
    }
    function draw() {
      const list = creating ? draft : preset.checked ? [] : plugins;
      const count = picked(creating ? $("new-actions") : $("chosen-feeds"),list,creating);
      if (!creating) {
        $("selected-count").textContent = count;
        if (!count) $("chosen-feeds").append(node("small","Select a feed to get started."));
      }
      for (const b of filters.children) {
        b.setAttribute("aria-pressed", String(mode === b.value));
        b.textContent = {All:"All feeds", MCP:"Data providers", Selected:"Selected (" + count + ")"}[b.value];
      }
      for (const b of chips.children) b.setAttribute("aria-pressed", String(category === b.value));
      const items = (creating || mode === "MCP" ? [] : native).concat(providers);
      const rank = item => highlights.includes(item.id) ? highlights.indexOf(item.id) : highlights.length;
      const term = search.value.trim().toLowerCase();
      const prev = cards.contains(document.activeElement) ? document.activeElement.value : null;
      cards.replaceChildren();
      let total = 0;
      for (const item of items.sort((a,b) => rank(a)-rank(b))) {
        const mcp = !!item.actions;
        const selected = mcp ? list.filter(p => p.provider === item.id) : [];
        const active = mcp ? selected.length : Number(item.box.checked && !item.box.disabled);
        if ((mode === "Selected" && !active) || (category !== "All topics" && category !== item.group)) continue;
        const detail = mcp ? item.actions.map(a => human(a.id) + " " + a.id + a.signature)
          .concat(selected.map(describe)).join(" ") :
          [...item.feed.querySelectorAll("input")].map(el => el.value).join(" ");
        if (![item.name,item.id,item.group,item.hint,detail].join(" ").toLowerCase().includes(term)) continue;
        if (++total > max) continue;
        const b = button("", () => mcp ? editAction(item,creating,selected[0]) :
          editNative(item),"catalog-card");
        b.value = item.id;
        b.setAttribute("aria-pressed",String(!!active));
        b.dataset.group = item.group;
        b.dataset.active = String(!!active);
        const line = node("span","","card-top");
        line.append(icon(item.group));
        if (mcp) line.append(node("small",item.enabled ? "Provider" : "Access off","source-tag"));
        line.append(node("span",active ? "✓" : "+","card-add"));
        b.append(line,node("strong",item.name),node("small",item.hint));
        cards.append(b);
        if (prev === item.id) b.focus({preventScroll:true});
      }
      more.hidden = total <= max;
      more.textContent = "Show more · " + (total - max) + " remaining";
      info.textContent = issue || (total ? (mode === "MCP" ? "Choose a provider, then select what to check on each scan." : "") :
        "No matching feeds. Try another search or category.");
      info.hidden = !info.textContent;
    }
    return {draw, reset() { mode = creating ? "MCP" : "All"; reset(); }};
  }
  const main = gallery($("gallery"),false), chooser = gallery($("choose-gallery"),true);
  function drawNew() {
    chooser.draw();
    const suggest = $("mandate-create").elements.suggest;
    suggest.disabled = draft.length > 0;
    suggest.closest("label").hidden = suggest.disabled;
    if (draft.length) $("copy-source").textContent = "Starts paused with these providers only. Add markets or adjust the schedule before enabling.";
    else $("copy-source").textContent = copyNote;
  }
  let copyNote;
  $("choose-providers").onclick = () => { chooser.reset(); $("choose-dialog").showModal(); };
  $("choose-done").onclick = () => $("choose-dialog").close();
  let refreshVersion = 0;
  async function refresh() {
    const version = ++refreshVersion;
    try {
      const data = await request("/api/feed-catalog");
      if (version !== refreshVersion) return;
      limit = data.limit;
      providers = data.providers.map(p => ({...p, group: p.id === "web" ? "News" : categories[p.category],
        hint: hints[p.id] || p.actions.slice(0,2).map(a => human(a.id)).join(" · ")}));
      issue = "";
      if (dialog.open) refreshEditor?.();
    } catch (e) {
      if (version !== refreshVersion) return;
      issue = "Data providers unavailable. " + e.message;
    }
    main.draw();
    chooser.draw();
  }
  refresh();
  window.addEventListener("focus", refresh);
  return { render:main.draw, actions:() => plugins, newActions:() => draft, providerName, publicInputs,
    load(saved) { plugins = structuredClone(saved); main.reset(); },
    resetNew() { draft = []; copyNote = $("copy-source").textContent; drawNew(); } };
}
