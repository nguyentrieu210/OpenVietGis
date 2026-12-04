import {describe,it,expect} from "vitest";
import {cadNumber,cadHandle,validateCadEdit,parseCadCommand,validateCadCreation,cadHistoryAfter,cadWorldPoint,cadPixelPoint,cadDistance,cadViewBounds} from "./cad-engine-tools";
import type {NativeHistoryNavigation} from "../../../frontend/src/platform/desktop";
const base:NativeHistoryNavigation={position:0,length:1,commands:0,limit:64,undo:false,redo:false};
const frame={width:100,height:50,pixel_to_world:[2,0,0,-2,100,200] as [number,number,number,number,number,number]};
describe("SPEC 081 native CAD typed command tools",()=>{
 it("parses bounded decimal numbers and exact CAD handles",()=>{
  expect(cadNumber("-1.5e2")).toBe(-150);expect(cadNumber(".25")).toBe(.25);
  for(const raw of [""," ","NaN","Infinity","0x10","1,5"])expect(cadNumber(raw)).toBeNull();
  expect(cadHandle("AB12")).toBe(true);expect(cadHandle("ab12")).toBe(false);expect(cadHandle("../file")).toBe(false);
 });
 it("matches Rust transform limits, including non-mutating commands",()=>{
  expect(validateCadEdit("move",["0","3"])).toEqual({type:"move",dx:0,dy:3});
  expect(validateCadEdit("move",["0","0"])).toBeNull();
  expect(validateCadEdit("move",["1000000000001","0"])).toBeNull();
  expect(validateCadEdit("rotate",["0","0","360"])).toBeNull();
  expect(validateCadEdit("rotate",["0","0","-90"])).toEqual({type:"rotate",x:0,y:0,angle:-90});
  expect(validateCadEdit("scale",["0","0","1"])).toBeNull();
  expect(validateCadEdit("scale",["0","0","-2"])).toEqual({type:"scale",x:0,y:0,factor:-2});
  expect(validateCadEdit("scale",["0","0","0.0000001"])).toBeNull();
 });
 it("uses a closed typed command language, not arbitrary native requests",()=>{
  expect(parseCadCommand("MOVE 2 -3","AB")).toEqual({kind:"step",step:{type:"transform",entity:"AB",edit:{type:"move",dx:2,dy:-3}}});
  expect(parseCadCommand("SELECT 1A","")).toEqual({kind:"select",handle:"1A"});
  expect(parseCadCommand("DIST","")).toEqual({kind:"measure"});
  expect(()=>parseCadCommand("MOVE 2 3","")).toThrow();
  expect(()=>parseCadCommand("MOVE 2 3 extra","AB")).toThrow();
  expect(()=>parseCadCommand("RUN anything","AB")).toThrow();
 });
 it("validates GIS creation parameters before invoking the engine",()=>{
  const fields={radius:"2",angles:["0","90"],block:"Tree",scale:"1",rotation:"45"};
  expect(validateCadCreation("arc",fields)).toEqual({type:"arc",radius:2,start:0,end:90});
  expect(validateCadCreation("arc",{...fields,angles:["0","360"]})).toBeNull();
  expect(validateCadCreation("circle",{...fields,radius:"-1"})).toBeNull();
  expect(validateCadCreation("block",{...fields,block:"*Model_Space"})).toBeNull();
  expect(validateCadCreation("block",{...fields,block:"Đ".repeat(65)})).toBeNull();
  expect(validateCadCreation("block",fields)).toEqual({type:"block",name:"Tree",scale:1,rotation:45});
 });
 it("predicts history limits and invalidates redo after branching",()=>{
  const step={type:"transform" as const,entity:"A",edit:{type:"move" as const,dx:1,dy:0}};
  expect(cadHistoryAfter(base,[{type:"undo"}])).toBeNull();
  expect(cadHistoryAfter(base,[step,{type:"undo"},{type:"redo"}])).toEqual({...base,position:1,length:2,commands:3,undo:true});
  expect(cadHistoryAfter(base,[step,{type:"undo"},step,{type:"redo"}])).toBeNull();
  expect(cadHistoryAfter({...base,commands:64},[step])).toBeNull();
  expect(cadHistoryAfter(base,Array(17).fill(step))).toBeNull();
 });
 it("uses the verified pixel-to-world affine for coordinates, distance and bounded pan/zoom",()=>{
  expect(cadWorldPoint(frame.pixel_to_world,[10,20])).toEqual([120,160]);
  expect(cadPixelPoint(frame.pixel_to_world,[120,160])).toEqual([10,20]);
  expect(cadPixelPoint([1,1,1,1,0,0],[5,5])).toBeNull();
  expect(cadDistance([100,200],[106,192])).toBe(10);
  expect(cadWorldPoint([1,1,1,1,0,0],[5,5])).toBeNull();
  expect(cadViewBounds(frame,1)).toEqual([100,100,300,200]);
  expect(cadViewBounds(frame,.5,[0,0])).toEqual([100,150,200,200]);
  expect(cadViewBounds(frame,1,undefined,[10,5])).toEqual([80,110,280,210]);
  expect(cadViewBounds(frame,0)).toBeNull();
 });
});
