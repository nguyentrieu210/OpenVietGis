import {describe,it,expect} from "vitest";
import {calculatedFields,domainProblem,expressionProblem,fieldChoices,fieldDomain,subtypeDefaults,type RulesDocument} from "./data-rules";
import type {FormField} from "./attribute-form-layout";
const f=(field_id:string,type:string)=>({field_id,name:field_id,type,nullable:true}) as FormField;
const fields=[f("nhom","text"),f("loai_dat","text"),f("so_to","integer"),f("dien_tich","decimal")];
const doc:RulesDocument={
 domains:[
  {id:"loai_dat",name:"Loại đất",field_type:"text",kind:"coded",codes:[{code:"ONT",label:"Đất ở nông thôn"},{code:"ODT"},{code:"LUC"},{code:"CLN"},{code:"RSX"}]},
  {id:"dat_o",name:"Đất ở",field_type:"text",kind:"coded",codes:[{code:"ONT"},{code:"ODT"}]},
  {id:"to",name:"Tờ bản đồ",field_type:"integer",kind:"range",min:1,max:500},
 ],
 sources:{s1:{field_domains:{loai_dat:"loai_dat",so_to:"to"},
  subtype:{field:"nhom",values:[{code:"o",label:"Đất ở",defaults:{loai_dat:"ONT",so_to:1},domains:{loai_dat:"dat_o"}},{code:"nn",defaults:{loai_dat:"LUC"}}]},
  attribute_rules:[{id:"dt",name:"Diện tích",kind:"calculation",field:"dien_tich",expression:"round($area, 2)"},{id:"c",name:"Tối thiểu",kind:"constraint",expression:"\"dien_tich\" >= 30"}]}},
};
const vals=(o:Record<string,string>)=>Object.fromEntries(fields.map(x=>[x.field_id,{raw:o[x.field_id]??"",nil:false}]));
describe("SPEC 092 data rules in the form",()=>{
 it("subtype overrides the field domain and drives the choices",()=>{
  expect(fieldDomain(doc,"s1",fields,vals({nhom:"o"}),"loai_dat")?.id).toBe("dat_o");
  expect(fieldDomain(doc,"s1",fields,vals({nhom:"nn"}),"loai_dat")?.id).toBe("loai_dat");
  expect(fieldChoices(doc,"s1",fields,vals({nhom:"o"}),"loai_dat")?.map(c=>c.value)).toEqual(["ONT","ODT"]);
  expect(fieldChoices(doc,"s1",fields,vals({}),"nhom")?.map(c=>c.label)).toEqual(["o · Đất ở","nn"]);
  expect(fieldChoices(doc,"s1",fields,vals({}),"so_to")).toBeUndefined();
  expect(fieldChoices(doc,"other",fields,vals({}),"loai_dat")).toBeUndefined();
 });
 it("domain verdicts match the server",()=>{
  const coded=doc.domains![0]!,range=doc.domains![2]!;
  expect(domainProblem(coded,fields[1]!,{raw:"ODT",nil:false})).toBe("");
  expect(domainProblem(coded,fields[1]!,{raw:"XYZ",nil:false})).toContain("không thuộc miền");
  expect(domainProblem(coded,fields[1]!,{raw:"",nil:true})).toBe("");
  expect(domainProblem(range,fields[2]!,{raw:"500",nil:false})).toBe("");
  expect(domainProblem(range,fields[2]!,{raw:"501",nil:false})).toContain("ngoài khoảng 1 – 500");
  expect(domainProblem(range,fields[2]!,{raw:"0",nil:false})).toContain("ngoài khoảng");
  expect(domainProblem(range,fields[2]!,{raw:"abc",nil:false})).toBe("");
 });
 it("subtype defaults fill only empty fields",()=>{
  expect(subtypeDefaults(doc.sources!.s1,fields,vals({nhom:"o"}),"o")).toEqual({loai_dat:{raw:"ONT",nil:false},so_to:{raw:"1",nil:false}});
  expect(subtypeDefaults(doc.sources!.s1,fields,vals({loai_dat:"ODT"}),"o")).toEqual({so_to:{raw:"1",nil:false}});
  expect(subtypeDefaults(doc.sources!.s1,fields,vals({}),"zz")).toEqual({});
 });
 it("calculated fields and expression checks",()=>{
  expect([...calculatedFields(doc.sources!.s1)]).toEqual([["dien_tich","round($area, 2)"]]);
  expect(expressionProblem("\"dien_tich\" >= 30",fields.map(x=>x.field_id))).toBe("");
  expect(expressionProblem("\"khong_co\" > 1",fields.map(x=>x.field_id))).not.toBe("");
  expect(expressionProblem("\"dien_tich\" >=",fields.map(x=>x.field_id))).not.toBe("");
 });
});
