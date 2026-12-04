import test from "node:test";
import assert from "node:assert/strict";
import {cycleHit, currentHit} from "./map-interaction.ts";
import {captureViewpoint} from "./map-draft.ts";

const source = {id:"s",content_revision:"r1",schema_revision:"v1"};
const layer = {id:"a",source_id:"s",source};
const entry = {layer,canDisplay:true,view:{selectable:true}};
const entries = new Map([["a",entry]]);
const visible = new Set(["a"]);
const hit = {source:"layer-a",layer:{id:"layer-a"},properties:{ovgLayerId:"a",ovgFeatureId:"7",ovgSelectable:true,
  ovgSourceId:"s",ovgContent:"r1",ovgSchema:"v1"}};

test("picks only the actual visible geometry from the current authorized read", () => {
  assert.deepEqual(currentHit(hit,entries,visible),{layer:"a",fid:"7"});
  for (const other of [{...hit,source:"basemap"}, {...hit,layer:{id:"layer-a-casing"}},
    ...[{ovgSourceId:"other"},{ovgContent:"r0"},{ovgSchema:"v0"},{ovgSelectable:false}].map(p=>({...hit,properties:{...hit.properties,...p}}))])
    assert.equal(currentHit(other,entries,visible),null);
  assert.equal(currentHit(hit,entries,new Set()),null);
  assert.equal(currentHit(hit,new Map([["a",{...entry,canDisplay:false}]]),visible),null);
});
test("cycles overlapping unique features only at the same point and for unchanged hits", () => {
  const a={layer:"a",fid:"1"}, b={layer:"a",fid:"2"};
  const first=cycleHit([a,a,b],{x:5,y:7},null);
  assert.deepEqual(first.hit,a);
  const second=cycleHit([a,b],{x:6,y:7},first);
  assert.deepEqual(second.hit,b);
  assert.deepEqual(cycleHit([a,b],{x:5,y:7},second).hit,a);
  assert.deepEqual(cycleHit([a,b],{x:50,y:7},first).hit,a);
  assert.deepEqual(cycleHit([b,a],{x:5,y:7},first).hit,b);
  assert.equal(cycleHit([],{x:5,y:7},first),null);
});
test("captures a bounded EPSG:4326 default viewpoint without rounding or altering camera", () => {
  const camera={center:[106.7,10.7],zoom:12.25,bearing:-23,pitch:32};
  assert.deepEqual(captureViewpoint(camera),{longitude:106.7,latitude:10.7,zoom:12.25,bearing:-23,pitch:32,crs:4326});
  for(const change of [{zoom:Infinity},{zoom:23},{pitch:61},{center:[0,90]}])
    assert.equal(captureViewpoint({...camera,...change}),null);
});
