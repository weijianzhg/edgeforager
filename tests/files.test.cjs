const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const tick = () => new Promise(resolve => setImmediate(resolve));

function dashboard() {
  const nodes = {}, requests = [], readers = [];
  function element(id) {
    return {
      children: [], append(...elements) { this.children.push(...elements); },
      replaceChildren() { this.children = []; }, replaceWith(other) { nodes[id] = other; },
      cloneNode() { return element(id); }, setAttribute() {}, querySelectorAll() { return []; }
    };
  }
  const $ = id => nodes[id] ??= element(id);
  const context = {
    $, document: {createElement: element}, confirm: () => true,
    FileReader: class { readAsDataURL() { readers.push(this); } },
    request: (path, payload) => new Promise(resolve => requests.push({path, payload, resolve}))
  };
  vm.runInNewContext(fs.readFileSync(require.resolve("../rust/web/files.js"), "utf8"), context);
  return { $, requests, readers, show: id => context.showPrivateFiles({id, name:id, revision:"rev-" + id}) };
}

test("a late response cannot show another mandate's files or remove them", async () => {
  const { $, requests, show } = dashboard();
  show("A");
  show("B");
  requests[1].resolve({allowed:true, files:[{name:"second.csv", id:"B-file"}]});
  await tick();
  requests[0].resolve({allowed:true, files:[{name:"first.csv", id:"A-file"}]});
  await tick();
  const row = $("file-list").children[0];
  assert.equal(row.children[0].textContent, "second.csv");
  row.children[1].onclick();
  const removal = requests[2].payload;
  assert.equal(removal.mandate_id, "B");
  assert.equal(removal.revision, "rev-B");
  assert.equal(removal.id, "B-file");
  show("A");
  assert.equal($("file-list").children.length, 0);
  assert.equal($("file-add").disabled, true);
});

test("a pending file read cannot follow a mandate switch", async () => {
  const { $, requests, readers, show } = dashboard();
  show("A");
  requests[0].resolve({allowed:true, files:[]});
  await tick();
  const picker = $("file-picker");
  picker.files = [{name:"first.csv", size:4}];
  picker.onchange();
  show("B");
  readers[0].result = "data:text/csv;base64,QUFBQQ==";
  readers[0].onload();
  requests[1].resolve({allowed:false, files:[]});
  await tick();
  assert.deepEqual(requests.map(r => r.payload.action), ["list", "list"]);
  assert.equal($("file-add").disabled, true);
});

test("a monitor can upload and remove files without promising to read them", async () => {
  const { $, requests, readers, show } = dashboard();
  show("Polymarket");
  requests[0].resolve({allowed:true, files:[]});
  await tick();
  assert.equal($("file-add").disabled, false);
  assert.equal($("file-guidance").hidden, true);
  assert.match($("file-owner").textContent, /current workflow don’t read/);
  const picker = $("file-picker");
  picker.files = [{name:"notes.txt", size:1}];
  picker.onchange();
  readers[0].result = "data:text/plain;base64,QQ==";
  readers[0].onload();
  await tick();
  assert.equal(requests[1].payload.action, "add");
  assert.equal(requests[1].payload.mandate_id, "Polymarket");
  requests[1].resolve({allowed:true, files:[{name:"notes.txt", id:"one", bytes:1}]});
  await tick();
  $("file-list").children[0].children[1].onclick();
  assert.equal(requests[2].payload.action, "remove");
  assert.equal(requests[2].payload.id, "one");
  requests[2].resolve({allowed:true, files:[]});
  await tick();
  assert.equal($("file-add").disabled, false);
  assert.equal($("file-list").children[0].textContent, "No files attached yet.");
});
