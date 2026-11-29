import type {Map as MapLibreMap} from "maplibre-gl";
import {layoutScale,legendFromLayers,type LegendEntry} from "./layoutMetrics";
export type LayoutLayer={label:string;lineId?:string};
export async function exportMapLayout(map:MapLibreMap,title:string,revision:string,layers:LayoutLayer[],portrait:boolean,format:"png"|"jpeg"="png"):Promise<number[]>{
 if(!map.areTilesLoaded()||!map.loaded()||map.isMoving())throw Error("MAP_NOT_READY");
 if(!title.trim()||title.length>100||layers.length>12)throw Error("INVALID_LAYOUT");
 const page=document.createElement("canvas");page.width=portrait?1240:1754;page.height=portrait?1754:1240;
 const ctx=page.getContext("2d");if(!ctx)throw Error("CANVAS_UNAVAILABLE");const w=page.width,h=page.height;
 ctx.fillStyle="white";ctx.fillRect(0,0,w,h);ctx.fillStyle="#142a40";ctx.font="bold 36px sans-serif";ctx.fillText(title,60,72,w-120);
 ctx.font="20px sans-serif";ctx.fillText("OpenVietGIS · Revision "+revision+" · WGS84 / Web Mercator",60,108,w-120);
 let legend:LegendEntry[]=[];let note="Không có tỷ lệ đo đạc";let bearing=0;
 await new Promise<void>((resolve,reject)=>{
  const draw=()=>{clearTimeout(timer);try{
   if(!map.areTilesLoaded()||map.isMoving())throw Error("MAP_NOT_READY");
   const src=map.getCanvas();const factor=Math.min((w-120)/src.width,(h-360)/src.height),sw=src.width*factor,sh=src.height*factor;
   if(!Number.isFinite(factor)||factor<=0)throw Error("MAP_NOT_READY");
   const left=(w-sw)/2,top=140;ctx.drawImage(src,left,top,sw,sh);ctx.strokeStyle="#687986";ctx.lineWidth=1;ctx.strokeRect(left,top,sw,sh);
   legend=legendFromLayers(layers.map(l=>({label:l.label,paint:l.lineId&&map.getLayer(l.lineId)?map.getPaintProperty(l.lineId,"line-color"):null})));
   bearing=map.getBearing();const pitch=map.getPitch(),cw=src.clientWidth,ch=src.clientHeight;
   const scale=layoutScale(p=>{const q=map.unproject(p);return [q.lng,q.lat]},cw,ch,sw,w,portrait?210:297,pitch);
   if(scale){
    const x=left+18,y=top+sh-46;
    ctx.fillStyle="rgba(255,255,255,0.94)";ctx.fillRect(x-10,y-24,Math.max(scale.pixels+20,120),45);
    ctx.strokeStyle="#142a40";ctx.lineWidth=3;ctx.beginPath();ctx.moveTo(x,y-8);ctx.lineTo(x,y);ctx.lineTo(x+scale.pixels,y);ctx.lineTo(x+scale.pixels,y-8);ctx.stroke();
    ctx.fillStyle="#142a40";ctx.font="17px sans-serif";ctx.fillText("≈ "+scale.label,x,y+17);
    note="Tỷ lệ gần tâm ≈ 1:"+Math.round(scale.denominator).toLocaleString("vi-VN")+" khi in 100% A4; sai khác mẫu ≤5%";
   }
   if(Math.abs(pitch)<.001&&Number.isFinite(bearing)){
    const x=left+sw-35,y=top+35;ctx.save();ctx.translate(x,y);ctx.fillStyle="rgba(255,255,255,0.94)";ctx.fillRect(-24,-24,48,48);
    ctx.rotate(-bearing*Math.PI/180);ctx.fillStyle="#142a40";ctx.beginPath();ctx.moveTo(0,-18);ctx.lineTo(-8,9);ctx.lineTo(0,5);ctx.lineTo(8,9);ctx.closePath();ctx.fill();ctx.restore();
    ctx.fillStyle="#142a40";ctx.font="bold 13px sans-serif";ctx.fillText("N",x-4,y+22);
   }
   resolve();
  }catch(e){reject(e)}};
  const timer=setTimeout(()=>{map.off("render",draw);reject(Error("MAP_CAPTURE_TIMEOUT"))},2500);map.once("render",draw);map.triggerRepaint()
 });
 ctx.font="20px sans-serif";ctx.fillStyle="#142a40";ctx.fillText("Chú giải nội dung đang hiển thị",60,h-174);
 legend.forEach((entry,i)=>{const x=60+(i%4)*(w-120)/4,y=h-139+Math.floor(i/4)*28;if(entry.color){ctx.fillStyle=entry.color;ctx.fillRect(x,y-15,18,18)}else{ctx.strokeStyle="#687986";ctx.strokeRect(x,y-15,18,18)}ctx.fillStyle="#142a40";ctx.fillText(entry.label,x+26,y,(w-120)/4-32)});
 ctx.font="16px sans-serif";ctx.fillStyle="#596773";ctx.fillText(note,60,h-46,w-120);
 ctx.fillText("Bản chụp khung nhìn · Không dùng cho đo đạc · Hướng xoay "+bearing.toFixed(1)+"°",60,h-23,w-120);
 const blob=await new Promise<Blob>((resolve,reject)=>page.toBlob(b=>b?resolve(b):reject(Error("IMAGE_ENCODE_FAILED")),format==="jpeg"?"image/jpeg":"image/png",.92));
 if(blob.size>8*1024*1024)throw Error("RESOURCE_LIMIT");return Array.from(new Uint8Array(await blob.arrayBuffer()))
}
