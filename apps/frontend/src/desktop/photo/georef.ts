import type {GeorefGcp,GeorefHeight,GeorefPriorSource,GeorefRequest,PhotoGcpDraft} from "../../platform/desktop";
import {VN2000_ZONES} from "../photoSurveyBook";

const MERIDIANS:Record<number,number>={5896:102,5897:105,5898:108,5899:107.75,9205:103,9206:104,9207:104.5,9208:104.75,9209:105.5,9210:105.75,9211:106,9212:106.25,9213:106.5,9214:107,9215:107.25,9216:107.5,9217:108.25,9218:108.5};
const dms=(deg:number)=>Math.trunc(deg)+"°"+(deg%1?String(Math.round(deg%1*60)).padStart(2,"0")+"'":"");
/** Survey CRS offered for GCPs and outputs; geographic ones are GCP-only. */
export const SURVEY_CRS:{epsg:number;label:string;geographic?:boolean}[]=[
 ...VN2000_ZONES.map(epsg=>({epsg,label:"VN-2000 "+(epsg===3405?"/ UTM 48N":epsg===3406?"/ UTM 49N":"TM-3 KTT "+dms(MERIDIANS[epsg]))})),
 {epsg:32648,label:"WGS 84 / UTM 48N"},{epsg:32649,label:"WGS 84 / UTM 49N"},
 {epsg:4756,label:"VN-2000 địa lý (độ)",geographic:true},{epsg:4326,label:"WGS 84 địa lý (độ)",geographic:true},
];
export const isGeographic=(epsg:number)=>epsg===4326||epsg===4756;
export const INTRINSICS=["f","cx","cy","k1","k2","k3","p1","p2"] as const;
/** Draft marks with complete coordinates and sigma; the rest are reported by id. */
export function draftGcps(marks:PhotoGcpDraft["marks"]):{gcps:GeorefGcp[];incomplete:string[]}{
 const gcps:GeorefGcp[]=[],incomplete:string[]=[];
 for(const m of marks){
  const [x,y,z]=m.target;
  if(x===null||y===null||z===null||![x,y,z].every(Number.isFinite)||m.sigma_m===null||!(m.sigma_m>0)){incomplete.push(m.id);continue;}
  gcps.push({id:m.id,role:m.role,target:[x,y,z],sigma_xy_m:m.sigma_m,sigma_z_m:m.sigma_m,marks:m.images.map(i=>({view_id:i.view_id,pixel:i.pixel,sigma_px:i.sigma_px}))});
 }
 return {gcps,incomplete};
}
export type GeorefForm={gcpEpsg:number;gcpHeight:GeorefHeight;outEpsg:number;outHeight:GeorefHeight;free:boolean[];priorSource:GeorefPriorSource;metadataHeight:GeorefHeight|"auto";tieSigma:number;iterations:number;maxPoints:number;geoid:string|null};
export const defaultForm=(gcpEpsg=5897):GeorefForm=>({gcpEpsg,gcpHeight:"orthometric",outEpsg:isGeographic(gcpEpsg)?5897:gcpEpsg,outHeight:"orthometric",free:[true,true,true,false,false,false,false,false],priorSource:"metadata",metadataHeight:"auto",tieSigma:1,iterations:30,maxPoints:200000,geoid:null});
export function georefRequest(form:GeorefForm,gcps:GeorefGcp[]):GeorefRequest{
 if(isGeographic(form.outEpsg))throw Error("Hệ tọa độ đầu ra phải là hệ phẳng (VN-2000 hoặc UTM).");
 if(form.free.length!==INTRINSICS.length)throw Error("Danh sách tham số camera không hợp lệ.");
 if(!(form.tieSigma>=0.05&&form.tieSigma<=20)||!Number.isInteger(form.iterations)||form.iterations<1||form.iterations>100||!Number.isInteger(form.maxPoints)||form.maxPoints<1000||form.maxPoints>2000000)
  throw Error("Kiểm tra sai số đo ảnh (0,05–20 px), số vòng lặp (1–100) và số điểm (1.000–2.000.000).");
 return {
  settings:{gcp_crs:{epsg:form.gcpEpsg,height:form.gcpHeight},output_crs:{epsg:form.outEpsg,height:form.outHeight},free:form.free,camera_priors:form.priorSource!=="none",tie_sigma_px:form.tieSigma,max_iterations:form.iterations,max_points:form.maxPoints},
  gcps,prior_source:form.priorSource,metadata_height:form.metadataHeight==="auto"?null:form.metadataHeight,geoid_sha256:form.geoid,
 };
}
const WARNINGS:Record<string,string>={
 OUTPUT_DATUM_SHIFT_EPSG_6960:"Đầu ra khác datum với GCP: dùng phép chuyển EPSG:6960 (~1 m), không đạt cấp đo đạc.",
 CHECK_DATUM_SHIFT_EPSG_6960:"Điểm kiểm tra khác datum với khung tính: sai số gồm cả phép chuyển EPSG:6960 (~1 m).",
 MODEL_DISTORTION_OPENCV:"Đã ước lượng méo ảnh: mô hình xuất ở dạng OPENCV, sản phẩm cần khử méo lại.",
};
export function explainWarning(w:string){
 const [code,count]=w.split(":");
 if(code==="CAMERA_Z_PRIOR_DROPPED")return count+" camera bỏ ràng buộc cao độ vì khác loại độ cao và chưa có lưới geoid.";
 return WARNINGS[code]??w;
}
export const metres=(v:number|null|undefined,digits=3)=>v===null||v===undefined||!Number.isFinite(v)?"—":v.toFixed(digits);
export const supportedGcpCrs=(epsg:string)=>SURVEY_CRS.some(c=>String(c.epsg)===epsg)||/^(326|327)(0[1-9]|[1-5]\d|60)$/.test(epsg);
