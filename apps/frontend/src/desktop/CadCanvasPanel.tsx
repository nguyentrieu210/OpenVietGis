import {useEffect,useMemo,useRef,useState} from "react";
import {Select} from "@openvietgis/ui-react";
import {canonicalSnap} from "@openvietgis/spatial-workspace/canonicalSnap";
import {nativeCad,type CadCanvasFeature,type PersistentAsset} from "../platform/desktop";
import {uiConfirm} from "../ui-dialog";

type XY=[number,number];
const snapLabels = {
 free: "Tự do", vertex: "Đầu mút", midpoint: "Trung điểm",
 edge: "Điểm trên cạnh", intersection: "Giao điểm",
} as const;
type Placement = keyof typeof snapLabels;
const inDrawing = ([x,y]:XY) => Number.isFinite(x) && Number.isFinite(y) &&
 x >= -180 && x <= 180 && y >= -90 && y <= 90;
const points=(g:CadCanvasFeature["geometry"]):XY[]=>g.type==="Point"?[g.coordinates as XY]:g.coordinates as XY[];
type CanvasProps = {handle:string;asset:PersistentAsset;revision:string;onChanged:()=>Promise<void>};
export default function CadCanvasPanel(props:CanvasProps){
 return <details><summary>Canvas CAD/GIS (DXF XY)</summary>
  <DrawingEditor key={JSON.stringify([props.handle,props.asset.id,props.revision])} {...props}/>
 </details>;
}
function DrawingEditor({handle,asset,revision,onChanged}:CanvasProps){
 const [data,setData]=useState<Awaited<ReturnType<typeof nativeCad.canvas>>>(),[selection,setSelection]=useState(""),[draft,setDraft]=useState<XY[]>([]),[vertex,setVertex]=useState(0),[busy,setBusy]=useState(false),[error,setError]=useState("");
 const svg=useRef<SVGSVGElement>(null),alive=useRef(true),lock=useRef(false);
 const [placement,setPlacement]=useState<Placement>("free");
 useEffect(()=>{alive.current=true;return()=>{alive.current=false}},[]);
 const selected=data?.features.find(f=>f.properties.handle===selection);
 const bounds=useMemo(()=>{
  const p=data?.features.flatMap(f=>points(f.geometry))??[];
  const xs=p.map(v=>v[0]),ys=p.map(v=>v[1]);
  if(!p.length)return {x:0,y:0,s:1};
  const minX=Math.min(...xs),maxX=Math.max(...xs),minY=Math.min(...ys),maxY=Math.max(...ys);
  return {x:(minX+maxX)/2,y:(minY+maxY)/2,s:Math.min(560/Math.max(maxX-minX,1e-6),340/Math.max(maxY-minY,1e-6))};
 },[data]);
 const screen=(p:XY):XY=>[300+(p[0]-bounds.x)*bounds.s,190-(p[1]-bounds.y)*bounds.s];
 const choose=(f:CadCanvasFeature)=>{setSelection(f.properties.handle);setDraft(points(f.geometry).map(p=>[p[0],p[1]]));setVertex(0)};
 const run=async(fn:()=>Promise<void>)=>{if(lock.current)return;lock.current=true;setBusy(true);setError("");try{await fn()}catch(e){if(alive.current)setError(String(e))}finally{lock.current=false;if(alive.current)setBusy(false)}};
 const load=()=>run(async()=>{if(!(await uiConfirm("Xác nhận tài liệu DXF đã có tọa độ WGS84 XY. Canvas chỉ hỗ trợ POINT/LINE, tối đa 512 entity."))||!alive.current)return;const r=await nativeCad.canvas(handle,asset.id,revision);if(alive.current)setData(r)});
 const commit=()=>run(async()=>{
  if(!selected||!data||!draft.every(inDrawing))return;
  if(!(await uiConfirm("Tạo phiên bản DXF mới với tọa độ đã chỉnh? Bản nguồn không thay đổi."))||!alive.current)return;
  const geometry:CadCanvasFeature["geometry"]=selected.geometry.type==="Point"?{type:"Point",coordinates:draft[0]}:{type:"LineString",coordinates:draft};
  await nativeCad.canvasCommit(handle,asset.id,revision,data.sha256,selection,geometry);if(alive.current){setData(undefined);setSelection("");setDraft([]);await onChanged()}
 });
 return <>
 <button disabled={busy} onClick={()=>void load()}>Mở canvas WGS84</button>
 {data&&<>
 <svg ref={svg} viewBox="0 0 600 380" role="img" aria-label="DXF coordinate editor" className="studio-cad-sketch" style={{width:"100%",touchAction:"none"}} onClick={e=>{
  if(!selected||busy||!svg.current)return;const matrix=svg.current.getScreenCTM();if(!matrix)return;
  const unproject=([x,y]:XY):XY=>{
   const p=new DOMPoint(x,y).matrixTransform(matrix.inverse());
   return [bounds.x+(p.x-300)/bounds.s,bounds.y-(p.y-190)/bounds.s];
  };
  const project=(p:XY):XY=>{
   const [x,y]=screen(p);
   const client=new DOMPoint(x,y).matrixTransform(matrix);
   return [client.x,client.y];
  };
  const target:XY=[e.clientX,e.clientY];
  let xy:XY;
  if(placement==="free")xy=unproject(target);
  else {
   const references=data.features.filter(f=>f.properties.handle!==selection).map(f=>f.geometry);
   const match=canonicalSnap(references,target,project,unproject,placement,10);
   if(!match){setError("Không tìm thấy điểm bắt trong bán kính 10 px.");return}
   xy=match.point;
  }
  if(!inDrawing(xy))return;
  setError("");
  setDraft(d=>d.map((old,i)=>i===vertex?xy:old));
 }}>
 {data.features.map(f=>{const selected=f.properties.handle===selection;const p=(selected?draft:points(f.geometry)).map(screen);const color=selected?"var(--ovg-ui-warning)":"var(--ovg-ui-primary)";return <g key={f.properties.handle} onClick={e=>{if(selection&&placement!=="free")return;e.stopPropagation();if(!busy)choose(f)}} style={{cursor:"pointer"}}>{p.length===1?<circle cx={p[0][0]} cy={p[0][1]} r={5} style={{fill:color}}/>:<><line x1={p[0][0]} y1={p[0][1]} x2={p[1][0]} y2={p[1][1]} stroke="transparent" strokeWidth={16}/><line x1={p[0][0]} y1={p[0][1]} x2={p[1][0]} y2={p[1][1]} style={{stroke:color}} strokeWidth={3}/></>}</g>})}
 </svg>
 {selected&&<label>Bắt điểm <Select value={placement} disabled={busy}
  onChange={e=>{setPlacement(e.target.value as Placement);setError("")}}>
  {(Object.keys(snapLabels) as Placement[]).map(key=><option key={key} value={key}>{snapLabels[key]}</option>)}
 </Select></label>}
 <select aria-label="CAD entity" value={selection} disabled={busy} onChange={e=>{const f=data.features.find(x=>x.properties.handle===e.target.value);if(f)choose(f);else{setSelection("");setDraft([])}}}><option value="">Chọn entity</option>{data.features.map(f=><option key={f.properties.handle} value={f.properties.handle}>{f.properties.handle} · {f.properties.layer} · {f.properties.entity}</option>)}</select>
 {selected&&<div><p className="studio-hint">Chọn đỉnh rồi chạm canvas hoặc nhập tọa độ.</p>{draft.map((p,i)=><div key={i}><label><input type="radio" checked={vertex===i} onChange={()=>setVertex(i)} disabled={busy}/>Đỉnh {i+1}</label>{p.map((n,j)=><input key={j} aria-label={j===0?"X longitude":"Y latitude"} type="number" step="any" value={Number.isFinite(n)?n:""} disabled={busy} onChange={e=>{const value=e.target.value===""?NaN:Number(e.target.value);setDraft(d=>d.map((v,k)=>k===i?(j===0?[value,v[1]]:[v[0],value]):v))}}/>)}</div>)}<button disabled={busy||!draft.every(inDrawing)} onClick={()=>void commit()}>Lưu phiên bản CAD mới</button><button disabled={busy} onClick={()=>choose(selected)}>Hoàn tác draft</button></div>}
 </>}
 <p role="status">{error}</p>
 </>
}
