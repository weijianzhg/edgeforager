"use strict";
// No path picker on the server. Browsers only supply bytes from the local user.
function showPrivateFiles() {
  const panel = $("files"), list = $("file-list"), picker = $("file-picker");
  if (panel.refreshFiles) return panel.refreshFiles();
  const selected = new Set();
  let busy = false, running = false, poll;
  function controls() {
    for (const button of panel.querySelectorAll("button")) button.disabled = busy;
    $("file-study").disabled = busy || running || !selected.size || !$("file-question").value.trim();
  }
  function render(data) {
    running = data.study === "running";
    $("file-progress").textContent = ({
      running: "Study in progress. You can leave this tab.",
      complete: "Study complete. Open Reports to see the review.",
      failed: "Study failed. Check working hours, model, document image and OpenShell. Run from the terminal for diagnostics.",
    })[data.study] || "";
    clearTimeout(poll);
    if (running) poll = setTimeout(() => { if (!panel.hidden) panel.refreshFiles(); }, 5000);
    $("file-count").textContent = "Library · " + data.files.length;
    $("file-sync").hidden = !data.linked;
    for (const id of selected) if (!data.files.some(file => file.id === id)) selected.delete(id);
    list.replaceChildren();
    if (!data.files.length) list.textContent = "Add a statement or screenshot to get started.";
    for (const file of data.files) {
      const row = document.createElement("div"), label = document.createElement("label");
      const check = document.createElement("input"), info = document.createElement("small");
      check.type = "checkbox";
      check.checked = selected.has(file.id);
      check.onchange = () => {
        if (check.checked) selected.add(file.id);
        else selected.delete(file.id);
        controls();
      };
      const text = document.createElement("span");
      text.textContent = file.name;
      info.textContent = (file.synced ? "Folder" : "Upload") + " · " +
        Math.ceil(file.bytes / 1024) + " KiB · " + new Date(file.imported).toLocaleString();
      text.append(info);
      label.append(check, text);
      row.append(label);
      if (!file.synced) {
        const remove = document.createElement("button");
        remove.textContent = "Remove";
        remove.onclick = () => {
          if (confirm("Remove all uploaded versions of this file? Existing studies and reports are kept.")) {
            update({action: "remove", id: file.id});
          }
        };
        row.append(remove);
      }
      list.append(row);
    }
  }
  async function update(payload, files) {
    if (busy) return;
    busy = true;
    controls();
    const status = $("file-status");
    status.textContent = files ? "Adding files…" : "";
    try {
      if (files) {
        for (const file of files) {
          if (!file.size || file.size > 10485760) throw Error("Choose nonempty files up to 10 MiB.");
          const content = await new Promise((resolve, reject) => {
            const reader = new FileReader();
            reader.onload = () => resolve(reader.result.split(",")[1]);
            reader.onerror = () => reject(Error("Cannot read this file."));
            reader.readAsDataURL(file);
          });
          render(await request("/api/files", {action: "add", name: file.name, content}));
        }
        status.textContent = "Files added. Select the ones to use.";
      } else {
        render(await request("/api/files", payload));
        if (payload.action === "study") $("file-trust").checked = false;
      }
    } catch (error) {
      status.textContent = error.message;
    } finally {
      busy = false;
      controls();
    }
  }
  $("file-question").oninput = controls;
  $("file-add").onclick = () => picker.click();
  picker.onchange = () => {
    const files = Array.from(picker.files);
    picker.value = "";
    if (files.length) update(null, files);
  };
  $("file-refresh").onclick = () => update({action: "sync"});
  $("file-disconnect").onclick = () => {
    if (confirm("Disconnect and remove all synced copies? Originals, uploads and reports are kept.")) update({action: "disconnect"});
  };
  $("file-study").onclick = () => update({
    action: "study", ids: [...selected].join(","), question: $("file-question").value,
    trust_endpoint: $("file-trust").checked,
  });
  panel.refreshFiles = () => update({action: "list"});
  panel.refreshFiles();
}
