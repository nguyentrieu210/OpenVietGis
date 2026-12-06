import {DISPLAY_CRS,projectForDisplay,type DisplayCrs} from "../crs-display";
export type Gcp=[number,number,number,number];
export type GeorefPreview={mode:"inspect"|"solve";persisted:false;width:number;height:number;bands:number;source_sha256:string;png:string};
export type GeorefWarpMethod="none"|"nearest"|"bilinear";
export type GeorefModel="affine"|"poly2"|"poly3"|"tps";
/** Fewest GCPs per model: the unknowns per axis of each polynomial; a spline interpolates any 3+. */
export const GEOREF_MODELS:{id:GeorefModel;label:string;min:number}[]=[{id:"affine",label:"Affine (bậc 1)",min:3},{id:"poly2",label:"Đa thức bậc 2",min:6},{id:"poly3",label:"Đa thức bậc 3",min:10},{id:"tps",label:"Thin plate spline",min:3}];
/** Target CRS the browser can also project to, for map picking and footprint checks. */
export const GEOREF_CRS=DISPLAY_CRS.filter(c=>c.epsg!==undefined);
export type GeorefWarp={method:Exclude<GeorefWarpMethod,"none">;width:number;height:number;transform:number[]};
export type GeorefResult=GeorefPreview&{mode:"solve";epsg:number;model:GeorefModel;transform:number[]|null;corners:[number,number][];residuals:number[];pixel_residuals:number[];rms:number;pixel_rms:number;redundant:boolean;sha256:string;byte_size:number;tiff:string;warp?:GeorefWarp};
const WORLD=20037508.342789244;
const domain=(c:DisplayCrs)=>c.kind==="geographic"?[180,85.05112878]:c.kind==="mercator"?[WORLD,WORLD]:[1e8,1e8];
const crsOf=(epsg:number)=>GEOREF_CRS.find(c=>c.epsg===epsg);
const minimum=(model:GeorefModel)=>GEOREF_MODELS.find(m=>m.id===model)?.min;
const finite=(x:unknown):x is number=>typeof x==="number"&&Number.isFinite(x);
const integer=(x:unknown):x is number=>finite(x)&&Number.isSafeInteger(x);
const digest=(s:unknown)=>typeof s==="string"&&/^[a-f0-9]{64}$/.test(s);
export function validatePreview(raw:unknown,sha:string):GeorefPreview{
 const p=raw as GeorefPreview;
 if(!p||p.persisted!==false||!["inspect","solve"].includes(p.mode)||p.source_sha256!==sha||!digest(sha)||!integer(p.width)||!integer(p.height)||p.width<2||p.height<2||p.width*p.height>2_000_000||!integer(p.bands)||p.bands<1||p.bands>16||typeof p.png!=="string"||p.png.length>2_000_000||!p.png.startsWith("iVBORw0KGgo"))throw Error("Ảnh xem trước không khớp tệp nguồn.");
 return p;
}
export function validateGcps(points:Gcp[],p:GeorefPreview,epsg:number,model:GeorefModel="affine"){
 const c=crsOf(epsg),min=minimum(model)??3,[bx,by]=c?domain(c):[0,0];
 if(!c||points.length<min||points.length>32||points.some(g=>g.length!==4||!g.every(finite)||g[0]<0||g[0]>p.width||g[1]<0||g[1]>p.height||Math.abs(g[2])>bx!||Math.abs(g[3])>by!)||new Set(points.map(g=>JSON.stringify(g.slice(0,2)))).size!==points.length)throw Error(`Cần ${min}–32 GCP duy nhất, trong ảnh và miền CRS.`);
 return points;
}
/** Verify the declared affine, footprint and point residuals against the submitted GCPs. */
function checkAffine(v:GeorefResult,points:Gcp[],crs:DisplayCrs){
 const [x0,a,b,y0,c,d]=v.transform as [number,number,number,number,number,number];
 const scale=Math.max(Math.abs(a),Math.abs(b),Math.abs(c),Math.abs(d));
 const det=a*d-b*c;
 if(scale===0||!Number.isFinite(det)||Math.abs(det)/(scale*scale)<1e-8)throw Error("Ma trận affine suy biến.");
 const native=(x:number,y:number):[number,number]=>[x0+a*x+b*y,y0+c*x+d*y];
 const bound=domain(crs);
 const geographic=(x:number,y:number):[number,number]=>v.epsg===4326?[x,y]:[x/6378137*180/Math.PI,(2*Math.atan(Math.exp(y/6378137))-Math.PI/2)*180/Math.PI];
 const approx=(a:number,b:number,tol:number)=>Number.isFinite(a)&&Math.abs(a-b)<=Math.max(tol,Math.abs(b)*1e-8);
 const corners=[[0,0],[v.width,0],[v.width,v.height],[0,v.height]] as [number,number][];
 for(let i=0;i<corners.length;i++){
  const n=native(...corners[i]!),declared=v.corners[i]!;
  if(n.some((x,j)=>!Number.isFinite(x)||Math.abs(x)>bound[j]!+1e-8))throw Error("Ranh ảnh ngoài miền CRS.");
  if(crs.kind!=="tm"){if(!geographic(...n).every((x,j)=>approx(x,declared[j]!,1e-7)))throw Error("Ranh ảnh không khớp affine.");}
  // The browser's VN-2000/TM projection only approximates PROJ's datum shift, so allow 5 m.
  else if(Math.hypot(...projectForDisplay(declared[0],declared[1],crs).map((x,j)=>x-n[j]!))>5)throw Error("Ranh ảnh không khớp affine.");
 }
 if(Math.max(...v.corners.map(p=>p[0]))-Math.min(...v.corners.map(p=>p[0]))>180)throw Error("Ranh ảnh vượt miền bản đồ.");
 for(let i=0;i<points.length;i++){
  const [x,y,tx,ty]=points[i]!,n=native(x,y),dx=n[0]-tx,dy=n[1]-ty;
  const err=Math.hypot(dx,dy),pixel=Math.hypot((d*dx-b*dy)/det,(-c*dx+a*dy)/det);
  // Account for floating point cancellation at large projected coordinate origins.
  const nativeTolerance=Math.max(1e-10,Math.max(Math.abs(tx),Math.abs(ty),Math.abs(x0),Math.abs(y0))*Number.EPSILON*64);
  const pixelTolerance=Math.max(1e-7,nativeTolerance*2*scale/Math.abs(det));
  if(!approx(err,v.residuals[i]!,nativeTolerance)||!approx(pixel,v.pixel_residuals[i]!,pixelTolerance))throw Error("Sai số GCP không khớp affine.");
 }
}
export function validateGeoref(raw:unknown,p:GeorefPreview,points:Gcp[],epsg:number,method:GeorefWarpMethod="none",model:GeorefModel="affine"):GeorefResult{
 validateGcps(points,p,epsg,model);
 const crs=crsOf(epsg)!,affine=model==="affine";
 const v=validatePreview(raw,p.source_sha256) as GeorefResult;
 const residual=(a:unknown):a is number[]=>Array.isArray(a)&&a.length===points.length&&a.every(x=>finite(x)&&x>=0);
 const transform=affine?Array.isArray(v.transform)&&v.transform.length===6&&v.transform.every(finite):v.transform===null;
 if(v.mode!=="solve"||v.width!==p.width||v.height!==p.height||v.bands!==p.bands||v.epsg!==epsg||v.model!==model||!transform||!Array.isArray(v.corners)||v.corners.length!==4||!v.corners.every(c=>Array.isArray(c)&&c.length===2&&c.every(finite)&&Math.abs(c[0])<=180&&Math.abs(c[1])<=85.05112878)||!residual(v.residuals)||!residual(v.pixel_residuals)||!finite(v.rms)||v.rms<0||!finite(v.pixel_rms)||v.pixel_rms<0||v.redundant!==(model!=="tps"&&points.length>minimum(model)!)||!digest(v.sha256)||!integer(v.byte_size)||v.byte_size<=0||v.byte_size>16*1024*1024||typeof v.tiff!=="string"||v.tiff.length!==4*Math.ceil(v.byte_size/3))throw Error("Kết quả định vị không hợp lệ.");
 const rms=(a:number[])=>Math.sqrt(a.reduce((sum,n)=>sum+n*n,0)/a.length);
 if(Math.abs(rms(v.residuals)-v.rms)>Math.max(1e-10,v.rms*1e-8)||Math.abs(rms(v.pixel_residuals)-v.pixel_rms)>Math.max(1e-10,v.pixel_rms*1e-8))throw Error("Sai số RMS không nhất quán.");
 if(affine)checkAffine(v,points,crs);
 else if(method==="none")throw Error("Đa thức và spline cần warp north-up.");
 if(method==="none"){if(v.warp!==undefined)throw Error("Phản hồi warp ngoài yêu cầu.");}
 else {
  const w=v.warp;
  if(!w||w.method!==method||!integer(w.width)||!integer(w.height)||w.width<1||w.height<1||w.width*w.height>2_000_000||!Array.isArray(w.transform)||w.transform.length!==6||!w.transform.every(finite))throw Error("Kết quả warp không hợp lệ.");
  const [x,a,b,y,c,d]=w.transform as [number,number,number,number,number,number];
  const same=(a:number,b:number)=>Math.abs(a-b)<=Math.max(1e-8,Math.abs(b)*1e-10);
  if(a<=0||d>=0||b!==0||c!==0)throw Error("Lưới warp không khớp ranh affine.");
  if(affine){
   const [x0,sx,rx,y0,ry,sy]=v.transform as [number,number,number,number,number,number];
   const corners=[[0,0],[p.width,0],[p.width,p.height],[0,p.height]].map(([i,j])=>[x0+sx*i!+rx*j!,y0+ry*i!+sy*j!]);
   const west=Math.min(...corners.map(q=>q[0]!)),east=Math.max(...corners.map(q=>q[0]!)),south=Math.min(...corners.map(q=>q[1]!)),north=Math.max(...corners.map(q=>q[1]!));
   if(!same(x,west)||!same(y,north)||!same(x+a*w.width,east)||!same(y+d*w.height,south))throw Error("Lưới warp không khớp ranh affine.");
  }
  else {
   // A curved footprint is sampled server-side; its image corners must still fall inside the grid.
   const slack=Math.max(a,-d)+(crs.kind==="tm"?5:0);
   if(!v.corners.every(([lon,lat])=>{const [cx,cy]=projectForDisplay(lon,lat,crs);return cx>=x-slack&&cx<=x+a*w.width+slack&&cy<=y+slack&&cy>=y+d*w.height-slack}))throw Error("Lưới warp không khớp ranh ảnh.");
  }
 }
 return v;
}
export async function sha256(bytes:ArrayBuffer){
 if(!crypto.subtle)throw Error("Cần HTTPS để xác minh tệp.");
 return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes)),x=>x.toString(16).padStart(2,"0")).join("");
}
export async function georefBlob(r:GeorefResult){
 const bytes=Uint8Array.from(atob(r.tiff),x=>x.charCodeAt(0));
 if(bytes.length!==r.byte_size||await sha256(bytes.buffer)!==r.sha256||![[73,73,42,0],[77,77,0,42],[73,73,43,0],[77,77,0,43]].some(m=>m.every((x,i)=>bytes[i]===x)))throw Error("Tệp GeoTIFF không khớp checksum.");
 return new Blob([bytes],{type:"image/tiff"});
}
export function mapTarget(lng:number,lat:number,epsg:number):[number,number]{
 const c=crsOf(epsg);
 if(!finite(lng)||!finite(lat)||Math.abs(lng)>180||Math.abs(lat)>85.05112878||!c)throw Error("Tọa độ bản đồ ngoài miền hỗ trợ.");
 return projectForDisplay(lng,lat,c);
}
