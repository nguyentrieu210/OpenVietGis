import test from "node:test";
import assert from "node:assert/strict";
import {mapReferences, panelContributions} from "./map-draft.ts";

const style = {color: "#123456", width: 2, opacity: 1, radius: 4};
const ref = id => ({layer_id: id, visible: true, style, group: "A", display: {opaque: [1], renderer: "categorized"}});
test("reorder known layers without moving opaque slots or dropping unknown display keys", () => {
  const refs = ["bottom", "restricted", "top"].map(ref);
  const result = mapReferences(refs, ["bottom", "top"], new Map([["top", {visible: false, display: {labelField: "name"}}]]), style);
  assert.deepEqual(result.map(r => r.layer_id), ["top", "restricted", "bottom"]);
  assert.deepEqual(result[0], {...refs[2], visible: false, display: {...refs[2].display, labelField: "name"}});
  assert.equal(result[1], refs[1]);
  assert.equal(result[2], refs[0]);
});
test("only explicitly edited catalog-only layers join the map", () => {
  const result = mapReferences([ref("old")], ["new", "unused", "old"], new Map([["new", {visible: true}]]), style);
  assert.deepEqual(result.map(r => r.layer_id), ["old", "new"]);
});
test("reject reserved, malformed and colliding IDs without replacing their canonical owner", () => {
  const panel = id => ({id, title:{en:id, vi:id}, component:()=>null});
  const panels = ["map", "attributes", "bad|id", "__proto__", "constructor", "tool", "tool", "scene"].map(panel);
  assert.deepEqual(panelContributions(panels, ["map", "attributes"]).map(p=>p.id), ["scene"]);
});
test("bad optional extensions cannot crash the shell or claim a canonical command", () => {
  const good={id:"scene",title:{en:"Scene",vi:"Cảnh"},component:()=>null};
  const input=[{...good,id:"bad",title:{}},{...good,id:"oversize",initialWidth:Infinity},
    {...good,id:"nogui",component:null},{...good,id:"workspace.cad"},good];
  assert.deepEqual(panelContributions(input,["map"],["workspace.cad"]),[good]);
});
