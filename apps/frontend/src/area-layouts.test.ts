import {describe,it,expect} from "vitest";
import {areaPanels,areaWorkspace,AREA_LAYOUTS} from "@openvietgis/ui-react/workbench/project-panels";
import {areaHasCommand,areaQuickCommands} from "./adaptive-workbench";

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
