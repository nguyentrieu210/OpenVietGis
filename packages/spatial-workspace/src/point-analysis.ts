/** Pure point-cloud and 3D survey analysis on WGS84 geodetic inputs (degrees, ellipsoid metres).
 * No renderer imports: shared by the Cesium engine, Web and Desktop panels and node tests. */
import {polygonMetrics} from "./survey-math.ts";
export type GeoPoint={longitude:number;latitude:number;height:number};
export type AnalysisPoint=GeoPoint&{intensity:number;classification?:number;returnNumber?:number;rgb?:readonly [number,number,number]};
export type PointColorMode="height"|"intensity"|"rgb"|"classification";
export type PointFilter={hidden?:readonly number[];height?:readonly [number,number];intensity?:readonly [number,number]};
export type PointDisplay={colorMode:PointColorMode;pixelSize:number;filter?:PointFilter};
export type SketchLine={points:readonly GeoPoint[];color:string;closed?:boolean};
/** Renderer-side analysis hooks exposed by a prepared 3D engine. */
export type Scene3dAnalysis={
 setPointDisplay(display:PointDisplay):void;
 pointDisplay():PointDisplay;
 allPoints():readonly AnalysisPoint[];
 visiblePoints():readonly AnalysisPoint[];
 onPointsChange(handler:()=>void):()=>void;
 pickPositions(handler:((p:GeoPoint)=>void)|null):void;
 showSketch(lines:readonly SketchLine[]):void;
 sampleHeight(longitude:number,latitude:number):number|undefined;
 setSun(date:Date|null):void;
};
/** ASPRS LAS 1.4 R15 standard classes 0–18; codes above 18 are user/reserved. */
export const ASPRS_CLASSES:readonly (readonly [code:number,name:string,color:string])[]=[
 [0,"Chưa từng phân loại","#9e9e9e"],[1,"Không phân loại","#cfcfcf"],[2,"Mặt đất","#a0692f"],[3,"Thực vật thấp","#9be06a"],
 [4,"Thực vật trung bình","#4cbb33"],[5,"Thực vật cao","#1b7a1b"],[6,"Nhà, công trình","#e2533a"],[7,"Nhiễu thấp","#ff00ff"],
 [8,"Dự phòng (điểm khóa)","#8080e6"],[9,"Mặt nước","#3373f2"],[10,"Đường sắt","#8c5a99"],[11,"Mặt đường","#595959"],
 [12,"Dự phòng (chồng phủ)","#f2d94c"],[13,"Dây chống sét","#f2b233"],[14,"Dây dẫn","#ffd900"],[15,"Cột, tháp truyền tải","#d9801a"],
 [16,"Đầu nối dây","#b3b333"],[17,"Mặt cầu","#99664d"],[18,"Nhiễu cao","#ff3399"],
];
export function asprsClass(code:number):{name:string;color:string}{
 const row=ASPRS_CLASSES[code];
 return row?{name:row[1],color:row[2]}:{name:"Lớp "+code+" (người dùng)",color:"#6d6d8a"};
}
const classOf=(p:AnalysisPoint)=>p.classification??0;
const range=(r:readonly [number,number]|undefined,lo:number,hi:number)=>r===undefined||r.length===2&&r.every(Number.isFinite)&&r[0]<=r[1]&&r[0]>=lo&&r[1]<=hi;
export function validateDisplay(d:PointDisplay):PointDisplay{
 const f=d.filter;
 if(!["height","intensity","rgb","classification"].includes(d.colorMode)||!Number.isFinite(d.pixelSize)||d.pixelSize<1||d.pixelSize>8||
  f&&(!range(f.height,-12000,100000)||!range(f.intensity,0,65535)||f.hidden&&(f.hidden.length>256||f.hidden.some(c=>!Number.isInteger(c)||c<0||c>255))))throw Error("Invalid point cloud style");
 return d;
}
export function filterPoints<T extends AnalysisPoint>(points:readonly T[],filter:PointFilter|undefined):readonly T[]{
 if(!filter||!filter.hidden?.length&&!filter.height&&!filter.intensity)return points;
 const hidden=new Set(filter.hidden),[zLo,zHi]=filter.height??[-Infinity,Infinity],[iLo,iHi]=filter.intensity??[-Infinity,Infinity];
 return points.filter(p=>!hidden.has(classOf(p))&&p.height>=zLo&&p.height<=zHi&&p.intensity>=iLo&&p.intensity<=iHi);
}
/** Present classes with counts, ascending by code. */
export function classCounts(points:readonly AnalysisPoint[]):[code:number,count:number][]{
 const counts=new Map<number,number>();for(const p of points)counts.set(classOf(p),(counts.get(classOf(p))??0)+1);
 return [...counts].sort((a,b)=>a[0]-b[0]);
}

const A=6378137,F=1/298.257223563,E2=F*(2-F),D=Math.PI/180;
function checkPoint(p:GeoPoint){if(![p.longitude,p.latitude,p.height].every(Number.isFinite)||Math.abs(p.longitude)>180||Math.abs(p.latitude)>85.06||p.height< -12000||p.height>100000)throw Error("Tọa độ 3D không hợp lệ.");return p}
export function toEcef(p:GeoPoint):[number,number,number]{
 const la=p.latitude*D,lo=p.longitude*D,s=Math.sin(la),n=A/Math.sqrt(1-E2*s*s);
 return [(n+p.height)*Math.cos(la)*Math.cos(lo),(n+p.height)*Math.cos(la)*Math.sin(lo),(n*(1-E2)+p.height)*s];
}
export function fromEcef([x,y,z]:readonly [number,number,number]):GeoPoint{
 const r=Math.hypot(x,y);let lat=Math.atan2(z,r*(1-E2)),h=0;
 // Fixed-point iteration converges to sub-millimetre within a few steps away from the poles.
 for(let i=0;i<6;i++){const s=Math.sin(lat),n=A/Math.sqrt(1-E2*s*s);h=r/Math.cos(lat)-n;lat=Math.atan2(z,r*(1-E2*n/(n+h)))}
 return {longitude:Math.atan2(y,x)/D,latitude:lat/D,height:h};
}
/** East/north/up offsets of p in the tangent plane at origin. */
export function toEnu(origin:GeoPoint,p:GeoPoint):[number,number,number]{
 const o=toEcef(origin),q=toEcef(p),dx=q[0]-o[0],dy=q[1]-o[1],dz=q[2]-o[2],la=origin.latitude*D,lo=origin.longitude*D;
 const sl=Math.sin(la),cl=Math.cos(la),so=Math.sin(lo),co=Math.cos(lo);
 return [-so*dx+co*dy,-sl*co*dx-sl*so*dy+cl*dz,cl*co*dx+cl*so*dy+sl*dz];
}
export type Segment={slope:number;horizontal:number;dh:number};
export type Measurement={segments:Segment[];slope:number;horizontal:number;dh:number;area?:number;perimeter?:number};
/** Survey convention: slope = chord, ΔH = ellipsoid height difference, horizontal = √(SD²−ΔH²). */
export function segment(a:GeoPoint,b:GeoPoint):Segment{
 const p=toEcef(checkPoint(a)),q=toEcef(checkPoint(b)),slope=Math.hypot(q[0]-p[0],q[1]-p[1],q[2]-p[2]),dh=b.height-a.height;
 return {slope,horizontal:Math.sqrt(Math.max(0,slope*slope-dh*dh)),dh};
}
export function measure(points:readonly GeoPoint[],polygon=false):Measurement{
 if(points.length<(polygon?3:2)||points.length>500)throw Error(polygon?"Chọn 3–500 đỉnh.":"Chọn 2–500 điểm.");
 const legs=[...points.slice(1).map((p,i)=>segment(points[i]!,p)),...(polygon?[segment(points.at(-1)!,points[0]!)]:[])];
 const sum=(k:keyof Segment)=>legs.reduce((s,l)=>s+l[k],0),result:Measurement={segments:legs,slope:sum("slope"),horizontal:sum("horizontal"),dh:points.at(-1)!.height-points[0]!.height};
 if(polygon){const o=points[0]!,m=polygonMetrics(points.map(p=>{const [e,n]=toEnu(o,p);return [e,n] as [number,number]}));result.area=m.area;result.perimeter=m.perimeter}
 return result;
}
export type ProfileRow={station:number;offset:number;height:number;classification:number;longitude:number;latitude:number};
/** Points inside a corridor of the given full width along a→b, sorted by station. */
export function profile(points:readonly AnalysisPoint[],a:GeoPoint,b:GeoPoint,width:number):{rows:ProfileRow[];length:number}{
 const [e,n]=toEnu(checkPoint(a),checkPoint(b)),length=Math.hypot(e,n);
 if(!Number.isFinite(width)||width<.1||width>1000||!(length>=.01&&length<=100000))throw Error("Tuyến cắt 0,01 m–100 km, bề rộng 0,1–1000 m.");
 const ue=e/length,un=n/length,half=width/2,rows:ProfileRow[]=[];
 for(const p of points){
  const [pe,pn]=toEnu(a,p),station=pe*ue+pn*un,offset=pn*ue-pe*un;
  if(station>=0&&station<=length&&Math.abs(offset)<=half)rows.push({station,offset,height:p.height,classification:classOf(p),longitude:p.longitude,latitude:p.latitude});
 }
 return {rows:rows.sort((x,y)=>x.station-y.station),length};
}
export function profileCsv(rows:readonly ProfileRow[]):string{
 return "station_m,offset_m,height_m,classification,longitude,latitude\n"+rows.map(r=>[r.station.toFixed(3),r.offset.toFixed(3),r.height.toFixed(3),r.classification,r.longitude.toFixed(8),r.latitude.toFixed(8)].join(",")).join("\n")+"\n";
}
/** visible is null when no obstruction was found but `unknown` samples had no surface height. */
export type Sight={visible:boolean|null;distance:number;samples:number;unknown:number;obstruction?:GeoPoint;fraction?:number};
/** Straight 3D sight line a→b against a surface height sampler; endpoints are excluded. */
export function lineOfSight(a:GeoPoint,b:GeoPoint,surface:(longitude:number,latitude:number)=>number|undefined,clearance=0):Sight{
 const p=toEcef(checkPoint(a)),q=toEcef(checkPoint(b)),distance=Math.hypot(q[0]-p[0],q[1]-p[1],q[2]-p[2]);
 if(!(distance>.01&&distance<=200000)||!Number.isFinite(clearance)||clearance<0||clearance>100)throw Error("Tầm nhìn 0,01 m–200 km.");
 const samples=Math.max(16,Math.min(1024,Math.ceil(distance/2)));let unknown=0;
 for(let i=1;i<samples;i++){
  const t=i/samples,g=fromEcef([p[0]+(q[0]-p[0])*t,p[1]+(q[1]-p[1])*t,p[2]+(q[2]-p[2])*t]),h=surface(g.longitude,g.latitude);
  if(h===undefined||!Number.isFinite(h)){unknown++;continue}
  if(h>g.height+clearance)return {visible:false,distance,samples,unknown,obstruction:g,fraction:t};
 }
 return {visible:unknown?null:true,distance,samples,unknown};
}
/** Sun study switch (FR-010): saves the scene state on the first enable and hands exactly that to
 * `restore` on disable. Disabling without an enable does nothing. Returns whether anything changed. */
export function sunSwitch<S>(save:()=>S,restore:(saved:S)=>void):(on:boolean)=>boolean{
 let saved:{state:S}|undefined;
 return on=>{
  if(on){saved??={state:save()};return true}
  if(!saved)return false;
  restore(saved.state);saved=undefined;return true;
 };
}
