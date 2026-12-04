import test from "node:test";
import assert from "node:assert/strict";
import {rasterInputBudget} from "./RasterInputs.ts";

test("load only a complete and bounded, authorized geometry snapshot", () => {
  const layer = {lifecycle: "active", source_id: "s", source: {feature_count: 100},
    capabilities: [{name: "feature_read", available: true, actor_authorized: true, technical_supported: true}]};
  assert.equal(rasterInputBudget(layer, "zonal"), 100);
  assert.equal(rasterInputBudget({...layer, source: {feature_count: 101}}, "zonal"), 0);
  assert.equal(rasterInputBudget({...layer, source: {feature_count: null}}, "terrain"), 0);
  assert.equal(rasterInputBudget({...layer, source: {feature_count: 8001}}, "terrain"), 0);
  assert.equal(rasterInputBudget({...layer, capabilities: [{...layer.capabilities[0], actor_authorized: false}]}, "terrain"), 0);
  assert.equal(rasterInputBudget({...layer, lifecycle: "retired"}, "terrain"), 0);
});
