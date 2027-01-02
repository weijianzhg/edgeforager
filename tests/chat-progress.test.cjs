const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const scope = {TextDecoderStream};
vm.runInNewContext(fs.readFileSync(require.resolve("../rust/web/projects.js"), "utf8"), scope);

function fragments(...parts) {
  return new ReadableStream({
    start(controller) {
      for (const part of parts) controller.enqueue(Buffer.from(part));
      controller.close();
    }
  });
}

test("chat shows observations before the validated reply, across arbitrary UTF-8 boundaries", async () => {
  const data = Buffer.from('{"phase":"snapshot","sources":["NVDA · Market closed"]}\n{"phase":"inference"}\n{"result":{"answer":"Done"}}\n');
  const split = data.indexOf("·") + 1;
  const chat = {};
  const result = await scope.readChatStream(fragments(data.subarray(0, split), data.subarray(split)), event => {
    scope.chatProgress(chat, event);
    assert.equal(chat.preview[0], "NVDA · Market closed");
  });
  assert.equal(result.answer, "Done");
  assert.equal(chat.phase, "Working on your answer…");
});

test("partial, failed and disconnected requests cannot produce approval cards", async () => {
  const read = s => scope.readChatStream(fragments(s), () => {});
  await assert.rejects(read('{"phase":"generated"}\n{"result":{"existing":'), /Connection lost/);
  await assert.rejects(read('{"error":"Project changed"}\n'), /Project changed/);
  await assert.rejects(read('not JSON\n'));
});

test("a provisional answer stays out of conversation history and clears on retry", () => {
  const chat = {turns:[], draft:"a follow-up", preview:[]};
  scope.chatProgress(chat, {phase:"draft", draft:"Provisional answer"});
  assert.equal(chat.partial, "Provisional answer");
  assert.equal(chat.draft, "a follow-up");
  assert.equal(chat.turns.length, 0);
  scope.chatProgress(chat, {phase:"retry"});
  assert.equal(chat.partial, "");
  assert.equal(chat.turns.length, 0);
});
