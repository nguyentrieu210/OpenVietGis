/**
 * SPEC 102: a stored DXF version shown read-only on the GIS map. Validates the reference route
 * response against the canonical contract and converts its EPSG:3857 features to lon/lat.
 * Pure: no fetch, React or map. Anything unproven fails closed with a typed reason.
 */
import type {Feature,FeatureCollection,Geometry,Position} from "geojson";
import type {ProjectScope} from "@openvietgis/spatial-workspace/session";
import {cadDrawingReference,type ReferenceRejection,type SpatialReference} from "@openvietgis/spatial-workspace/spatial-reference";
import {geographic3857,WEB_WORLD} from "@openvietgis/spatial-workspace/terrain";
import type {CadFileVersion} from "./CadEditorPanel.tsx";

export type CadReferenceProps={handle:string;cad_layer:string;cad_entity:string;reference_key:string};
export type CadReferenceLayer={reference:SpatialReference;collection:FeatureCollection;loss:{unsupported:number;dropped:number;family:string|null;partial:boolean};featureCount:number};

const MAX_FEATURES=10_000,MAX_POSITIONS=200_000;
const rec=(v:unknown)=>v&&typeof v==="object"&&!Array.isArray(v)?v as Record<string,unknown>:null;
const n=(v:unknown)=>typeof v==="number"&&Number.isFinite(v)&&v>=0?v:0;
// The loss report maps entity kind or family → count (cad_import.rs).
const count=(v:unknown)=>v&&typeof v==="object"&&!Array.isArray(v)?Object.values(v).reduce((s:number,x)=>s+n(x),0):n(v);
const short=(v:unknown,max:number):v is string=>typeof v==="string"&&v.length<=max;

export function cadReferenceEndpoint(org:string,pid:string,doc:{id:string;version:number}):string{
 const e=encodeURIComponent;
 return "/organizations/"+e(org)+"/projects/"+e(pid)+"/cad/documents/"+e(doc.id)+"/versions/"+e(String(doc.version))+"/reference";
}

export function parseCadReference(raw:unknown,scope:ProjectScope,doc:CadFileVersion):{ok:true;layer:CadReferenceLayer}|{ok:false;reason:ReferenceRejection}{
 const r=rec(raw);
 if(!r||r.ok!==true||r.read_only!==true||r.crs_code!==3857||r.survey_grade!==false)return {ok:false,reason:"invalid"};
 if(r.document_id!==doc.id||r.version!==doc.version)return {ok:false,reason:"scope"};
 if(r.sha256!==doc.sha256)return {ok:false,reason:"stale"};
 const checked=cadDrawingReference(scope,doc,r.placement,{read:true});
 if(!checked.ok)return checked;
 const reference=checked.reference,rows=r.features;
 if(!Array.isArray(rows)||rows.length>MAX_FEATURES)return {ok:false,reason:"invalid"};
 let positions=0;
 const pos=(p:unknown):Position=>{
  if(!Array.isArray(p)||p.length!==2||!p.every(n=>typeof n==="number"&&Number.isFinite(n)&&Math.abs(n)<=WEB_WORLD)||++positions>MAX_POSITIONS)throw Error("invalid");
  return geographic3857(p[0],p[1]);
 };
 const geometry=(g:Record<string,unknown>|null):Geometry=>{
  const c=g?.coordinates;
  if(g?.type==="Point")return {type:"Point",coordinates:pos(c)};
  if(g?.type==="LineString"&&Array.isArray(c)&&c.length>=2)return {type:"LineString",coordinates:c.map(pos)};
  if(g?.type==="Polygon"&&Array.isArray(c)&&c.length>0&&c.every(ring=>Array.isArray(ring)&&ring.length>=4))return {type:"Polygon",coordinates:c.map((ring:unknown[])=>ring.map(pos))};
  throw Error("invalid");
 };
 const features:Feature<Geometry,CadReferenceProps>[]=[];
 try{
  for(const row of rows){const f=rec(row);
   if(!f||typeof f.handle!=="string"||!/^[0-9A-F]{1,32}$/.test(f.handle)||!short(f.layer,255)||!short(f.entity,64))return {ok:false,reason:"invalid"};
   features.push({type:"Feature",geometry:geometry(rec(f.geometry)),properties:{handle:f.handle,cad_layer:f.layer,cad_entity:f.entity,reference_key:reference.key}});
  }
 }catch{return {ok:false,reason:"invalid"}}
 const loss=rec(r.loss_report);
 return {ok:true,layer:{reference,collection:{type:"FeatureCollection",features},
  loss:{unsupported:count(loss?.unsupported_entities),dropped:count(loss?.dropped_secondary_families),family:typeof r.published_family==="string"?r.published_family:null,partial:loss?.requires_acknowledgement===true},featureCount:features.length}};
}

/** A 409 is a changed/unverifiable source unless the server says the placement is missing; a 422 is a
 * format refusal only without a code (DWG) or for the native-profile code, otherwise invalid input. */
export function rejectionFromStatus(status:number,code?:string):ReferenceRejection{
 return code==="CAD_PLACEMENT_REQUIRED"?"missing_placement":status===401||status===403?"denied":status===404?"scope":status===409?"stale":status===422?(!code||code==="CAD_NATIVE_UNSUPPORTED"?"unsupported_format":"invalid"):"invalid";
}

const MESSAGES:Record<ReferenceRejection,string>={
 denied:"Không có quyền xem bản vẽ này. Tài khoản GIS giới hạn phạm vi không mở được tệp CAD.",
 stale:"Phiên bản bản vẽ đã thay đổi. Làm mới tham chiếu.",
 scope:"Bản vẽ không thuộc dự án này hoặc không còn tồn tại.",
 retired:"Nguồn dữ liệu đã ngừng sử dụng.",
 not_ready:"Nguồn dữ liệu chưa sẵn sàng.",
 unsupported_crs:"Hệ tọa độ không được hỗ trợ cho tham chiếu này.",
 unsupported_format:"Chỉ hỗ trợ DXF 2D đã lưu; bản gốc giữ nguyên.",
 missing_placement:"Phiên bản này chưa có định vị đã duyệt. Định vị bản vẽ trước.",
 invalid:"Phản hồi tham chiếu CAD không hợp lệ; không hiển thị kết quả một phần.",
};
export function referenceMessage(reason:ReferenceRejection):string{return MESSAGES[reason]}
