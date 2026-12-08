import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {test} from "node:test";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");

test("embedded project tools do not instantiate a second React router", () => {
  const workbench = read("./src/CoreWorkbench.tsx");
  assert.doesNotMatch(workbench, /<(?:MemoryRouter|BrowserRouter|RouterProvider)\b/);
});

test("optional drawing editors and survey terrain stay out of the eager workspace imports", () => {
  const workspace = read("./src/SpatialWorkspace.tsx");
  for (const entry of ["./cad/CadEditorPanel", "./NativeDxfPanel", "./cad/CadGeorefPanel", "./SurveyTerrain"]) {
    assert.equal(workspace.includes('from "' + entry + '"'), false, entry + " loaded with the workspace");
    assert.ok(workspace.includes('import("' + entry + '")'), entry + " missing lazy entry");
  }
  const live = read("./src/LiveApp.tsx");
  assert.equal(live.includes('from "./cad/CadReferencePane"'), false, "CAD reference pane loaded with the map");
  assert.ok(live.includes('import("./cad/CadReferencePane")'), "CAD reference pane missing lazy entry");
});

test("CAD reference consumers use only the canonical renderer compatibility boundary", () => {
  for (const path of ["./src/cad/CadReferencePane.tsx", "./src/cad/cad-reference-overlay.ts"]) {
    const content = read(path);
    assert.doesNotMatch(content, /(?:from\s*|import\s*(?:\(\s*)?)["']maplibre-gl(?:\/[^"']*)?["']/);
    assert.ok(content.includes('from "../map-surface"'), path + " must use the shared surface");
  }
});
