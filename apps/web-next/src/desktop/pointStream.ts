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
