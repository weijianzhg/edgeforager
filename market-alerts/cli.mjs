import { execFile } from "node:child_process";
import { promisify } from "node:util";

export const cli = async (...args) =>
  JSON.parse(
    (await promisify(execFile)(process.env.EDGEFORAGER_BIN || "edgeforager", args, { timeout: 15000 }))
      .stdout,
  );

// Use the same local template validation for collecting and replaying.
// The preview checks the schema, file type, size and instruction text.
export async function previewTemplate(source) {
  const { template } = await cli("mandates", "preview", "--json", "--", source);
  if (template.feeds.kind !== "quotes") throw Error("Choose a quotes mandate");
  return template;
}
