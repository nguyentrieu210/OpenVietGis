import {useEffect,useMemo,useRef,useState,type KeyboardEvent,type PointerEvent} from "react";
import {desktop,type PhotoCloudPreview} from "../../../frontend/src/platform/desktop";
import {cloudBounds,cloudCanvasSize,cloudColor,clipCloudRange,DEFAULT_CLOUD_CAMERA,normalizeCloudCamera,pickCloudPoint,projectCloud,sampleDistance,validateCloudPreview,type CloudCamera,type CloudClip,type ProjectedCloudPoint} from "./photo-cloud-view";
import "./photo-cloud-view.css";

const number=(n:number)=>n.toLocaleString("vi-VN",{maximumFractionDigits:3});
type Drag={id:number;x:number;y:number;startX:number;startY:number;mode:"orbit"|"pan";moved:boolean};

export default function PhotoCloudPanel({handle,productId}:{handle:string;productId:string}){
 return <CloudViewer key={JSON.stringify([handle,productId])} handle={handle} productId={productId}/>;
}

function CloudViewer({handle,productId}:{handle:string;productId:string}){
 const [cloud,setCloud]=useState<PhotoCloudPreview|null>(null),[error,setError]=useState(""),[attempt,setAttempt]=useState(0);
 const [camera,setCamera]=useState<CloudCamera>({...DEFAULT_CLOUD_CAMERA});
 const [clip,setClip]=useState<CloudClip>([0,100]);
 const [mode,setMode]=useState<"rgb"|"height">("rgb"),[pointSize,setPointSize]=useState(2);
 const [selected,setSelected]=useState<number[]>([]),[drawn,setDrawn]=useState<number|null>(null);
 const [size,setSize]=useState({width:0,height:0});
 const canvas=useRef<HTMLCanvasElement>(null),viewport=useRef<HTMLDivElement>(null);
 const drag=useRef<Drag|null>(null),projection=useRef<ProjectedCloudPoint[]>([]);
 const bounds=useMemo(()=>cloud?cloudBounds(cloud.points):null,[cloud]);
 const changeCamera=(update:(old:CloudCamera)=>CloudCamera)=>setCamera(old=>normalizeCloudCamera(update(old)));
 const fit=()=>setCamera({...DEFAULT_CLOUD_CAMERA});
 const reset=()=>{fit();setClip([0,100]);setSelected([]);setPointSize(2);setMode("rgb")};
 const zoom=(factor:number)=>changeCamera(old=>({...old,zoom:old.zoom*factor}));

 useEffect(()=>{
  let current=true;
  setCloud(null);setError("");setDrawn(null);setSelected([]);reset();
  void desktop.photoCloudPreview(handle,productId).then(raw=>{
   if(current)setCloud(validateCloudPreview(raw));
  }).catch(e=>{if(current)setError(String(e))});
  return()=>{current=false;projection.current=[];drag.current=null};
 },[handle,productId,attempt]);

 useEffect(()=>{
  const host=viewport.current;
  if(!host)return;
  const resize=()=>{
   const rect=host.getBoundingClientRect();
   setSize(old=>old.width===rect.width&&old.height===rect.height?old:{width:rect.width,height:rect.height});
  };
  const observer=new ResizeObserver(resize);
  observer.observe(host);resize();
  return()=>observer.disconnect();
 },[cloud]);

 useEffect(()=>{
  const node=canvas.current;
  if(!node)return;
  const wheel=(event:WheelEvent)=>{
   event.preventDefault();
   const scale=event.deltaMode===1?16:event.deltaMode===2?Math.max(1,node.clientHeight):1;
   const delta=Math.max(-500,Math.min(500,event.deltaY*scale));
   zoom(Math.exp(-delta*0.002));
  };
  node.addEventListener("wheel",wheel,{passive:false});
  return()=>node.removeEventListener("wheel",wheel);
 },[cloud]);

 useEffect(()=>{
  const node=canvas.current;
  if(!node||!cloud||!bounds||size.width<=0||size.height<=0)return;
  // Only the bounded native sample is drawn; do not render intermediate drag events.
  const id=requestAnimationFrame(()=>{
   const physical=cloudCanvasSize(size.width,size.height,window.devicePixelRatio||1);
   if(node.width!==physical.width)node.width=physical.width;
   if(node.height!==physical.height)node.height=physical.height;
   const ctx=node.getContext("2d");
   if(!ctx){setError("Không thể mở Canvas 2D.");return;}
   ctx.setTransform(node.width/size.width,0,0,node.height/size.height,0,0);
   ctx.fillStyle="#111827";ctx.fillRect(0,0,size.width,size.height);
   const projected=projectCloud(cloud.points,bounds,camera,size.width,size.height,clip);
   projection.current=projected;
   for(const point of projected){
    ctx.fillStyle=cloudColor(cloud.points[point.index]!,bounds,mode);
    ctx.fillRect(point.x-pointSize/2,point.y-pointSize/2,pointSize,pointSize);
   }
   const picked=selected.map(index=>projected.find(point=>point.index===index));
   const [a,b]=picked;
   if(a&&b){
    ctx.beginPath();ctx.strokeStyle="#fbbf24";ctx.lineWidth=2;ctx.setLineDash([5,4]);
    ctx.moveTo(a.x,a.y);ctx.lineTo(b.x,b.y);ctx.stroke();ctx.setLineDash([]);
   }
   for(const [i,point] of picked.entries()){
    if(!point)continue;
    ctx.beginPath();ctx.strokeStyle="#fbbf24";ctx.lineWidth=2;
    ctx.arc(point.x,point.y,Math.max(6,pointSize+3),0,2*Math.PI);ctx.stroke();
    ctx.fillStyle="#fbbf24";ctx.font="bold 12px sans-serif";ctx.fillText(i===0?"A":"B",point.x+9,point.y-9);
   }
   if(!projected.length){ctx.fillStyle="#d1d5db";ctx.font="14px sans-serif";ctx.textAlign="center";ctx.fillText("Không có điểm mẫu trong khung nhìn.",size.width/2,size.height/2);ctx.textAlign="start";}
   setDrawn(projected.length);
  });
  return()=>cancelAnimationFrame(id);
 },[cloud,bounds,camera,clip,size,mode,pointSize,selected]);

 function choose(index:number|null){
  if(index===null)return;
  setSelected(old=>old.includes(index)?old:old.length>=2?[index]:[...old,index]);
 }
 function start(e:PointerEvent<HTMLCanvasElement>){
  if(drag.current||!(e.button===0||e.button===1))return;
  e.preventDefault();
  e.currentTarget.focus();
  const pan=e.shiftKey||e.button===1;
  drag.current={id:e.pointerId,x:e.clientX,y:e.clientY,startX:e.clientX,startY:e.clientY,mode:pan?"pan":"orbit",moved:false};
  e.currentTarget.setPointerCapture(e.pointerId);
 }
 function move(e:PointerEvent<HTMLCanvasElement>){
  const d=drag.current;
  if(!d||d.id!==e.pointerId)return;
  const dx=e.clientX-d.x,dy=e.clientY-d.y;
  if(!d.moved&&Math.hypot(e.clientX-d.startX,e.clientY-d.startY)<4)return;
  d.moved=true;d.x=e.clientX;d.y=e.clientY;
  if(d.mode==="pan"){
   const w=Math.max(1,e.currentTarget.clientWidth),h=Math.max(1,e.currentTarget.clientHeight);
   changeCamera(old=>({...old,panX:old.panX+dx/w,panY:old.panY+dy/h}));
  }else changeCamera(old=>({...old,azimuth:old.azimuth+dx*0.5,elevation:old.elevation+dy*0.5}));
 }
 function stop(e:PointerEvent<HTMLCanvasElement>,cancel=false){
  const d=drag.current;
  if(!d||d.id!==e.pointerId)return;
  drag.current=null;
  if(e.currentTarget.hasPointerCapture(e.pointerId))e.currentTarget.releasePointerCapture(e.pointerId);
  if(!cancel&&!d.moved&&d.mode==="orbit"){
   const rect=e.currentTarget.getBoundingClientRect();
   choose(pickCloudPoint(projection.current,e.clientX-rect.left,e.clientY-rect.top,Math.max(9,pointSize+4)));
  }
 }
 function key(e:KeyboardEvent<HTMLCanvasElement>){
  if(e.key==="Home"){e.preventDefault();fit();return;}
  if(e.key==="Escape"){e.preventDefault();e.stopPropagation();setSelected([]);return;}
  if(e.key==="+"||e.key==="="||e.key==="-"){e.preventDefault();zoom(e.key==="-"?1/1.25:1.25);return;}
  const delta:Record<string,[number,number]>={ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]};
  const d=delta[e.key];if(!d)return;
  e.preventDefault();
  changeCamera(old=>e.shiftKey?({...old,panX:old.panX+d[0]*0.05,panY:old.panY+d[1]*0.05}):
   ({...old,azimuth:old.azimuth+d[0]*10,elevation:old.elevation-d[1]*10}));
 }
 const range=bounds?clipCloudRange(bounds,clip):null;

 return <section className="studio-photo-cloud" aria-label="Kiểm tra đám mây điểm Flycam">
  <h3>Kiểm tra đám mây điểm</h3>
  <p className="studio-cloud-note">Mẫu từ sản phẩm native đã lưu, tối đa 20.000 điểm. Hệ tọa độ tái dựng cục bộ, không phải tọa độ trắc địa. Khoảng cách và Z bên dưới dùng đơn vị mô hình chưa quy đổi; không dùng để nghiệm thu độ chính xác khảo sát.</p>
  {error&&<div role="alert"><p>Không thể đọc hoặc hiển thị đám mây điểm: {error}</p><button type="button" onClick={()=>setAttempt(v=>v+1)}>Thử lại</button></div>}
  {!cloud&&!error&&<p role="status">Đang đọc mẫu đám mây điểm từ Native Host…</p>}
  {cloud&&!bounds&&<p role="status">Sản phẩm không có điểm mẫu để hiển thị.</p>}
  {cloud&&bounds&&<>
   <div className="studio-cloud-tools" role="toolbar" aria-label="Công cụ khung nhìn đám mây điểm">
    <button type="button" onClick={fit}>Fit</button>
    <button type="button" onClick={()=>setCamera({...DEFAULT_CLOUD_CAMERA,azimuth:0,elevation:90})}>Nhìn từ trên</button>
    <button type="button" onClick={()=>setCamera({...DEFAULT_CLOUD_CAMERA,azimuth:0,elevation:0})}>Nhìn ngang</button>
    <button type="button" onClick={()=>zoom(1.25)} aria-label="Phóng to đám mây điểm">+</button>
    <button type="button" onClick={()=>zoom(1/1.25)} aria-label="Thu nhỏ đám mây điểm">−</button>
    <label>Màu <select aria-label="Màu" value={mode} onChange={e=>setMode(e.target.value as "rgb"|"height")}><option value="rgb">RGB gốc</option><option value="height">Z cục bộ</option></select></label>
    <label>Cỡ điểm <input type="range" aria-label="Cỡ điểm" min="1" max="6" step="1" value={pointSize} onChange={e=>setPointSize(Number(e.target.value))}/></label>
    <button type="button" onClick={reset}>Đặt lại tất cả</button>
   </div>
   <div className="studio-cloud-layout">
    <div>
     <div className="studio-cloud-viewport" ref={viewport}>
      <canvas ref={canvas} className="studio-cloud-view-canvas" tabIndex={0}
       aria-label="Khung nhìn điểm mẫu. Kéo để xoay, Shift kéo để dịch, cuộn để zoom, nhấp để chọn điểm. Phím mũi tên, Shift mũi tên, cộng trừ và Home."
       onPointerDown={start} onPointerMove={move} onPointerUp={stop}
       onPointerCancel={e=>stop(e,true)} onLostPointerCapture={()=>{drag.current=null}} onKeyDown={key}/>
     </div>
     <p className="studio-cloud-note">Kéo để xoay · Shift + kéo hoặc nút giữa để dịch · Cuộn để zoom · Nhấp chọn tối đa 2 điểm mẫu. Có thể dùng phím mũi tên, +/− và Home.</p>
    </div>
    <aside className="studio-cloud-inspector" aria-label="Thông tin mẫu điểm">
     <dl><dt>Tổng điểm sản phẩm</dt><dd>{cloud.total.toLocaleString("vi-VN")}</dd>
      <dt>Điểm mẫu</dt><dd>{cloud.points.length.toLocaleString("vi-VN")}</dd>
      <dt>Trong khung nhìn</dt><dd>{drawn===null?"—":drawn.toLocaleString("vi-VN")}</dd>
      <dt>Zoom</dt><dd>{number(camera.zoom)}×</dd>
      {(["X","Y","Z"] as const).map((axis,i)=><div className="studio-cloud-stat" key={axis}><dt>{axis} mẫu</dt><dd>{number(bounds.min[i]!)} … {number(bounds.max[i]!)}</dd></div>)}
     </dl>
     <h4>Lọc theo Z cục bộ</h4>
     <label>Z thấp nhất <input type="range" min="0" max={clip[1]} value={clip[0]} aria-label="Giới hạn Z thấp" onChange={e=>setClip([Number(e.target.value),clip[1]])}/></label>
     <label>Z cao nhất <input type="range" min={clip[0]} max="100" value={clip[1]} aria-label="Giới hạn Z cao" onChange={e=>setClip([clip[0],Number(e.target.value)])}/></label>
     <p>{range?number(range[0])+" … "+number(range[1]):"—"} (đơn vị mô hình)</p>
     <button type="button" onClick={()=>setClip([0,100])}>Bỏ lọc Z</button>
     <h4>Kiểm tra điểm mẫu</h4>
     {selected.length===0&&<p>Nhấp một điểm để xem X, Y, Z và RGB.</p>}
     {selected.map((index,i)=>{const p=cloud.points[index]!;return <dl key={index} className="studio-cloud-picked">
       <dt>Điểm {i===0?"A":"B"}</dt><dd>#{index+1}</dd>
       <dt>X / Y / Z</dt><dd>{p.slice(0,3).map(number).join(" / ")}</dd>
       <dt>RGB</dt><dd>{p.slice(3).join(", ")}</dd>
      </dl>})}
     {selected.length===2&&<p role="status"><strong>Khoảng cách A–B:</strong> {number(sampleDistance(cloud.points[selected[0]!]!,cloud.points[selected[1]!]!))} đơn vị mô hình</p>}
     <button type="button" disabled={!selected.length} onClick={()=>setSelected([])}>Bỏ chọn điểm</button>
    </aside>
   </div>
  </>}
 </section>;
}
