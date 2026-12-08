import {describe,it,expect} from "vitest";
import {areaPanels,areaWorkspace,AREA_LAYOUTS,projectPanel} from "@openvietgis/ui-react/workbench/project-panels";
import {areaHasCommand,areaQuickCommands,areaCommandSections,workAreas,railUtilities,restoreMapWorkspace} from "./adaptive-workbench";

describe("Wave 20 area layouts",()=>{
 it("GIS keeps the key existing users already have; other areas get their own",()=>{
  expect(areaWorkspace("default",undefined)).toBe("default");
  expect(areaWorkspace("default","gis")).toBe("default");
  expect(areaWorkspace("default","data")).toBe("default:data");
  expect(new Set(Object.keys(AREA_LAYOUTS).map(a=>areaWorkspace("w",a))).size).toBe(Object.keys(AREA_LAYOUTS).length);
 });
 it("areas resize panels but never rename or drop them, so saved layouts stay valid",()=>{
  const specs=[{id:"map",title:"Bản đồ",render:()=>null},{id:"layers",title:"Lớp",render:()=>null,placement:"left" as const,initialWidth:200}];
  const data=areaPanels(specs,"data");
  expect(data.map(s=>[s.id,s.title])).toEqual(specs.map(s=>[s.id,s.title]));
  expect(data[1]!.initialWidth).toBe(300);
  expect(areaPanels(specs,undefined)).toEqual(specs);
 });
 it("every area keeps a visible way to reopen the layer dock",()=>{
  for(const a of ["flycam","data","layout","plugin","ai"] as const){
   expect(areaQuickCommands(a)).toContain("LAYERS");expect(areaHasCommand(a,{alias:"LAYERS"})).toBe(true);
  }
 });
});

describe("Canonical workbench panel roles",()=>{
 it("preserves host IDs and titles but derives the same placement from the semantic role",()=>{
  const render=()=>null;
  const web=projectPanel("layers",render);
  const desktop=projectPanel("layers",render,{id:"controls",title:"Project layers"});
  expect(desktop).toMatchObject({id:"controls",title:"Project layers",placement:web.placement,initialWidth:web.initialWidth});
  expect(projectPanel("attributes",render).placement).toBe("below");
  expect(projectPanel("processing",render).placement).toBe("right");
  expect(projectPanel("photo",render,{id:"inspector"})).toMatchObject({id:"inspector",document:true,referencePanel:"map",placement:"within"});
 });
});
it("keeps every contextual command discoverable and makes Layers a primary action",()=>{
 for(const area of ["flycam","data","layout","plugin","ai"] as const){
  const groups=areaCommandSections(area);
  const aliases=groups.flatMap(g=>[...g.primary,...g.more]);
  expect(aliases).toEqual(areaQuickCommands(area));
  expect(new Set(aliases).size).toBe(aliases.length);
  expect(groups.flatMap(g=>g.primary)).toContain("LAYERS");
  expect(aliases.every(alias=>areaHasCommand(area,{alias}))).toBe(true);
 }
});

it("separates production workspaces from utilities and restores legacy context safely",()=>{
 expect(workAreas.map(a=>a.id)).toEqual(["home","gis","cad","3d","flycam"]);
 expect(railUtilities.map(a=>a.id)).toEqual(["ai","plugin"]);
 for(const legacy of ["data","layout","plugin","ai","processing",undefined])expect(restoreMapWorkspace(legacy)).toBe("gis");
 expect(restoreMapWorkspace("flycam")).toBe("flycam");
 for(const alias of ["ATTR","TOOLBOX","MODELER","LAYOUT","IMPORT","EXPORT"])expect(areaHasCommand("gis",{alias})).toBe(true);
});
