import {describe,expect,it} from "vitest";
import {localField,readLocalDraft,type FieldDraft} from "./local-attribute-draft";

describe("local attribute edits",()=>{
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
