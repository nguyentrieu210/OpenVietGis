import type {Map as MapLibreMap} from "maplibre-gl";
const color=["#1976a3","#388659","#a254a1","#b68924"];
export async function exportMapLayout(map:MapLibreMap,title:string,revision:string,layers:string[],portrait:boolean,format:"png"|"jpeg"="png"):Promise<number[]>{
 if(!map.areTilesLoaded()||!map.loaded()||map.isMoving())throw Error("MAP_NOT_READY");
 if(!title.trim()||title.length>100||layers.length>8)throw Error("INVALID_LAYOUT");
 const page=document.createElement("canvas");page.width=portrait?1240:1754;page.height=portrait?1754:1240;
 const ctx=page.getContext("2d");if(!ctx)throw Error("CANVAS_UNAVAILABLE");const w=page.width,h=page.height;
 ctx.fillStyle="white";ctx.fillRect(0,0,w,h);ctx.fillStyle="#142a40";ctx.font="bold 36px sans-serif";ctx.fillText(title,60,72,w-120);
 ctx.font="20px sans-serif";ctx.fillText("OpenVietGIS · Revision "+revision+" · WGS84 / Web Mercator",60,108,w-120);
 // Copy during render, before WebGL discards its default framebuffer.
 await new Promise<void>((resolve,reject)=>{
  const draw=()=>{clearTimeout(timer);try{if(!map.areTilesLoaded()||map.isMoving())throw Error("MAP_NOT_READY");const src=map.getCanvas();const factor=Math.min((w-120)/src.width,(h-300)/src.height),sw=src.width*factor,sh=src.height*factor;ctx.drawImage(src,(w-sw)/2,140,sw,sh);resolve()}catch(e){reject(e)}};
  const timer=setTimeout(()=>{map.off("render",draw);reject(Error("MAP_CAPTURE_TIMEOUT"))},2500);map.once("render",draw);map.triggerRepaint()
 });
 ctx.font="20px sans-serif";ctx.fillText("Chú giải lớp đang hiển thị",60,h-126);
 layers.forEach((layer,i)=>{const x=60+(i%4)*(w-120)/4,y=h-90+Math.floor(i/4)*28;ctx.fillStyle=color[(i+1)%4]!;ctx.fillRect(x,y-15,18,18);ctx.fillStyle="#142a40";ctx.fillText(layer,x+26,y,(w-120)/4-32)});
 ctx.font="16px sans-serif";ctx.fillStyle="#596773";ctx.fillText("Bản chụp khung nhìn • Không phải bản đồ tỷ lệ đo đạc • Hướng xoay "+map.getBearing().toFixed(1)+"°",60,h-25,w-120);
 const blob=await new Promise<Blob>((resolve,reject)=>page.toBlob(b=>b?resolve(b):reject(Error("IMAGE_ENCODE_FAILED")),format==="jpeg"?"image/jpeg":"image/png",.92));
 if(blob.size>8*1024*1024)throw Error("RESOURCE_LIMIT");return Array.from(new Uint8Array(await blob.arrayBuffer()))
}
