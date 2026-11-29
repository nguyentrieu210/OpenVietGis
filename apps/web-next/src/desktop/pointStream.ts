// Sequential local chunk windows: bounded memory and cancellation, not a full-cloud import.
export type ScenePoint={longitude:number;latitude:number;height:number;intensity:number};
const CHUNK=2048,MAX_WINDOW=16;
export function pointWindow(total:number,start:number,requested:number){
 if(!Number.isSafeInteger(total)||total<1||total>100_000_000||!Number.isSafeInteger(start)||start<0||start>=Math.ceil(total/CHUNK)||!Number.isSafeInteger(requested)||requested<1||requested>MAX_WINDOW)throw Error("INVALID_POINT_WINDOW");
 return Array.from({length:Math.min(requested,Math.ceil(total/CHUNK)-start)},(_,i)=>start+i);
}
export function decodePointChunk(bytes:ArrayBuffer,expected:number):ScenePoint[]{
 if(expected<1||expected>CHUNK||bytes.byteLength!==expected*24)throw Error("INVALID_POINT_CHUNK");
 const d=new DataView(bytes),points:ScenePoint[]=[];
 for(let i=0;i<bytes.byteLength;i+=24){
  const x=d.getFloat64(i,true),y=d.getFloat64(i+8,true),z=d.getFloat64(i+16,true);
  if(![x,y,z].every(Number.isFinite)||Math.abs(x)>180||Math.abs(y)>85||z< -12000||z>100000)throw Error("INVALID_POINT_COORDINATE");
  points.push({longitude:x,latitude:y,height:z,intensity:0});
 }return points;
}
export async function streamPointWindow(total:number,start:number,count:number,signal:AbortSignal,read:(chunk:number,signal:AbortSignal)=>Promise<ArrayBuffer>,onBatch:(points:readonly ScenePoint[],loaded:number,chunks:number)=>Promise<void>|void){
 const indices=pointWindow(total,start,count),points:ScenePoint[]=[];
 for(const [i,n] of indices.entries()){
  signal.throwIfAborted();const b=await read(n,signal);signal.throwIfAborted();
  points.push(...decodePointChunk(b,Math.min(CHUNK,total-n*CHUNK)));
  if(i===0||(i+1)%4===0||i===indices.length-1){await onBatch(points.slice(),i+1,indices.length);signal.throwIfAborted()}
 }return points.length;
}

export type CameraRegion={bounds:[number,number,number,number,number,number];level:number;key:string};
/** Approximate geographic camera window, not a frustum or projected CRS transform.
 * Snap the center to a quarter-cell so small camera moves share cache entries.
 * A view crossing the antimeridian is clipped to the selected hemisphere. */
export function cameraRegion(c:{longitude:number;latitude:number;zoom:number}):CameraRegion{
 if(![c.longitude,c.latitude,c.zoom].every(Number.isFinite)||Math.abs(c.longitude)>180||Math.abs(c.latitude)>85||c.zoom<0||c.zoom>22)throw Error("INVALID_CAMERA");
 const z=Math.floor(c.zoom),half=Math.min(1.75,Math.max(.000025,360/2**Math.max(8,z)*2));
 const lonHalf=Math.min(2,half/Math.max(.15,Math.cos(c.latitude*Math.PI/180)));
 const snap=(v:number,h:number)=>Math.round(v/(h/4))*(h/4);
 const x=snap(c.longitude,lonHalf),y=snap(c.latitude,half);
 const round=(v:number)=>Number(v.toFixed(8));
 const bounds:[number,number,number,number,number,number]=[round(Math.max(-180,x-lonHalf)),round(Math.max(-85,y-half)),-12000,round(Math.min(180,x+lonHalf)),round(Math.min(85,y+half)),100000];
 const level=Math.max(0,Math.min(16,z-7));
 return {bounds,level,key:JSON.stringify([bounds,level])};
}
export function decodeSpatialPoints(bytes:ArrayBuffer):ScenePoint[]{
 if(bytes.byteLength%24!==0||bytes.byteLength>CHUNK*24)throw Error("INVALID_POINT_CHUNK");
 return bytes.byteLength===0?[]:decodePointChunk(bytes,bytes.byteLength/24);
}
/** Coarsen only on explicit density refusal. Preserve all other errors and
 * never publish results from an aborted camera request. */
export async function readCameraPoints(region:CameraRegion,signal:AbortSignal,read:(bounds:CameraRegion["bounds"],level:number,signal:AbortSignal)=>Promise<ArrayBuffer>){
 for(let level=region.level;level>=0;level--){
  signal.throwIfAborted();
  try{const bytes=await read(region.bounds,level,signal);signal.throwIfAborted();return {points:decodeSpatialPoints(bytes),level};}
  catch(e){signal.throwIfAborted();if(level===0||!String(e).includes("POINT_DENSITY_LIMIT"))throw e;}
 }
 throw Error("POINT_DENSITY_LIMIT");
}
