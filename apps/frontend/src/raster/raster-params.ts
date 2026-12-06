import type {Geometry,Position} from "geojson";
import {DISPLAY_CRS} from "../crs-display";

/** Target CRS choices: every EPSG display CRS (VN-2000 UTM and TM-3 included) plus VN-2000 geographic.
 *  Only transverse Mercator grids are metric: a Web Mercator metre is about 7% off the ground in Vietnam. */
export const TARGET_CRS:{epsg:number;name:string;metric:boolean}[]=[
 ...DISPLAY_CRS.filter(c=>c.epsg).map(c=>({epsg:c.epsg!,name:"EPSG:"+c.epsg+" · "+c.name,metric:c.kind==="tm"})),
 {epsg:4756,name:"EPSG:4756 · VN-2000 (kinh độ, vĩ độ)",metric:false},
];
export const RESAMPLING:[string,string][]=[["bilinear","Bilinear · cao độ, ảnh liên tục"],["near","Nearest · dữ liệu phân loại"],["cubic","Cubic"],["cubicspline","Cubic spline"],["lanczos","Lanczos"],["average","Average · khi giảm độ phân giải"],["mode","Mode · phân loại khi giảm độ phân giải"]];

/** "lon, lat" text as a WGS84 pair, or null. */
export function parseLonLat(text:string):[number,number]|null{
 const v=text.split(/[\s,;]+/).filter(Boolean).map(Number);
 return v.length===2&&v.every(Number.isFinite)&&Math.abs(v[0]!)<=180&&Math.abs(v[1]!)<=90?[v[0]!,v[1]!]:null;
}
/** Reclassification table, one "min max value" row per line (min ≤ x < max), 1–64 rows. */
export function parseClasses(text:string):[number,number,number][]|null{
 const rows=text.split(/\r?\n/).map(l=>l.trim()).filter(Boolean).map(l=>l.split(/[\s,;]+/).map(Number));
 return rows.length>=1&&rows.length<=64&&rows.every(r=>r.length===3&&r.every(Number.isFinite)&&r[0]!<r[1]!)?rows as [number,number,number][]:null;
}
type VectorRow={layer:{id:string};geometry?:Geometry|null;feature?:{attributes?:Record<string,unknown>|null}};
/** A finite attribute value; decimal attributes arrive as strings. */
function numeric(v:unknown):number|null{
 const n=typeof v==="number"?v:typeof v==="string"&&v.trim()!==""?Number(v):NaN;
 return Number.isFinite(n)?n:null;
}
/** WGS84 [lon, lat, z] samples from a layer's points; z from `field`, else the point's third coordinate. */
export function pointSamples(rows:VectorRow[],layer:string,field:string):[number,number,number][]{
 const out:[number,number,number][]=[];
 for(const r of rows){
  if(r.layer.id!==layer||!r.geometry)continue;
  const points:Position[]=r.geometry.type==="Point"?[r.geometry.coordinates]:r.geometry.type==="MultiPoint"?r.geometry.coordinates:[];
  for(const p of points){const z=numeric(field?r.feature?.attributes?.[field]:p[2]);if(z!==null)out.push([p[0]!,p[1]!,z])}
 }
 return out;
}
/** GeoJSON features of a layer for rasterize; only the burn field is sent, as a number. */
export function layerFeatures(rows:VectorRow[],layer:string,field:string){
 return rows.filter(r=>r.layer.id===layer&&r.geometry).map(r=>({type:"Feature",geometry:r.geometry,properties:field?{[field]:numeric(r.feature?.attributes?.[field])}:{}}));
}
export type ParamInput={method:string;sun:[number,number];epsg:number;resampling:string;observer:string;heights:[number,number];maxDistance:number;pour:string;snap:number;cut:"level"|"dem";level:number;deadband:number;classes:string;pixel:number;algorithm:"idw"|"tin";power:number;allTouched:boolean;field:string;points:[number,number,number][];features:unknown[]};
const finite=(...v:number[])=>v.every(Number.isFinite);
/** Worker `params` for a stored method, or null when it takes none. Throws a user message when invalid. */
export function storeParams(s:ParamInput):Record<string,unknown>|null{
 switch(s.method){
  case "hillshade":if(!finite(...s.sun)||s.sun[0]<0||s.sun[0]>360||s.sun[1]<0||s.sun[1]>90)throw Error("Phương vị 0–360°, góc cao 0–90°.");return {azimuth:s.sun[0],altitude:s.sun[1]};
  case "reproject":if(!TARGET_CRS.some(c=>c.epsg===s.epsg)||!RESAMPLING.some(([k])=>k===s.resampling))throw Error("Chọn hệ tọa độ đích và thuật toán lấy mẫu.");return {epsg:s.epsg,resampling:s.resampling};
  case "viewshed":{const o=parseLonLat(s.observer);if(!o)throw Error("Nhập vị trí quan sát: kinh độ, vĩ độ.");if(!finite(...s.heights,s.maxDistance)||s.heights.some(h=>h<0)||s.maxDistance<0)throw Error("Chiều cao và bán kính phải ≥ 0.");return {observer:o,observer_height:s.heights[0],target_height:s.heights[1],max_distance:s.maxDistance}}
  case "watershed":{if(!s.pour.trim())return null;const p=parseLonLat(s.pour);if(!p)throw Error("Điểm cửa xả: kinh độ, vĩ độ.");return {pour_point:p,snap_cells:s.snap}}
  case "cut_fill":if(!finite(s.deadband)||s.deadband<0||(s.cut==="level"&&!finite(s.level)))throw Error("Cao độ thiết kế và ngưỡng bỏ qua không hợp lệ.");return s.cut==="dem"?(s.deadband>0?{deadband_m:s.deadband}:null):{level:s.level,deadband_m:s.deadband};
  case "reclassify":{const c=parseClasses(s.classes);if(!c)throw Error("Bảng phân loại: mỗi dòng “từ đến giá_trị”, từ < đến, 1–64 dòng.");return {classes:c}}
  case "rasterize":if(!s.features.length)throw Error("Lớp vector chưa có đối tượng đã tải.");if(!(s.pixel>0))throw Error("Kích thước pixel phải dương.");return {epsg:s.epsg,pixel_size:s.pixel,features:s.features,all_touched:s.allTouched,...(s.field?{field:s.field}:{})};
  case "interpolate":if(s.points.length<3)throw Error("Cần ít nhất 3 điểm có cao độ.");if(!(s.pixel>0))throw Error("Kích thước pixel phải dương.");return {epsg:s.epsg,pixel_size:s.pixel,algorithm:s.algorithm,points:s.points,...(s.algorithm==="idw"?{power:s.power}:{})};
  default:return null;
 }
}
const lonlat=(p:unknown)=>Array.isArray(p)&&p.length===2&&p.every(x=>Number.isFinite(x))&&Math.abs(p[0] as number)<=180&&Math.abs(p[1] as number)<=90;
type GeoFeature={geometry?:{type?:unknown;coordinates?:unknown}|null}|null;
/** Shape check of a worker GeoJSON report: WGS84 lines or polygons, at most 10,000 features. */
export function vectorReport(g:unknown,type:"LineString"|"Polygon"):boolean{
 const fc=g as {type?:unknown;features?:unknown}|null;
 if(!fc||fc.type!=="FeatureCollection"||!Array.isArray(fc.features)||fc.features.length>10000)return false;
 return (fc.features as GeoFeature[]).every(f=>{const c=f?.geometry?.coordinates;return f?.geometry?.type===type&&Array.isArray(c)&&(type==="LineString"?c.length>=2&&c.every(lonlat):c.length>=1&&c.every(r=>Array.isArray(r)&&r.length>=4&&r.every(lonlat)))});
}
type Sample={distance_m?:unknown;lon?:unknown;lat?:unknown;elevation_m?:unknown}|null;
/** Shape check of an elevation profile: ordered chainages, WGS84 positions, metres or null. */
export function profileReport(r:unknown):boolean{
 const v=r as {points?:unknown;length_m?:unknown}|null;
 if(!v||!Array.isArray(v.points)||!Number.isFinite(v.length_m))return false;
 const pts=v.points as Sample[];
 return pts.length>=2&&pts.length<=10001&&pts.every((p,i)=>Number.isFinite(p?.distance_m)&&(i===0||(p!.distance_m as number)>=(pts[i-1]!.distance_m as number))&&lonlat([p!.lon,p!.lat])&&(p!.elevation_m===null||Number.isFinite(p!.elevation_m)));
}
