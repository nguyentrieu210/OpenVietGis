import {describe, expect, it} from "vitest";
import {sourceModules} from "../../../frontend-lab/src/official-module-manifests";
import {installed, loadPlugin} from "../official-module-registry";

describe("official module discovery", () => {
  it("exposes bundled studio modules with the same IDs and versions as the public catalog", () => {
    expect(installed.length).toBeGreaterThan(0);
    for (const module of installed) {
      expect(sourceModules).toContainEqual(expect.objectContaining({
        extension_key: module.extension_key,
        version: module.version,
        api_compatibility: "1.x",
      }));
    }
  });

  it("does not load studio code for an unknown module or a partial module path", () => {
    expect(loadPlugin("mobile_reference_sample")).toBeUndefined();
    expect(loadPlugin("land_asset/frontend")).toBeUndefined();
  });
});
