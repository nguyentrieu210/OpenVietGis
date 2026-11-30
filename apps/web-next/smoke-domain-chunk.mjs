import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";

const manifest = JSON.parse(await readFile(new URL("dist/.vite/manifest.json", import.meta.url), "utf8"));
const domainStudio = manifest["../../modules/house_numbering/frontend/studio.tsx"]?.file;
assert.ok(domainStudio, "Expected the house-numbering studio entry in the built frontend");

export function isDomainStudioRequest(url) {
  return new URL(url).pathname.endsWith("/" + domainStudio);
}
