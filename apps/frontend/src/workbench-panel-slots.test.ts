import {describe,it,expect} from "vitest";
import {registerPanelContributions,visiblePanelIds} from "@openvietgis/ui-react/workbench/panel-slots";
const render=()=>null;
describe("shared workbench slots",()=>{
 it("keeps saved panel IDs, persistent canvas and visibility rules",()=>{
  const panels=[{id:"map",title:"Map",render,persistent:true},{id:"attributes",title:"Attributes",render},{id:"layers",title:"Layers",render}];
  expect(visiblePanelIds(panels,new Map([["layers","layer tree"]]))).toEqual(["map","layers"]);
 });
 it("validates namespace, size, duplicates and bounded plugin slots",()=>{
  const panels=[{id:"tools",title:"Tools",content:"tools",initialWidth:5000},{id:"tools",title:"Duplicate",content:"duplicate"},{id:"../unsafe",title:"Invalid",content:"invalid"}];
  expect(registerPanelContributions("../invalid",panels,render)).toEqual([]);
  const accepted=registerPanelContributions("my-plugin",panels,render);
  expect(accepted).toHaveLength(1);
  expect(accepted[0]!.spec).toMatchObject({id:"plugin:my-plugin:tools",initialWidth:380,placement:"right"});
 });
});
