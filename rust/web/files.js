"use strict";
// Each view owns its picker, requests and callbacks. A late read or response
// must never change the target mandate or paint another mandate's files.
let fileView;
function showPrivateFiles(mandate) {
  const view = fileView = {};
  const list = $("file-list"), add = $("file-add"), status = $("file-status");
  const picker = $("file-picker").cloneNode(false);
  $("file-picker").replaceWith(picker);
  list.replaceChildren();
  add.disabled = true;
  add.onclick = null;
  $("file-count").textContent = "";
  $("file-guidance").hidden = $("file-limits").hidden = true;
  $("file-owner").textContent = mandate ? "" : "Choose a project to attach files.";
  status.textContent = "";
  if (!mandate) return;

  const scope = {mandate_id: mandate.id, revision: mandate.revision};
  let allowed = false;
  function render(data) {
    allowed = data.allowed;
    $("file-owner").textContent = mandate.uses_private_files
      ? "Scheduled research can read these files locally. Project chat can’t open them."
      : "Files stay in this project. Chat and the current workflow don’t read them.";
    $("file-guidance").hidden = !mandate.uses_private_files;
    $("file-limits").hidden = !allowed;
    $("file-count").textContent = data.files.length || "";
    list.replaceChildren();
    if (!data.files.length) {
      const empty = document.createElement("p");
      empty.textContent = "No files attached yet.";
      list.append(empty);
    }
    for (const file of data.files) {
      const row = document.createElement("div"), text = document.createElement("span");
      const info = document.createElement("small"), remove = document.createElement("button");
      text.textContent = file.name;
      info.textContent = Math.ceil(file.bytes / 1024) + " KiB · " + new Date(file.imported).toLocaleString();
      text.append(info);
      remove.type = "button";
      remove.textContent = "Remove";
      remove.setAttribute("aria-label", "Remove " + file.name);
      remove.onclick = () => {
        if (confirm("Remove “" + file.name + "” from “" + mandate.name + "”? Current scans and saved findings will keep their results.")) {
          update({action: "remove", id: file.id});
        }
      };
      row.append(text, remove);
      list.append(row);
    }
  }
  function controls(busy) {
    add.disabled = busy || !allowed;
    for (const button of list.querySelectorAll("button")) button.disabled = busy;
  }
  async function update(payload, files) {
    if (view !== fileView) return;
    controls(true);
    status.textContent = files ? "Uploading…" : payload.action === "list" ? "Loading files…" : "Removing…";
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
          if (view !== fileView) return;
          const data = await request("/api/files", {...scope, action: "add", name: file.name, content});
          if (view !== fileView) return;
          render(data);
          controls(true);
        }
        status.textContent = "Uploaded to “" + mandate.name + "”.";
      } else {
        const data = await request("/api/files", {...scope, ...payload});
        if (view === fileView) {
          render(data);
          status.textContent = "";
        }
      }
    } catch (error) {
      if (view === fileView) status.textContent = error.message;
    } finally {
      if (view === fileView) controls(false);
    }
  }
  add.onclick = () => picker.click();
  picker.onchange = () => {
    const files = Array.from(picker.files);
    picker.value = "";
    if (files.length) update(null, files);
  };
  update({action: "list"});
}
