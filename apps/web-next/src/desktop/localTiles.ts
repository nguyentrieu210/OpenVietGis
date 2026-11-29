import {parseStaticModel} from "@openvietgis/spatial-workspace/gltf";
import type {NamedModel,GeographicCamera} from "@openvietgis/spatial-workspace/maplibre3d";
export type LocalTile={id:number;region:number[];error:number;offset:number[];bytes:number;children:number[]};
export type LocalManifest={anchor:number[];tiles:LocalTile[]};
export function localManifest(v:unknown):LocalManifest{
 const m=v as LocalManifest;
 if(!m||!Array.isArray(m.anchor)||m.anchor.length!==3||!m.anchor.every(Number.isFinite)||Math.abs(m.anchor[0]!)>180||Math.abs(m.anchor[1]!)>85||m.anchor[2]!< -12000||m.anchor[2]!>22000||!Array.isArray(m.tiles)||!m.tiles.length||m.tiles.length>256)throw Error("INVALID_TILESET");
 const seen=new Set<number>();const visit=(i:number,depth:number)=>{
  const t=m.tiles[i];
  if(!t||t.id!==i||seen.has(i)||depth>12||!Array.isArray(t.region)||t.region.length!==6||!t.region.every(Number.isFinite)||t.region[0]!>=t.region[2]!||t.region[1]!>=t.region[3]!||!Array.isArray(t.offset)||t.offset.length!==3||!t.offset.every(n=>Number.isFinite(n)&&Math.abs(n)<=10000)||!Number.isFinite(t.error)||t.error<0||!Number.isInteger(t.bytes)||t.bytes<1||t.bytes>4*1024*1024||!Array.isArray(t.children)||t.children.length>8)throw Error("INVALID_TILESET");
  seen.add(i);for(const c of t.children){if(!Number.isInteger(c)||c<=i)throw Error("INVALID_TILESET");visit(c,depth+1)}
 };visit(0,0);if(seen.size!==m.tiles.length)throw Error("INVALID_TILESET");return m;
}
// Conservative REPLACE cut: keep the whole parent until every child fits
// in the tile and byte budgets. No gaps from partial sibling refinement.
export function selectLocalTiles(m:LocalManifest,c:Pick<GeographicCamera,"longitude"|"latitude"|"zoom">):number[]{
 if(![c.longitude,c.latitude,c.zoom].every(Number.isFinite)||Math.abs(c.longitude)>180||Math.abs(c.latitude)>85||c.zoom<0||c.zoom>22)throw Error("INVALID_CAMERA");
 const metresPerPixel=Math.max(.01,156543.033928*Math.cos(c.latitude*Math.PI/180)/2**c.zoom);
 const root=m.tiles[0]!;
 const near=(t:LocalTile)=>{const r=t.region,half=Math.min(2,Math.max(.0001,metresPerPixel*768/111320));return c.longitude+half/Math.max(.1,Math.cos(c.latitude*Math.PI/180))>=r[0]!&&c.longitude-half/Math.max(.1,Math.cos(c.latitude*Math.PI/180))<=r[2]!&&c.latitude+half>=r[1]!&&c.latitude-half<=r[3]!};
 if(!near(root))return [];
 let cut=[0];let changed=true;
 while(changed){changed=false;
  for(const id of [...cut]){
   const t=m.tiles[id]!;
   if(!t.children.length||!near(t)||t.error/metresPerPixel<=16)continue;
   const next=cut.flatMap(i=>i===id?t.children:[i]);
   if(next.length>8||next.reduce((sum,i)=>sum+m.tiles[i]!.bytes,0)>16*1024*1024)continue;
   cut=next;changed=true;break;
  }
 }
 return cut;
}
export async function loadLocalTiles(m:LocalManifest,ids:readonly number[],signal:AbortSignal,read:(id:number,signal:AbortSignal)=>Promise<ArrayBuffer>):Promise<NamedModel[]>{
 if(ids.length>8||new Set(ids).size!==ids.length)throw Error("TILESET_SCENE_LIMIT");
 let triangles=0,bytes=0;const result:NamedModel[]=[];
 for(const id of ids){
  signal.throwIfAborted();const t=m.tiles[id];if(!t)throw Error("INVALID_TILE_ID");
  const b=await read(id,signal);signal.throwIfAborted();bytes+=b.byteLength;
  if(b.byteLength!==t.bytes||bytes>16*1024*1024)throw Error("TILESET_SCENE_LIMIT");
  const model=parseStaticModel(b,"glb");triangles+=model.triangles;if(triangles>250000)throw Error("TILESET_SCENE_LIMIT");
  // glTF y-up -> tile Z-up: east=X, north=-Z, up=Y.
  const p=model.positions.slice();
  for(let i=0;i<p.length;i+=3){p[i]=p[i]!+t.offset[0]!;p[i+1]=p[i+1]!+t.offset[2]!;p[i+2]=p[i+2]!-t.offset[1]!;if([p[i],p[i+1],p[i+2]].some(n=>!Number.isFinite(n)||Math.abs(n!)>10000))throw Error("TILESET_MODEL_LIMIT")}
  result.push({id:"tile:"+id,placement:{model:{...model,positions:p},longitude:m.anchor[0]!,latitude:m.anchor[1]!,altitude:m.anchor[2]!,rotationDeg:0,scale:1}});
 }
 signal.throwIfAborted();return result;
}
