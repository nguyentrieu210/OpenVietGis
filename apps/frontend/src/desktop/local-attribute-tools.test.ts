import {describe,it,expect} from "vitest";
import type {FeatureRow} from "../platform/desktop";
import {sourceFields} from "./local-symbology";
import {calculationUpdates,joinUpdates,queryRows,statistics} from "./local-attribute-tools";

const field=(name:string,kind:"text"|"number"|"integer")=>({name,kind,required:false,max_length:null,min:null,max:null});
const fields=sourceFields([field("code","text"),field("area","number"),field("n","integer"),field("name","text")],[]);
const rows:FeatureRow[]=[
 {id:"a",fid:"1",revision:"3",attributes:{code:"001",area:1.25,n:2,name:"x"}},
 {id:"b",fid:"2",revision:"1",attributes:{code:"002",area:2,n:5,name:null}},
 {id:"c",fid:"3",revision:"7",attributes:{code:"",area:null,n:1,name:"z"}},
];

describe("SPEC 088 GeoPackage attribute tools through the Web attribute modules",()=>{
 it("queries with the Web layer filter",()=>{
  expect(queryRows(rows,fields,"code","contains","00").map(r=>r.id)).toEqual(["a","b"]);
  expect(queryRows(rows,fields,"name","not_empty","").map(r=>r.id)).toEqual(["a","c"]);
  expect(queryRows(rows,fields,"","equals","x")).toHaveLength(3);
 });
 it("calculates exactly and writes native numbers only for changed rows",()=>{
  const scoped=rows.slice(0,2);
  expect(calculationUpdates(scoped,fields,"area","[area]*2","exact")).toEqual([
   {id:"a",revision:"3",attributes:{code:"001",area:2.5,n:2,name:"x"}},
   {id:"b",revision:"1",attributes:{code:"002",area:4,n:5,name:null}},
  ]);
  expect(calculationUpdates(scoped,fields,"area","[area]*1","exact")).toEqual([]);
  expect(calculationUpdates(rows,fields,"name",'upper("code")',"ast").map(u=>[u.id,u.attributes.name])).toEqual([["a","001"],["b","002"],["c",""]]);
  expect(()=>calculationUpdates(rows,fields,"area","[area]*2","exact")).toThrow("c:");
 });
 it("joins a pasted table by key, skipping blank and unknown keys",()=>{
  const joined=joinUpdates(rows,fields,"code","name","ma\tten\n001\tAlpha\n003\tGamma","ma","ten");
  expect(joined.updates).toEqual([{id:"a",revision:"3",attributes:{code:"001",area:1.25,n:2,name:"Alpha"}}]);
  expect(joined.unmatched).toBe(2);
  expect(joinUpdates(rows,fields,"code","area","ma,dt\n002,3.5","ma","dt").updates[0]?.attributes.area).toBe(3.5);
  expect(()=>joinUpdates(rows,fields,"code","missing","ma,dt\n002,3.5","ma","dt")).toThrow();
  expect(()=>joinUpdates(rows,fields,"code","n","ma,dt\n002,x","ma","dt")).toThrow();
 });
 it("summarizes native numbers exactly",()=>{
  expect(statistics(rows,fields,"area","")).toEqual([{key:"all",label:"Tất cả",count:3,valid:2,missing:1,sum:"3.25",mean:"1.625",min:"1.25",max:"2"}]);
  expect(statistics(rows,fields,"n","code").map(g=>[g.label,g.sum])).toEqual([["(Chuỗi rỗng)","1"],["001","2"],["002","5"]]);
 });
});
