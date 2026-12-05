// SPEC 092 project data rules as the attribute form reads them. The server enforces them at
// commit; these helpers only give the same answer earlier (dropdowns, hints, defaults).
import {attributeValue} from "./attribute-value";
import {parseExpression} from "../symbology/label-expr";
import type {FormField,FormValues} from "./attribute-form-layout";

export type Scalar=string|number;
export type RuleDomain={id:string;name:string;field_type:string;kind:"coded"|"range";codes?:{code:Scalar;label?:string}[];min?:Scalar;max?:Scalar};
export type AttributeRule={id:string;name:string;kind:"constraint"|"calculation";expression:string;field?:string;message?:string};
export type TopologyRule={id:string;kind:string;reference_source_id?:string;at_commit?:boolean};
export type SubtypeValue={code:Scalar;label?:string;defaults?:Record<string,Scalar|boolean|null>;domains?:Record<string,string>};
export type SourceRules={field_domains?:Record<string,string>;subtype?:{field:string;values:SubtypeValue[]};attribute_rules?:AttributeRule[];topology_rules?:TopologyRule[]};
export type RulesDocument={domains?:RuleDomain[];sources?:Record<string,SourceRules>};
export type RuleViolation={feature_id:string;rule:string;field?:string;message:string};

const canon=(field:FormField,raw:unknown)=>{try{const v=attributeValue(field,String(raw));return v===null?null:String(v)}catch{return null}};

/** The subtype entry selected by the form's current subtype value. */
export function activeSubtype(rules:SourceRules|undefined,fields:readonly FormField[],values:FormValues):SubtypeValue|undefined{
 const sub=rules?.subtype,field=sub&&fields.find(f=>f.field_id===sub.field),v=field&&values[field.field_id];
 if(!sub||!field||!v||v.nil)return undefined;
 const code=canon(field,v.raw);
 return code===null?undefined:sub.values.find(s=>canon(field,s.code)===code);
}

/** Domain of one field: the subtype's override first, then the field assignment. */
export function fieldDomain(doc:RulesDocument|null|undefined,source:string,fields:readonly FormField[],values:FormValues,fieldId:string):RuleDomain|undefined{
 const rules=doc?.sources?.[source];
 const id=activeSubtype(rules,fields,values)?.domains?.[fieldId]??rules?.field_domains?.[fieldId];
 return id?doc?.domains?.find(d=>d.id===id):undefined;
}

/** Same verdict as the server's domain check for a value the form can already type. */
export function domainProblem(domain:RuleDomain,field:FormField,value:{raw:string;nil:boolean}):string{
 if(value.nil)return "";
 const v=canon(field,value.raw);
 if(v===null)return "";
 if(domain.kind==="coded")return domain.codes?.some(c=>canon(field,c.code)===v)?"":"Giá trị '"+v+"' không thuộc miền "+domain.name+".";
 const num=(x:Scalar)=>field.type==="timestamp"?Date.parse(String(x)):Number(x),n=num(v);
 const below=domain.min!==undefined&&n<num(domain.min),above=domain.max!==undefined&&n>num(domain.max);
 return below||above?"Giá trị "+v+" nằm ngoài khoảng "+(domain.min??"…")+" – "+(domain.max??"…")+" của miền "+domain.name+".":"";
}

/** Defaults of the chosen subtype for fields the form still leaves empty. */
export function subtypeDefaults(rules:SourceRules|undefined,fields:readonly FormField[],values:FormValues,raw:string):FormValues{
 const sub=rules?.subtype,field=sub&&fields.find(f=>f.field_id===sub.field);
 if(!sub||!field)return {};
 const code=canon(field,raw),entry=code===null?undefined:sub.values.find(s=>canon(field,s.code)===code),out:FormValues={};
 for(const [k,v] of Object.entries(entry?.defaults??{})){
  const current=values[k];
  if(fields.some(f=>f.field_id===k)&&k!==sub.field&&(!current||current.nil||current.raw===""))out[k]={raw:v===null?"":String(v),nil:v===null};
 }
 return out;
}

/** Fields the server computes at commit, with the expression that fills them. */
export function calculatedFields(rules:SourceRules|undefined):Map<string,string>{
 return new Map((rules?.attribute_rules??[]).filter(r=>r.kind==="calculation"&&r.field).map(r=>[r.field!,r.expression]));
}

/** Parse error of a rule expression against the layer's field IDs, or "". */
export function expressionProblem(expression:string,fieldIds:readonly string[]):string{
 try{parseExpression(expression,fieldIds);return ""}catch(e){return e instanceof Error?e.message:String(e)}
}

/** Coded values offered by the form: subtype codes for the subtype field, else the domain's codes. */
export function fieldChoices(doc:RulesDocument|null|undefined,source:string,fields:readonly FormField[],values:FormValues,fieldId:string):{value:string;label:string}[]|undefined{
 const field=fields.find(f=>f.field_id===fieldId),sub=doc?.sources?.[source]?.subtype;
 if(!field)return undefined;
 const pick=(items:{code:Scalar;label?:string}[])=>items.flatMap(i=>{const value=canon(field,i.code);return value===null?[]:[{value,label:i.label?value+" · "+i.label:value}]});
 if(sub&&sub.field===fieldId)return pick(sub.values);
 const domain=fieldDomain(doc,source,fields,values,fieldId);
 return domain?.kind==="coded"?pick(domain.codes??[]):undefined;
}

export const TOPOLOGY_KINDS=[
 {kind:"must_not_overlap",label:"Không chồng lấn nhau",families:["Polygon"]},
 {kind:"must_not_have_gaps",label:"Không để khe hở trong lớp tham chiếu",families:["Polygon"]},
 {kind:"must_be_covered_by",label:"Nằm trong lớp tham chiếu",families:["Polygon","LineString","Point"]},
 {kind:"endpoints_must_be_snapped",label:"Đầu mút phải bắt dính",families:["LineString"]},
] as const;
export type TopologyFix={feature_id:string;geometry:Record<string,unknown>};
export type TopologyReport={source_id:string;content_revision:string;rules:{id:string;kind:string;at_commit:boolean;count:number;truncated:boolean}[];items:{rule:string;kind:string;feature_id:string|null;other:string|null;message:string;geometry:unknown;fix:TopologyFix|null}[]};
