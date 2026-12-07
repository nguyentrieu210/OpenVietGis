/**
 * Read-only cross-engine reference contract: a CAD drawing shown in GIS, a GIS layer or
 * raster shown in CAD. Pure and host-neutral: no fetch, tokens or storage. Hosts build a
 * reference from canonical server/IPC records (spatial-catalog Layer, CAD document version,
 * raster layer); consumers re-check it before every render. Anything unproven fails closed.
 * Authorization is still enforced by the server/host; this only refuses to show what the
 * records do not authorize.
 */
import type {ProjectScope} from "./session.ts";
import type {DrawingUnit,Point2} from "./cad-georeference.ts";

export type ReferenceKind="gis-vector"|"cad-drawing"|"raster-image";
/** render: may be drawn read-only in the other engine. identify: attributes/entity info on pick.
 * handle-link: CAD handle ↔ reference feature mapping. measure: a projected metre CRS other
 * than Web Mercator is available for engineering measurement. */
export type ReferenceCapability="render"|"identify"|"handle-link"|"measure";
export type ReferenceRejection="denied"|"stale"|"scope"|"retired"|"not_ready"|"unsupported_crs"|"unsupported_format"|"missing_placement"|"invalid";
export type ReferenceCrs=Readonly<{code:number;unit:"metre"|"degree"}>;
/** Server-reviewed similarity placement (ovg_core::cad_placement "similarity-grid-2d-v1").
 * The display grid is always EPSG:3857; nativeCrs is the surveyed grid when one was reviewed. */
export type CadPlacement=Readonly<{algorithm:"similarity-grid-2d-v1";displayCrs:3857;nativeCrs:number|null;units:DrawingUnit;originMetres:Point2;translation:Point2;scale:number;rotationRadians:number;rmseMetres:number;maxResidualMetres:number;surveyGrade:false}>;
export type SpatialReference=Readonly<{
 kind:ReferenceKind;
 /** Stable identity of this source revision; a new revision is a new key. */
 key:string;
 scope:ProjectScope;
 name:string;
 source:Readonly<{id:string;layerId?:string;version?:number}>;
 revision:Readonly<{content:string;schema?:string;sha256?:string}>;
 /** CRS of the authoritative data (CAD: the reviewed grid). */
 crs:ReferenceCrs;
 units:DrawingUnit|"metre"|"degree";
 placement:CadPlacement|null;
 access:Readonly<{read:true;export:boolean}>;
 capabilities:readonly ReferenceCapability[];
 readOnly:true;
}>;
export type ReferenceResult={ok:true;reference:SpatialReference}|{ok:false;reason:ReferenceRejection};

/** Structural subset of the canonical spatial-catalog Layer (contracts/openapi/spatial-catalog-api.yaml). */
export type GisLayerRecord=Readonly<{id:string;name:string;organization_id:string;project_id:string;source_id:string;lifecycle:string;layer_revision:number;
 source:Readonly<{id:string;lifecycle:string;validation_state:string;stored_crs:Readonly<{code:number;unit:string}>|null;content_revision:string;schema_revision:string}>;
 capabilities:readonly Readonly<{name:string;available:boolean;actor_authorized:boolean}>[]}>;
/** A CAD document version as returned by the CAD vault / Desktop asset store. */
export type CadDocumentRecord=Readonly<{id:string;filename:string;format:string;version:number;sha256:string;byte_size:number}>;
/** A stored raster layer (XYZ tiles in EPSG:3857, bounds in EPSG:4326 lon/lat). */
export type RasterRecord=Readonly<{id:string;name:string;epsg:number;bounds:readonly number[];maxzoom:number;created_at:string;byte_size:number}>;

const MAX_NAME=200;
// VN-2000 grids and the UTM 48N/49N zones ovg_core::crs supports natively.
const PROJECTED_METRE=new Set([5899,3405,3406,32648,32649]);
const KNOWN_CRS=new Map<number,"metre"|"degree">([[4326,"degree"],[4756,"degree"],[3857,"metre"],...[...PROJECTED_METRE].map(c=>[c,"metre"] as [number,"metre"])]);
const UNITS:readonly DrawingUnit[]=["meter","centimeter","millimeter"];
const fail=(reason:ReferenceRejection):ReferenceResult=>({ok:false,reason});
const text=(v:unknown,max=128):v is string=>typeof v==="string"&&v.trim().length>0&&v.length<=max&&!/[\x00-\x1f]/.test(v);
const finite=(v:unknown):v is number=>typeof v==="number"&&Number.isFinite(v);
const point=(v:unknown):v is Point2=>Array.isArray(v)&&v.length===2&&v.every(n=>finite(n)&&Math.abs(n)<=1e9);
const sameScope=(scope:ProjectScope,org:unknown,project:unknown)=>org===scope.organizationId&&project===scope.projectId;
const freeze=(r:SpatialReference)=>Object.freeze({...r,capabilities:Object.freeze([...r.capabilities])}) as SpatialReference;
const allowed=(caps:GisLayerRecord["capabilities"],name:string)=>caps.some(c=>c.name===name&&c.available===true&&c.actor_authorized===true);
/** Engineering measurement only in a projected metre grid; never Web Mercator. */
export function measurementCrs(crs:ReferenceCrs|null):number|null{return crs&&crs.unit==="metre"&&PROJECTED_METRE.has(crs.code)?crs.code:null}

export function gisLayerReference(scope:ProjectScope,layer:GisLayerRecord):ReferenceResult{
 if(!layer||!text(layer.id)||!text(layer.source_id)||!layer.source||layer.source.id!==layer.source_id||!Array.isArray(layer.capabilities))return fail("invalid");
 if(!sameScope(scope,layer.organization_id,layer.project_id))return fail("scope");
 if(layer.lifecycle!=="active"||layer.source.lifecycle!=="active")return fail("retired");
 if(layer.source.validation_state!=="ready")return fail("not_ready");
 if(!allowed(layer.capabilities,"render")||!allowed(layer.capabilities,"feature_read"))return fail("denied");
 const code=layer.source.stored_crs?.code,unit=code===undefined?undefined:KNOWN_CRS.get(code);
 if(code===undefined||!unit||layer.source.stored_crs?.unit!==unit)return fail("unsupported_crs");
 if(!text(layer.source.content_revision)||!text(layer.source.schema_revision)||!Number.isSafeInteger(layer.layer_revision))return fail("invalid");
 const crs={code,unit};
 return {ok:true,reference:freeze({kind:"gis-vector",key:["gis",layer.id,layer.layer_revision,layer.source.content_revision,layer.source.schema_revision].join(":"),scope,name:text(layer.name,MAX_NAME)?layer.name:layer.id,
  source:{id:layer.source_id,layerId:layer.id},revision:{content:layer.source.content_revision,schema:layer.source.schema_revision},crs,units:unit,placement:null,
  access:{read:true,export:allowed(layer.capabilities,"export")},capabilities:["render","identify",...(measurementCrs(crs)?["measure" as const]:[])],readOnly:true})};
}

/** Parses the server placement metadata (Rust Placement::metadata). Returns null when unproven. */
export function parseCadPlacement(raw:unknown,document?:{id:string;version:number}):CadPlacement|null{
 if(!raw||typeof raw!=="object")return null;
 const m=raw as Record<string,unknown>,native=m.native_reference as Record<string,unknown>|undefined;
 if(m.algorithm!=="similarity-grid-2d-v1"||m.crs_code!==3857||m.survey_grade!==false||!UNITS.includes(m.units as DrawingUnit))return null;
 if(document&&(m.cad_document_id!==document.id||m.cad_document_version!==document.version))return null;
 if(!point(m.origin_m)||!point(m.translation)||!finite(m.scale)||m.scale<=0||Math.abs((m.scale as number)-1)>.2||!finite(m.rotation_radians)||!finite(m.rmse_grid_m)||!finite(m.max_residual_grid_m)||(m.max_residual_grid_m as number)<0)return null;
 let nativeCrs:number|null=null;
 if(native!==undefined){if(!native||typeof native!=="object"||native.algorithm!=="similarity-grid-2d-v1"||typeof native.crs_code!=="number"||!PROJECTED_METRE.has(native.crs_code)||native.units!==m.units)return null;nativeCrs=native.crs_code}
 return Object.freeze({algorithm:"similarity-grid-2d-v1",displayCrs:3857,nativeCrs,units:m.units as DrawingUnit,originMetres:Object.freeze([...m.origin_m as Point2]) as unknown as Point2,translation:Object.freeze([...m.translation as Point2]) as unknown as Point2,
  scale:m.scale as number,rotationRadians:m.rotation_radians as number,rmseMetres:m.rmse_grid_m as number,maxResidualMetres:m.max_residual_grid_m as number,surveyGrade:false});
}

export function cadDrawingReference(scope:ProjectScope,doc:CadDocumentRecord,placementRaw:unknown,access:{read:boolean}):ReferenceResult{
 if(!access?.read)return fail("denied");
 if(!doc||!text(doc.id,64)||!text(doc.filename,MAX_NAME)||!Number.isSafeInteger(doc.version)||doc.version<1||doc.version>20||typeof doc.sha256!=="string"||!/^[a-f0-9]{64}$/.test(doc.sha256)||!Number.isSafeInteger(doc.byte_size)||doc.byte_size<1)return fail("invalid");
 // The original DWG stays in the vault; only DXF has a reviewed native reader.
 if(doc.format!=="dxf")return fail("unsupported_format");
 const placement=parseCadPlacement(placementRaw,{id:doc.id,version:doc.version});
 if(!placement)return fail("missing_placement");
 const crs:ReferenceCrs=placement.nativeCrs?{code:placement.nativeCrs,unit:"metre"}:{code:3857,unit:"metre"};
 return {ok:true,reference:freeze({kind:"cad-drawing",key:["cad",doc.id,doc.version,doc.sha256].join(":"),scope,name:doc.filename,source:{id:doc.id,version:doc.version},
  revision:{content:String(doc.version),sha256:doc.sha256},crs,units:placement.units,placement,access:{read:true,export:false},
  capabilities:["render","identify","handle-link",...(measurementCrs(crs)?["measure" as const]:[])],readOnly:true})};
}

export function rasterReference(scope:ProjectScope,raster:RasterRecord,access:{read:boolean}):ReferenceResult{
 if(!access?.read)return fail("denied");
 if(!raster||!text(raster.id,64)||!text(raster.created_at,64)||!Number.isSafeInteger(raster.byte_size)||raster.byte_size<1)return fail("invalid");
 const b=raster.bounds;
 if(!Array.isArray(b)||b.length!==4||!b.every(finite)||b[0]!<-180||b[2]!>180||b[1]!<-85.05112878||b[3]!>85.05112878||b[0]!>=b[2]!||b[1]!>=b[3]!)return fail("invalid");
 if(!Number.isInteger(raster.maxzoom)||raster.maxzoom<0||raster.maxzoom>24)return fail("invalid");
 const unit=KNOWN_CRS.get(raster.epsg);if(!unit)return fail("unsupported_crs");
 const crs={code:raster.epsg,unit};
 // Raster layers are immutable products; creation time + size pin the revision.
 return {ok:true,reference:freeze({kind:"raster-image",key:["raster",raster.id,raster.created_at,raster.byte_size].join(":"),scope,name:text(raster.name,MAX_NAME)?raster.name:raster.id,source:{id:raster.id},
  revision:{content:raster.created_at+":"+raster.byte_size},crs,units:unit,placement:null,access:{read:true,export:false},capabilities:["render",...(measurementCrs(crs)?["measure" as const]:[])],readOnly:true})};
}

/** Re-check before each render/refresh: same project, capability still present, revision current. */
export function checkReference(ref:SpatialReference,scope:ProjectScope,capability:ReferenceCapability,current?:SpatialReference|null):{ok:true}|{ok:false;reason:ReferenceRejection}{
 if(!ref||ref.readOnly!==true)return {ok:false,reason:"invalid"};
 if(ref.scope.accountId!==scope.accountId||ref.scope.organizationId!==scope.organizationId||ref.scope.projectId!==scope.projectId)return {ok:false,reason:"scope"};
 if(!ref.capabilities.includes(capability))return {ok:false,reason:capability==="measure"?"unsupported_crs":"denied"};
 if(current===null)return {ok:false,reason:"denied"};
 if(current&&(current.key!==ref.key||current.kind!==ref.kind))return {ok:false,reason:"stale"};
 return {ok:true};
}

const UNIT_METRES:Record<DrawingUnit,number>={meter:1,centimeter:.01,millimeter:.001};
/** Drawing units → EPSG:3857 display grid. Same parameters and formula as
 * ovg_core::cad_placement::Placement::project: q = T + R·scale·(p·unit − origin_m). Display only. */
export function cadToDisplay(p:CadPlacement,q:Point2):Point2{
 if(!point(q))throw Error("Invalid CAD point");
 const u=UNIT_METRES[p.units],x=(q[0]*u-p.originMetres[0])*p.scale,y=(q[1]*u-p.originMetres[1])*p.scale,c=Math.cos(p.rotationRadians),s=Math.sin(p.rotationRadians);
 const r:Point2=[p.translation[0]+c*x-s*y,p.translation[1]+s*x+c*y];if(!point(r))throw Error("Invalid display point");return r;
}
/** EPSG:3857 display grid → drawing units; inverse as in Placement::local_point. No writeback. */
export function displayToCad(p:CadPlacement,q:Point2):Point2{
 if(!point(q))throw Error("Invalid display point");
 const u=UNIT_METRES[p.units],x=q[0]-p.translation[0],y=q[1]-p.translation[1],c=Math.cos(p.rotationRadians),s=Math.sin(p.rotationRadians);
 const r:Point2=[(p.originMetres[0]+(c*x+s*y)/p.scale)/u,(p.originMetres[1]+(-s*x+c*y)/p.scale)/u];if(!point(r))throw Error("Invalid CAD point");return r;
}
