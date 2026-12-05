// SPEC 088: GeoPackage attribute query, field calculator, statistics and join through the Web attribute modules.
import type {SpatialLayer} from "@openvietgis/client-sdk";
import type {Attributes,FeatureRow} from "../platform/desktop";
import {planFieldCalculation,type CalculationMode} from "../attributes/field-calculation-plan";
import {joinKeyOf,joinLookup,joinTable} from "../attributes/join-contract";
import {attributeValue} from "../attributes/attribute-value";
import {summarizeAttributes} from "../editing/precise-calculation";
import {cleanLayerView,matchesLayerView,type LayerView} from "../LayerProperties";
import {localLayer,localRow} from "./local-symbology";

type SourceField=SpatialLayer["source"]["schema"]["fields"][number];
export type AttributeUpdate={id:string;revision:string;attributes:Attributes};
/** Same bound as the native attribute batch and the Web field calculator. */
export const POPULATION_LIMIT=2000;

/** The Web layer filter (equals, contains, not equals, not empty) over the loaded population. */
export function queryRows(rows:readonly FeatureRow[],fields:SourceField[],field:string,op:LayerView["filterOp"],value:string):FeatureRow[]{
 if(!field)return [...rows];
 const view=cleanLayerView({filterField:field,filterOp:op,filterValue:value}),layer=localLayer("query","query",fields);
 return rows.filter(r=>matchesLayerView(localRow(layer,r.id,r.attributes,null),view));
}
// Native "number" fields hold JSON numbers; the Web modules compute exact decimal text.
const asText=(attrs:Attributes,fields:readonly SourceField[])=>{const out={...attrs};for(const f of fields)if(f.type==="decimal"&&typeof out[f.field_id]==="number")out[f.field_id]=String(out[f.field_id]);return out};
function native(f:SourceField,value:unknown){
 if(f.type!=="decimal"||typeof value!=="string")return value;
 const n=Number(value);if(!Number.isFinite(n))throw Error(f.name+": số không hợp lệ");return n;
}
// Only the target changes; unchanged rows are not written and keep their revision.
function updatesFrom(rows:readonly FeatureRow[],f:SourceField,next:ReadonlyMap<string,unknown>):AttributeUpdate[]{
 return rows.flatMap(r=>{
  if(!next.has(r.id))return [];
  const value=native(f,next.get(r.id));
  return JSON.stringify(r.attributes[f.field_id]??null)===JSON.stringify(value)?[]:[{id:r.id,revision:r.revision,attributes:{...r.attributes,[f.field_id]:value}}];
 });
}
const fieldOf=(fields:readonly SourceField[],id:string)=>{const f=fields.find(x=>x.field_id===id);if(!f)throw Error("Chọn trường có trong lớp.");return f};
export function calculationUpdates(rows:readonly FeatureRow[],fields:readonly SourceField[],target:string,formula:string,mode:CalculationMode):AttributeUpdate[]{
 const plan=planFieldCalculation(fields,target,rows.map(r=>({feature_id:r.id,attributes:asText(r.attributes,fields)})),formula,mode);
 return updatesFrom(rows,fieldOf(fields,target),new Map(plan.map(p=>[p.feature_id,p.value])));
}
/** Many-to-one join of a pasted or opened table into one existing field; blank and unknown keys are skipped. */
export function joinUpdates(rows:readonly FeatureRow[],fields:readonly SourceField[],localKey:string,target:string,text:string,keyColumn:string,valueColumn:string){
 const f=fieldOf(fields,target);
 if(!localKey)throw Error("Chọn trường khóa của lớp.");
 const table=joinTable(text),{map}=joinLookup(table.body,table.header.indexOf(keyColumn),table.header.indexOf(valueColumn));
 const next=new Map<string,unknown>();
 for(const r of rows){const key=joinKeyOf(r.attributes[localKey]),raw=key===null?undefined:map.get(key);if(raw!==undefined)next.set(r.id,attributeValue(f,raw,raw===""&&f.nullable))}
 return {updates:updatesFrom(rows,f,next),unmatched:rows.length-next.size};
}
export function statistics(rows:readonly FeatureRow[],fields:readonly SourceField[],field:string,group:string){
 const f=fieldOf(fields,field);
 return summarizeAttributes(rows.map(r=>({feature_id:r.id,attributes:asText(r.attributes,fields)})),field,group,f.type==="integer"||f.type==="decimal");
}
