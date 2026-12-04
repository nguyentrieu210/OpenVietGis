import type * as GeoJSON from "geojson";
import {findScreenSnap,type XY,type Segment,type SnapKind,type SnapMode} from "./snap-math";
type SourceSegment={a:XY;b:XY;screen:Segment};
const dist=(a:XY,b:XY)=>Math.hypot(a[0]-b[0],a[1]-b[1]);
const sub=(a:XY,b:XY):XY=>[a[0]-b[0],a[1]-b[1]];
const cross=(a:XY,b:XY)=>a[0]*b[1]-a[1]*b[0];
const at=(a:XY,b:XY,t:number):XY=>[a[0]+(b[0]-a[0])*t,a[1]+(b[1]-a[1])*t];
function parameter(s:Segment,p:XY){const v=sub(s.b,s.a),d=v[0]*v[0]+v[1]*v[1];return d?Math.max(0,Math.min(1,((p[0]-s.a[0])*v[0]+(p[1]-s.a[1])*v[1])/d)):0}
export function canonicalSnap(geometries:GeoJSON.Geometry[],target:XY,project:(p:XY)=>XY,_unproject:(p:XY)=>XY,mode:SnapMode="smart",tolerance=10):{point:XY;kind:SnapKind}|undefined{
 if(!Number.isFinite(tolerance)||tolerance<4||tolerance>25)return;
 const vertices:XY[]=[],original:XY[]=[],segments:SourceSegment[]=[];
 const path=(coords:GeoJSON.Position[],connected:boolean)=>{
  let last:XY|undefined,lastXY:XY|undefined;
  for(const v of coords){if(v.length!==2||v.some(n=>!Number.isFinite(n)))throw Error("INVALID_SNAP_GEOMETRY");if(vertices.length>=8192)throw Error("SNAP_VERTEX_LIMIT");
   const xy:XY=[v[0]!,v[1]!],p=project(xy);if(!p.every(Number.isFinite))throw Error("INVALID_SNAP_GEOMETRY");
   vertices.push(p);original.push(xy);if(connected&&last&&lastXY)segments.push({a:lastXY,b:xy,screen:{a:last,b:p}});last=p;lastXY=xy
  }
 };
 for(const g of geometries){switch(g.type){
  case "Point":path([g.coordinates],false);break;
  case "MultiPoint":path(g.coordinates,false);break;
  case "LineString":path(g.coordinates,true);break;
  case "MultiLineString":case "Polygon":for(const p of g.coordinates)path(p,true);break;
  case "MultiPolygon":for(const polygon of g.coordinates)for(const p of polygon)path(p,true);break;
  default:throw Error("UNSUPPORTED_SNAP_GEOMETRY")
 }}
 // Screen tolerance determines the candidate; coordinates returned are on the
 // canonical XY segment, not the inverse of a clipped/projected tile edge.
 const r=findScreenSnap(target,tolerance,mode,vertices,segments.map(s=>s.screen));if(!r)return;
 let best:{point:XY;kind:SnapKind;distance:number}|undefined;
 const consider=(p:XY,kind:SnapKind)=>{const d=dist(project(p),target);if(d<=tolerance&&(!best||d<best.distance))best={point:p,kind,distance:d}};
 if(r.kind==="vertex"){for(let i=0;i<vertices.length;i++)if(dist(vertices[i]!,r.point)<1e-7)consider(original[i]!,"vertex")}
 else if(r.kind==="intersection"){
  const local=segments.filter(s=>dist(at(s.screen.a,s.screen.b,parameter(s.screen,target)),target)<=tolerance).slice(0,128);
  for(let i=0;i<local.length;i++)for(let j=i+1;j<local.length;j++){
   const a=local[i]!,b=local[j]!,v=sub(a.b,a.a),w=sub(b.b,b.a),den=cross(v,w);if(Math.abs(den)<1e-16)continue;
   const d=sub(b.a,a.a),t=cross(d,w)/den,u=cross(d,v)/den;if(t<0||t>1||u<0||u>1)continue;
   consider(at(a.a,a.b,t),"intersection");
  }
 }else{
  for(const s of segments){const t=r.kind==="midpoint"?.5:parameter(s.screen,r.point);if(dist(at(s.screen.a,s.screen.b,t),r.point)<1e-6)consider(at(s.a,s.b,t),r.kind)}
 }
 return best?{point:best.point,kind:best.kind}:undefined
}
