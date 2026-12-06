import {describe,it,expect} from "vitest";
import {emptyLayerView,cleanLayerView,categoryColor,gradColor} from "../LayerProperties";
import {COLOR_PROPERTY,featureColor,layerStyle,localLayer,mapStyle,sourceFields,styleFields,styleViewport} from "./local-symbology";

const fields=sourceFields([{name:"kind",kind:"text",required:true,max_length:null,min:null,max:null},{name:"n",kind:"number",required:false,max_length:null,min:null,max:null}],[]);
const layer=localLayer("root","Lớp mặc định",fields);
const point=(id:string,properties:Record<string,unknown>):GeoJSON.Feature=>({type:"Feature",id,properties,geometry:{type:"Point",coordinates:[106,10]}});

describe("SPEC 088 GeoPackage symbology through the Web style document",()=>{
 it("maps the native schema and infers schemaless fields from a page",()=>{
  expect(fields.map(f=>[f.field_id,f.type,f.nullable])).toEqual([["kind","text",false],["n","decimal",true]]);
  expect(sourceFields(null,[{id:"a",fid:"1",revision:"1",attributes:{flag:true,x:null}},{id:"b",fid:"2",revision:"1",attributes:{x:2}}]).map(f=>[f.name,f.type])).toEqual([["flag","boolean"],["x","decimal"]]);
  expect(layer.source.schema.fields).toBe(fields);
 });
 it("requests only the fields the renderer, filter and labels use",()=>{
  expect(styleFields(undefined,["kind"])).toEqual([]);
  expect(styleFields(cleanLayerView({renderer:"categorized",categoryField:"kind",filterField:"n",labelField:"name"}),["kind","n","name"])).toEqual(["kind","n","name"]);
  expect(styleFields(cleanLayerView({renderer:"graduated",gradField:"n",labelField:"__expression__",labelExpression:"{kind|upper}"}),["kind","n"])).toEqual(["n","kind"]);
  expect(styleFields(cleanLayerView({renderer:"categorized",categoryField:"kind",labelField:"name",labelHidden:true}),["kind"])).toEqual(["kind"]);
 });
 it("colors categorized, graduated and rule renderers with the Web modules",()=>{
  const cat=cleanLayerView({renderer:"categorized",categoryField:"kind",categoryColors:{a:"#112233"}});
  expect(featureColor({kind:"a"},cat,fields)).toBe("#112233");
  expect(featureColor({kind:"b"},cat,fields)).toBe(categoryColor("b",cat));
  const grad=cleanLayerView({renderer:"graduated",gradField:"n",gradBreaks:[0,5,10]});
  expect(featureColor({n:7},grad,fields)).toBe(gradColor(1,grad));
  const rules=cleanLayerView({renderer:"rules",rules:[{id:"r",label:"High",field:"n",op:"gte",value:"5",color:"#abcdef"}]});
  expect(featureColor({n:6},rules,fields)).toBe("#abcdef");
  expect(featureColor({n:1},rules,fields)).toBeUndefined();
  expect(featureColor({kind:"a"},emptyLayerView,fields)).toBeUndefined();
 });
 it("leaves single-style and unmatched features to the live layer fill and stroke",()=>{
  const rules=cleanLayerView({renderer:"rules",rules:[{id:"r",label:"High",field:"n",op:"gte",value:"5",color:"#abcdef"}]});
  const out=styleViewport({type:"FeatureCollection",features:[point("1",{n:6}),point("2",{n:1})]},layer,rules,"#000000");
  expect(out.data.features.map(f=>f.properties?.[COLOR_PROPERTY])).toEqual(["#abcdef",undefined]);
  expect(out.rows.map(r=>r.color)).toEqual(["#abcdef","#000000"]);
  const single=styleViewport({type:"FeatureCollection",features:[point("1",{n:6})]},layer,cleanLayerView({renderer:"single"}),"#000000");
  expect(single.data.features[0]?.properties).not.toHaveProperty(COLOR_PROPERTY);
 });
 it("bounds field names by UTF-8 bytes like the host",()=>{
  const vietnamese="Tên chủ sử dụng đất ".repeat(5);
  expect([vietnamese.length,new TextEncoder().encode(vietnamese).length]).toEqual([100,150]);
  expect(styleFields(cleanLayerView({renderer:"categorized",categoryField:vietnamese,labelField:"tên"}),[])).toEqual(["tên"]);
 });
 it("filters a viewport and keeps label rows aligned with drawn features",()=>{
  const view=cleanLayerView({renderer:"categorized",categoryField:"kind",categoryColors:{a:"#112233"},filterField:"kind",filterOp:"not_equals",filterValue:"hidden"});
  const out=styleViewport({type:"FeatureCollection",features:[point("1",{kind:"a"}),point("2",{kind:"hidden"})]},layer,view,"#000000");
  expect(out.data.features.map(f=>[f.id,f.properties?.[COLOR_PROPERTY]])).toEqual([["1","#112233"]]);
  expect(out.rows.map(r=>[r.key,r.layer.id,r.color,r.geometry?.type])).toEqual([["1","root","#112233","Point"]]);
 });
 it("round-trips the single GeoPackage size through the Web MapStyle",()=>{
  const old={color:"#1976a3",opacity:.25};
  expect(mapStyle(old)).toEqual({color:"#1976a3",opacity:.25,width:2,radius:5});
  expect(layerStyle({...mapStyle(old),radius:9},old)).toEqual({...old,size:9});
  expect(layerStyle({...mapStyle(old),width:4,color:"#000000"},old)).toEqual({color:"#000000",opacity:.25,size:4});
  expect(layerStyle(mapStyle({...old,stroke:"#ffffff"}),{...old,stroke:"#ffffff"})).toEqual({...old,stroke:"#ffffff"});
 });
});
