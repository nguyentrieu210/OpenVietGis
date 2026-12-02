import {useEffect,useMemo,useRef,useState,type PointerEvent,type WheelEvent} from "react";
import {dxfUnitsLabel} from "../cad/native-dxf";
import {nativeCad,nativeProviders,type CadStroke,type CadEdit} from "./transport";
export default function CadPreviewPanel({handle,asset,revision,onChanged}:{handle:string;asset:string;revision:string;onChanged:()=>Promise<void>}){
 const [data,setData]=useState<CadStroke[]>([]),[busy,setBusy]=useState(false),[error,setError]=useState(""),[selected,setSelected]=useState(""),[hidden,setHidden]=useState<Set<string>>(new Set());
 const [unitCode,setUnitCode]=useState<number|null>(null);
 const [gpuLinked,setGpuLinked]=useState(false),[gpuFrame,setGpuFrame]=useState<Uint8ClampedArray|null>(null);
 const gpuCanvas=useRef<HTMLCanvasElement>(null);
 useEffect(()=>{let active=true;void nativeProviders.status().then(v=>{if(active)setGpuLinked(v.gpu_preview_linked===true)}).catch(()=>{});return()=>{active=false}},[]);
 useEffect(()=>{setGpuFrame(null)},[handle,asset,revision]);
 useEffect(()=>{if(!gpuFrame)return;const ctx=gpuCanvas.current?.getContext("2d");if(ctx)ctx.putImageData(new ImageData(new Uint8ClampedArray(gpuFrame),960,608),0,0)},[gpuFrame]);
 const generation=useRef(0),lock=useRef(false);
 const svg=useRef<SVGSVGElement>(null),space=useRef(false);
 const [view,setView]=useState({x:0,y:0,zoom:1});
 const drag=useRef<{pointer:number;kind:"pan"|"entity";x:number;y:number;view:{x:number;y:number;zoom:number};dx:number;dy:number}|null>(null);
 const [delta,setDelta]=useState<[number,number]>([0,0]);
 useEffect(()=>{const up=()=>{space.current=false};window.addEventListener("blur",up);return()=>window.removeEventListener("blur",up)},[]);
 const [sha,setSha]=useState(""),[mode,setMode]=useState<CadEdit["type"]>("translate"),[values,setValues]=useState<string[]>(["0","0"]);
 const fields:Record<CadEdit["type"],string[]>={translate:["ΔX","ΔY"],vertex:["Path (0-based)","Vertex (0-based)","X","Y"],radius:["Radius"],arc_angles:["Start angle","End angle"],block_transform:["Scale X","Scale Y","Rotation (°)"]};
 const changeMode=(m:CadEdit["type"])=>{setDelta([0,0]);setMode(m);setValues(m==="block_transform"?["1","1","0"]:fields[m].map(()=>"0"))};
 useEffect(()=>{generation.current++;setBusy(false);setData([]);setSha("");setSelected("");changeMode("translate");setHidden(new Set());setError("");setView({x:0,y:0,zoom:1});setDelta([0,0]);drag.current=null;return()=>{generation.current++}},[handle,asset,revision]);
 const layers=useMemo(()=>[...new Set(data.map(s=>s.layer))].sort(),[data]);
 const bounds=useMemo(()=>{
  let minX=Infinity,minY=Infinity,maxX=-Infinity,maxY=-Infinity;
  for(const s of data)for(const path of s.paths)for(const [x,y] of path){minX=Math.min(minX,x);minY=Math.min(minY,y);maxX=Math.max(maxX,x);maxY=Math.max(maxY,y)}
  if(!Number.isFinite(minX))return {x:0,y:0,s:1};
  return {x:(minX+maxX)/2,y:(minY+maxY)/2,s:Math.min(560/Math.max(maxX-minX,1e-9),340/Math.max(maxY-minY,1e-9))};
 },[data]);
 const point=([x,y]:[number,number])=>[300+view.x+(x-bounds.x)*bounds.s*view.zoom,190+view.y-(y-bounds.y)*bounds.s*view.zoom];
 const svgPoint=(x:number,y:number)=>{const m=svg.current?.getScreenCTM();return m?new DOMPoint(x,y).matrixTransform(m.inverse()):null};
 const start=(e:PointerEvent<SVGElement>,entity?:string)=>{
  if(busy||drag.current||(e.button!==0&&e.button!==1))return;
  const p=svgPoint(e.clientX,e.clientY);if(!p||!svg.current)return;
  const pan=space.current||e.button===1||!entity;
  if(!pan){setSelected(entity!);changeMode("translate");setDelta([0,0])}
  drag.current={pointer:e.pointerId,kind:pan?"pan":"entity",x:p.x,y:p.y,view:{...view},dx:0,dy:0};
  svg.current.setPointerCapture(e.pointerId);svg.current.focus();e.preventDefault();e.stopPropagation()
 };
 const onDrag=(e:PointerEvent<SVGSVGElement>)=>{
  const d=drag.current;if(!d||d.pointer!==e.pointerId)return;
  const p=svgPoint(e.clientX,e.clientY);if(!p)return;
  const x=p.x-d.x,y=p.y-d.y;
  if(d.kind==="pan")setView({...d.view,x:d.view.x+x,y:d.view.y+y});
  else{d.dx=x/(bounds.s*d.view.zoom);d.dy=-y/(bounds.s*d.view.zoom);setDelta([d.dx,d.dy]);setValues([String(d.dx),String(d.dy)])}
 };
 const end=(e:PointerEvent<SVGSVGElement>,cancel=false)=>{
  const d=drag.current;if(!d||d.pointer!==e.pointerId)return;drag.current=null;
  if(svg.current?.hasPointerCapture(e.pointerId))svg.current.releasePointerCapture(e.pointerId);
  if(cancel&&d.kind==="entity"){setDelta([0,0]);setValues(["0","0"])}
 };
 const wheel=(e:WheelEvent<SVGSVGElement>)=>{if(drag.current||busy)return;const p=svgPoint(e.clientX,e.clientY);if(!p)return;
  setView(v=>{const zoom=Math.max(0.05,Math.min(100,v.zoom*Math.exp(-e.deltaY*0.0015))),ratio=zoom/v.zoom;return {zoom,x:p.x-300-(p.x-300-v.x)*ratio,y:p.y-190-(p.y-190-v.y)*ratio}})
 };
 const load=async()=>{if(busy||lock.current)return;const g=++generation.current;setBusy(true);setError("");try{const r=await nativeCad.preview(handle,asset,revision);if(g===generation.current){setData(r.strokes);setUnitCode(r.unit_code??null);setSha(r.sha256)}}catch(e){if(g===generation.current){setData([]);setError(String(e))}}finally{if(g===generation.current)setBusy(false)}};
 const loadGpu=async()=>{if(busy||lock.current||!gpuLinked)return;const g=++generation.current;setBusy(true);setError("");setGpuFrame(null);try{const bytes=await nativeCad.gpuPreview(handle,asset,revision);if(g===generation.current)setGpuFrame(bytes)}catch(e){if(g===generation.current)setError(String(e))}finally{if(g===generation.current)setBusy(false)}};
 const entity=data.find(s=>s.handle===selected);
 const modes:CadEdit["type"][]=["translate",...(entity?.kind==="LWPOLYLINE"||entity?.kind==="HATCH"?["vertex" as const]:[]),...(entity?.kind==="ARC"||entity?.kind==="CIRCLE"?["radius" as const]:[]),...(entity?.kind==="ARC"?["arc_angles" as const]:[]),...(entity?.kind==="INSERT"?["block_transform" as const]:[])];
 const move=async()=>{if(lock.current||busy||!entity||!sha||!modes.includes(mode)||values.some(v=>!v.trim()))return;const n=values.map(Number);if(n.some(v=>!Number.isFinite(v)))return;
  let edit:CadEdit;
  switch(mode){
   case "translate":edit={type:mode,dx:n[0],dy:n[1]};break;
   case "vertex":if(!Number.isSafeInteger(n[0])||!Number.isSafeInteger(n[1])||n[0]<0||n[1]<0)return;edit={type:mode,path:n[0],vertex:n[1],x:n[2],y:n[3]};break;
   case "radius":edit={type:mode,radius:n[0]};break;
   case "arc_angles":edit={type:mode,start:n[0],end:n[1]};break;
   case "block_transform":edit={type:mode,scale_x:n[0],scale_y:n[1],rotation:n[2]};break;
  }
  lock.current=true;const g=++generation.current;setBusy(true);setError("");
  try{await nativeCad.reshape(handle,asset,revision,sha,entity.handle,edit);if(g===generation.current){setData([]);setSha("");setSelected("");await onChanged()}}
  catch(e){if(g===generation.current)setError(String(e))}finally{lock.current=false;if(g===generation.current)setBusy(false)}
 };
 return <details><summary>Chỉnh sửa CAD XY mở rộng</summary><p>Tọa độ CAD gốc{data.length>0&&" · "+dxfUnitsLabel(unitCode)}, chưa gán CRS. Arc/Circle được lấy mẫu để hiển thị; hatch đặc và block có giới hạn. Chỉnh sửa tọa độ gốc, bán kính, góc hoặc block transform theo kiểu entity; tạo phiên bản mới, không ghi từ đường lấy mẫu.</p>
 <button disabled={busy} onClick={()=>void load()}>Đọc DXF</button>
 {gpuLinked&&<button disabled={busy} onClick={()=>void loadGpu()}>Xem đường nét bằng wgpu / Vello</button>}
 {gpuFrame&&<div><p>Khung xem GPU (không dùng để chỉnh sửa hình học)</p><canvas ref={gpuCanvas} width={960} height={608} style={{width:"100%"}} aria-label="CAD GPU outline preview"/><button onClick={()=>setGpuFrame(null)}>Đóng khung xem GPU</button></div>}
 {data.length>0&&<><div>{layers.map(l=><label key={l} style={{marginRight:8}}><input type="checkbox" checked={!hidden.has(l)} onChange={()=>setHidden(old=>{const n=new Set(old);if(n.has(l))n.delete(l);else n.add(l);return n})}/>{l}</label>)}</div>
 <p>Kéo entity để dịch chuyển nháp. Giữ Space hoặc nút giữa để pan; cuộn để zoom. Bấm lưu mới ghi bản CAD.</p>
 <button disabled={busy} onClick={()=>setView({x:0,y:0,zoom:1})}>Fit bản vẽ</button>
 <button disabled={busy} onClick={()=>{setDelta([0,0]);setValues(["0","0"]);setMode("translate")}}>Hủy dịch chuyển nháp</button>
 <svg ref={svg} tabIndex={0} viewBox="0 0 600 380" role="application" aria-label="CAD interactive preview" style={{width:"100%",background:"#f1f5f6",touchAction:"none",userSelect:"none"}} onKeyDown={e=>{if(e.code==="Space"){space.current=true;e.preventDefault()}}} onKeyUp={e=>{if(e.code==="Space"){space.current=false;e.preventDefault()}}} onBlur={()=>{space.current=false}} onPointerDown={e=>start(e)} onPointerMove={onDrag} onPointerUp={e=>end(e)} onPointerCancel={e=>end(e,true)} onWheel={wheel}>
 {data.filter(s=>!hidden.has(s.layer)).map(s=>{const color=selected===s.handle?"#c65d0c":"#216a76";const d=s.paths.filter(p=>p.length>1).map(p=>p.map((v,i)=>{const [x,y]=point(s.handle===selected?[v[0]+delta[0],v[1]+delta[1]]:v);return (i?"L":"M")+x+" "+y}).join(" ")+(s.fill?" Z":"")).join(" ");
 return <g key={s.handle} onPointerDown={e=>start(e,s.handle)} style={{cursor:"pointer"}}><path d={d} stroke="transparent" strokeWidth={12} fill="none"/><path d={d} stroke={color} strokeWidth={2} fill={s.fill?color:"none"} fillOpacity={0.24} fillRule="evenodd"/>{s.paths.filter(p=>p.length===1).map((p,i)=>{const [x,y]=point(s.handle===selected?[p[0][0]+delta[0],p[0][1]+delta[1]]:p[0]);return <circle key={i} cx={x} cy={y} r={4} fill={color}/>})}</g>})}
 </svg><p>{data.length} entity {entity&&"· "+entity.handle+" · "+entity.kind+" · "+entity.layer}</p>{entity&&<div><label>Thao tác <select value={mode} disabled={busy} onChange={e=>changeMode(e.target.value as CadEdit["type"])}>{modes.map(m=><option key={m} value={m}>{({translate:"Di chuyển",vertex:"Chỉnh đỉnh",radius:"Bán kính",arc_angles:"Góc cung",block_transform:"Scale / xoay block"})[m]}</option>)}</select></label>{fields[mode].map((label,i)=><label key={label}>{label} <input type="number" step="any" value={values[i]??""} disabled={busy} onChange={e=>{const value=e.target.value;setValues(old=>old.map((v,j)=>i===j?value:v));if(mode==="translate"){const n=Number(value);if(Number.isFinite(n))setDelta(old=>i===0?[n,old[1]]:[old[0],n])}}}/></label>)}<button disabled={busy} onClick={()=>void move()}>Lưu phiên bản CAD mới</button></div>}</>}
 <p role="status">{error}</p></details>
}
