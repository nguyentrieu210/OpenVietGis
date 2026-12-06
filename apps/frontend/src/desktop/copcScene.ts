import type {CloudPoint} from "@openvietgis/spatial-workspace/maplibre3d";
import {cameraRegion,type CameraRegion} from "./pointStream";
import type {CopcSceneMetadata,CopcSceneRequest,UnifiedAsset} from "../platform/desktop";

const HEADER=56, RECORD=36, MAX_POINTS=16_384, MAX_CACHE=8*1024*1024, MAX_READ=16*1024*1024;
export type CopcFrame={points:CloudPoint[];limited:boolean;hasRgb:boolean;level:number;nodes:number;examined:number;decoded:number;cacheHits:number;readBytes:number;cacheBytes:number};
export type SceneCamera={longitude:number;latitude:number;zoom:number};
export function copcMetadata(asset:UnifiedAsset):CopcSceneMetadata|null{
 const m=asset.metadata?.copc_scene;
 if(asset.kind!=="copc"||!m||m.version!==1||!Array.isArray(m.center)||m.center.length!==2||
  !m.center.every(Number.isFinite)||Math.abs(m.center[0])>180||Math.abs(m.center[1])>85||
  !Number.isFinite(m.zoom)||m.zoom<8||m.zoom>21||typeof m.has_rgb!=="boolean"||
  m.source_epsg!==asset.epsg||!Number.isSafeInteger(m.max_points)||m.max_points!==MAX_POINTS)return null;
 if(m.source_epsg!==4326&&!(m.source_epsg>=32601&&m.source_epsg<=32660)&&!(m.source_epsg>=32701&&m.source_epsg<=32760))return null;
 return m;
}
export function decodeCopcFrame(bytes:ArrayBuffer,expectedRgb:boolean):CopcFrame{
 if(bytes.byteLength<HEADER||bytes.byteLength>HEADER+MAX_POINTS*RECORD)throw Error("INVALID_COPC_FRAME");
 const d=new DataView(bytes);
 if(d.getUint32(0,false)!==0x4f564743||d.getUint16(4,true)!==2||d.getUint16(6,true)!==HEADER||d.getUint32(36,true)!==0)throw Error("INVALID_COPC_FRAME");
 const flags=d.getUint32(8,true),count=d.getUint32(12,true),level=d.getUint32(16,true),
 nodes=d.getUint32(20,true),examined=d.getUint32(24,true),decoded=d.getUint32(28,true),cacheHits=d.getUint32(32,true),
 readBytes=Number(d.getBigUint64(40,true)),cacheBytes=Number(d.getBigUint64(48,true));
 const hasRgb=!!(flags&2);
 if(flags>3||hasRgb!==expectedRgb||count>MAX_POINTS||bytes.byteLength!==HEADER+count*RECORD||
  level>16||nodes>1024||examined>262144||decoded>examined||count>examined||cacheHits>nodes||
  !Number.isSafeInteger(readBytes)||readBytes>MAX_READ||!Number.isSafeInteger(cacheBytes)||cacheBytes>MAX_CACHE)throw Error("INVALID_COPC_FRAME");
 const points:CloudPoint[]=[];
 for(let i=HEADER;i<bytes.byteLength;i+=RECORD){
  const longitude=d.getFloat64(i,true),latitude=d.getFloat64(i+8,true),height=d.getFloat64(i+16,true);
  const rgb:[number,number,number]=[d.getUint16(i+24,true),d.getUint16(i+26,true),d.getUint16(i+28,true)];
  if(![longitude,latitude,height].every(Number.isFinite)||Math.abs(longitude)>180||Math.abs(latitude)>85||
   height< -12000||height>100000||d.getUint16(i+34,true)!==0||!hasRgb&&rgb.some(x=>x!==0))throw Error("INVALID_COPC_FRAME");
  points.push({longitude,latitude,height,intensity:d.getUint16(i+30,true),classification:d.getUint8(i+32),returnNumber:d.getUint8(i+33),...(hasRgb?{rgb}:{})});
 }
 return {points,limited:!!(flags&1),hasRgb,level,nodes,examined,decoded,cacheHits,readBytes,cacheBytes};
}
function viewportSize(n:number){
 if(!Number.isFinite(n)||n<=0)throw Error("INVALID_VIEWPORT");
 // Quantize physical CSS size to avoid reloading for tiny layout changes.
 return Math.min(4096,Math.max(64,Math.round(n/64)*64));
}
export function copcRequestRegion(camera:SceneCamera,size:{width:number;height:number}):CameraRegion&{width:number;height:number;requestKey:string}{
 const region=cameraRegion(camera),width=viewportSize(size.width),height=viewportSize(size.height);
 return {...region,width,height,requestKey:JSON.stringify([region.key,width,height])};
}
type Read=(request:CopcSceneRequest,signal:AbortSignal)=>Promise<ArrayBuffer>;
/** One revision-scoped viewport session. New camera generations abort old
 * work immediately; previously displayed geometry is replaced only by a
 * current validated frame. Native owns the decoded-node cache. */
export class CopcSceneSession{
 private session:string;
 private generation=0;
 private applied="";
 private pending:{key:string;abort:AbortController}|null=null;
 private closed=false;
 constructor(private readonly meta:CopcSceneMetadata,private readonly read:Read,
  private readonly apply:(frame:CopcFrame)=>void,private readonly status:(message:string)=>void,
  makeId:()=>string=()=>crypto.randomUUID()){
  this.session=makeId();
 }
 async update(camera:SceneCamera,size:{width:number;height:number}){
  if(this.closed)return;
  let region:ReturnType<typeof copcRequestRegion>;
  try{region=copcRequestRegion(camera,size)}catch(e){this.pending?.abort.abort();this.pending=null;this.status(String(e));return}
  const key=region.requestKey;
  if(this.pending?.key===key)return;
  this.pending?.abort.abort();this.pending=null;
  if(key===this.applied)return;
  const abort=new AbortController(),job={key,abort},generation=++this.generation;
  this.pending=job;this.status("Đang truy vấn COPC theo vùng nhìn…");
  const current=()=>!this.closed&&this.pending===job&&!abort.signal.aborted&&this.generation===generation;
  try{
   const data=await this.read({kind:"read",session:this.session,generation,bounds:region.bounds,width:region.width,height:region.height,assert_ellipsoid:true},abort.signal);
   if(!current())return;
   const frame=decodeCopcFrame(data,this.meta.has_rgb);
   if(frame.points.some(p=>p.longitude<region.bounds[0]||p.longitude>region.bounds[3]||
    p.latitude<region.bounds[1]||p.latitude>region.bounds[4]||p.height<region.bounds[2]||p.height>region.bounds[5]))throw Error("COPC_POINT_OUTSIDE_VIEW");
   if(!current())return;
   this.apply(frame);this.applied=key;
   this.status(frame.points.length.toLocaleString("vi-VN")+" điểm · LOD 0–"+frame.level+
    " · "+frame.cacheHits+" node từ cache · "+(frame.readBytes/1024).toFixed(1)+" KiB đọc"+(frame.limited?" · giới hạn mật độ":""));
  }catch(e){if(current())this.status(String(e))}
  finally{if(this.pending===job)this.pending=null}
 }
 dispose(){
  if(this.closed)return;
  this.closed=true;this.pending?.abort.abort();this.pending=null;this.applied="";
  // Release only this session; a later viewer cannot lose its cache to a
  // delayed release from this one. Revision changes fail closed at the host.
  const controller=new AbortController();
  const timeout=setTimeout(()=>controller.abort(),5000);
  void this.read({kind:"release",session:this.session},controller.signal).catch(()=>{}).finally(()=>clearTimeout(timeout));
 }
}