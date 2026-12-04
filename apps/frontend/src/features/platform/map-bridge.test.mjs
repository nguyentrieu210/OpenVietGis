import test from "node:test";
import assert from "node:assert/strict";
import {reviewableMapCommand, checkedNavigation} from "./map-command-policy.ts";

test("the GIS assistant only dispatches reviewed read operations",()=>{
  assert.ok(reviewableMapCommand("gis_feature"));
  assert.ok(reviewableMapCommand("gis_layers"));
  for(const method of ["gis_changeset","gis_revert","gis_export","gis_schema","toString","gis_plugin_update"])
    assert.equal(reviewableMapCommand(method),false);
});
test("partner navigation accepts bounded WGS84 camera targets",()=>{
  assert.equal(checkedNavigation({longitude:106,latitude:16,zoom:11}).zoom,11);
  for(const value of [{longitude:190,latitude:0,zoom:4},{longitude:1,latitude:2,zoom:Infinity},null])
    assert.throws(()=>checkedNavigation(value));
});
