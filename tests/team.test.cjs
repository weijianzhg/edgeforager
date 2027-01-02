const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const file = require.resolve("../rust/web/team.js");

function panel(preset = {}) {
  const fields = new Map(), writes = [];
  const saved = {
    configured: true, default: "small", revision: "first",
    roles: {chat:null, planner:null, research:null, verifier:null},
    models: [
      {id:"small", name:"Small", backend:"llama-server", installed:true},
      {id:"large", name:"Large", backend:"llama-server", installed:true},
      {id:"absent", name:"Not installed", backend:"llama-server", installed:false},
      {id:"cloud", name:"Cloud", backend:"bedrock", installed:true},
      {id:"endpoint", name:"Custom", backend:"external-openai", installed:true},
    ],
    ...preset,
  };
  const $ = id => {
    if (!fields.has(id)) fields.set(id, {
      options: [], add(option) { this.options.push(option); },
      replaceChildren() { this.options = []; }, classList: {toggle() {}},
    });
    return fields.get(id);
  };
  const scope = {
    $, Option: class { constructor(text, value) { this.text = text; this.value = value; } },
    document: {body:{dataset:{cli:"edgeforager"}}},
    request: async (url, body) => {
      assert.equal(url, "/api/team");
      if (!body) return saved;
      writes.push(JSON.parse(JSON.stringify(body)));
      return {...saved, ...body, revision:"next"};
    },
    showActivity() {}, update() {},
  };
  vm.runInNewContext(fs.readFileSync(file, "utf8"), scope, {filename:file});
  const ui = scope.teamPanel();
  const change = (key, value) => {
    $("team-" + key).value = value;
    $("team-form").onchange();
  };
  const submit = () => $("team-form").onsubmit({preventDefault() {}});
  return { $, writes, ui, change, submit, scope };
}

test("an explicit assignment stays pinned when the team default changes", async () => {
  const { $, writes, ui, change, submit } = panel();
  await ui.load();
  assert.deepEqual($("team-default").options.map(o => o.value), ["small", "large"]);
  assert.equal($("team-save").disabled, true);
  change("verifier", "small");
  change("default", "large");
  await ui.load();
  assert.equal($("team-default").value, "large");
  assert.equal(writes.length, 0);
  await submit();
  assert.deepEqual(writes, [{default:"large", revision:"first",
    roles:{chat:null, planner:null, research:null, verifier:"small"}}]);
  assert.equal(ui.changed(), false);
  $("team-inherit").onclick();
  assert.equal($("team-verifier").value, "");
  $("team-discard").onclick();
  assert.equal($("team-verifier").value, "small");
  $("team-inherit").onclick();
  await submit();
  assert.equal(writes[1].revision, "next");
  assert.equal(writes[1].roles.verifier, null);
});

test("hosted defaults stay visible but cannot acquire local overrides until switched", async () => {
  const { $, ui, change } = panel({default:"cloud"});
  await ui.load();
  assert.equal($("team-default").value, "cloud");
  assert.equal($("team-chat").disabled, true);
  assert.match($("team-route").textContent, /AWS/);
  change("default", "small");
  assert.equal($("team-chat").disabled, false);
  assert.deepEqual($("team-chat").options.map(o => o.value), ["", "small", "large"]);
});

test("stale revision errors preserve the user's draft and allow a reload", async () => {
  const { $, ui, change, submit, scope } = panel();
  await ui.load();
  change("planner", "large");
  scope.request = async () => { throw Error("Team models changed."); };
  await submit();
  assert.equal($("team-retry").hidden, false);
  assert.equal($("team-status").textContent, "Team models changed.");
  assert.equal(ui.changed(), true);
  assert.equal($("team-planner").value, "large");
});
