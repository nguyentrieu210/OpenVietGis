import {describe,expect,it} from "vitest";
import {localField,readLocalDraft,validateLocalAttributes,type FieldDraft} from "./local-attribute-draft";

describe("local attribute edits",()=>{
  it("checks required fields on a new feature, including the raw JSON path",()=>{
    const name={...localField("name","text"),required:true};
    const rank={...localField("rank","integer"),required:true,min:1,max:5};
    const flag=localField("verified","boolean");
    const schema=[name,rank,flag];
    expect([...validateLocalAttributes(schema,{}).keys()]).toEqual(["name","rank"]);
    expect([...validateLocalAttributes(schema,{name:"A",rank:"2",other:1}).keys()]).toEqual(["other","rank"]);
    expect(validateLocalAttributes(schema,{name:"A",rank:6}).has("rank")).toBe(true);
    expect(validateLocalAttributes(schema,{name:"A",rank:2,verified:false}).size).toBe(0);
    expect(validateLocalAttributes(schema,{name:"A",rank:2,verified:null}).size).toBe(0);
    expect(validateLocalAttributes(null,{any_key:[1,2]}).size).toBe(0);
  });
  const text='{"metadata":{"quality":2},"missing":null}';
  function read(...values:FieldDraft[]){
    return readLocalDraft({text,edits:new Map(values.map(v=>[v.field.name,v]))});
  }
  it("keeps nested values, nullable fields and exact property names",()=>{
    const draft=read(
      {field:localField("__proto__","text"),raw:"mốc",nil:false},
      {field:localField("checked","boolean"),raw:"false",nil:false},
      {field:localField("height","number"),raw:"1.5e2",nil:false},
      {field:localField("unset","integer"),raw:"",nil:true},
    );
    expect(draft.problem).toBe("");
    expect(Object.entries(JSON.parse(draft.text))).toEqual([
      ["metadata",{quality:2}],["missing",null],["__proto__","mốc"],["checked",false],["height",150],["unset",null],
    ]);
  });
  it("keeps unfinished or invalid values out of the save path",()=>{
    const field={...localField("rank","integer"),min:1,max:8};
    for(const raw of ["","-","2.4","9","0","9007199254740992"]){
      expect(read({field,raw,nil:false}).errors.has("rank")).toBe(true);
    }
    expect(read({field,raw:"4",nil:false}).problem).toBe("");
  });
  it("counts Unicode characters for local schema limits and preserves raw JSON drafts",()=>{
    const field={...localField("label","text"),max_length:1};
    expect(read({field,raw:"📍",nil:false}).problem).toBe("");
    expect(read({field,raw:"ab",nil:false}).errors.has("label")).toBe(true);
    expect(readLocalDraft({text:"{"})).toMatchObject({base:null,text:"{"});
  });
});
