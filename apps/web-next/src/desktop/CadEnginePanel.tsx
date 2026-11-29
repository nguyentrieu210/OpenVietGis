import {useEffect,useRef,useState} from "react";
import {nativeCad,type EngineEdit,type EngineStep,type GisCreate,type NativeFrame} from "./transport";
type Entity={handle:string;type:string;layer:string};
export default function CadEnginePanel({handle,asset,revision,layer,sourceEpsg,onChanged,disabled=false}:{handle:string;asset:string;revision:string;layer:string;sourceEpsg:number;onChanged:()=>Promise<void>;disabled?:boolean}){
 const [entities,setEntities]=useState<Entity[]>([]),[sha,setSha]=useState(""),[selected,setSelected]=useState(""),[mode,setMode]=useState<EngineEdit["type"]>("move"),[values,setValues]=useState(["0","0"]),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 const [frame,setFrame]=useState<NativeFrame>(),[image,setImage]=useState(""),[steps,setSteps]=useState<EngineStep[]>([]);
 const [feature,setFeature]=useState(""),[createMode,setCreateMode]=useState<GisCreate["type"]>("point"),[radius,setRadius]=useState("1"),[angles,setAngles]=useState(["0","90"]),[block,setBlock]=useState(""),[scale,setScale]=useState("1"),[rotation,setRotation]=useState("0");
 const picture=useRef<SVGSVGElement>(null);
 useEffect(()=>{if(!frame){setImage("");return}const url=URL.createObjectURL(new Blob([Uint8Array.from(frame.png)],{type:"image/png"}));setImage(url);return()=>URL.revokeObjectURL(url)},[frame]);
 const epoch=useRef(0),lock=useRef(false),mounted=useRef(true);
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false}},[]);
 useEffect(()=>{epoch.current++;setEntities([]);setSha("");setSelected("");setError("");setFrame(undefined);setSteps([]);return()=>{epoch.current++}},[handle,asset,revision]);
 const run=async(f:(g:number)=>Promise<void>)=>{if(lock.current||disabled)return;lock.current=true;setBusy(true);setError("");const g=epoch.current;try{await f(g)}catch(e){if(g===epoch.current)setError(String(e))}finally{lock.current=false;if(mounted.current)setBusy(false)}};
 const load=()=>run(async g=>{
  if(!window.confirm("Mở bản sao trong OpenVietCAD native headless? Chỉ sử dụng bản vẽ bạn tin cậy."))return;
  const r=await nativeCad.engineEntities(handle,asset,revision);
  if(g===epoch.current){setEntities(r.entities);setSha(r.sha256);setSelected(r.entities[0]?.handle??"")}
 });
 const labels=mode==="move"?["ΔX","ΔY"]:mode==="rotate"?["Tâm X","Tâm Y","Góc (°)"]:["Tâm X","Tâm Y","Hệ số"];
 const changeMode=(v:EngineEdit["type"])=>{setMode(v);setValues(v==="move"?["0","0"]:v==="rotate"?["0","0","90"]:["0","0","2"])};
 const makeEdit=():EngineEdit|null=>{
  if(!selected||!sha||values.some(v=>!v.trim()))return null;
  const n=values.map(Number);if(n.some(v=>!Number.isFinite(v)))return null;
  return mode==="move"?{type:mode,dx:n[0],dy:n[1]}:mode==="rotate"?{type:mode,x:n[0],y:n[1],angle:n[2]}:{type:mode,x:n[0],y:n[1],factor:n[2]};
 };
 const commit=()=>run(async g=>{
  const edit=makeEdit();if(!edit)return;
  if(!window.confirm("Chạy phép biến đổi trong OpenVietCAD Engine và chỉ nhận bản lưu đã kiểm tra? File gốc không đổi."))return;
  await nativeCad.engineTransform(handle,asset,revision,sha,selected,edit);
  if(g===epoch.current){setEntities([]);setSha("");setSelected("");setFrame(undefined);setSteps([])}
  if(mounted.current)await onChanged();
 });
 const render=(bounds:number[]|null=null)=>run(async g=>{
  const f=await nativeCad.engineCapture(handle,asset,revision,bounds,selected||null);
  if(g===epoch.current){setFrame(f);setSha(f.sha256);setEntities(old=>{const all=new Map(old.map(e=>[e.handle,e]));for(const e of f.entities)all.set(e.handle,e);return [...all.values()]})}
 });
 const zoom=(factor:number)=>{
  if(!frame)return;const [a,b,c,d,x,y]=frame.pixel_to_world;
  const corners=[[0,0],[frame.width,0],[0,frame.height],[frame.width,frame.height]].map(([u,v])=>[a*u+b*v+x,c*u+d*v+y]);
  const minX=Math.min(...corners.map(p=>p[0])),maxX=Math.max(...corners.map(p=>p[0])),minY=Math.min(...corners.map(p=>p[1])),maxY=Math.max(...corners.map(p=>p[1]));
  const cx=(minX+maxX)/2,cy=(minY+maxY)/2,dx=(maxX-minX)*factor/2,dy=(maxY-minY)*factor/2;
  void render([cx-dx,cy-dy,cx+dx,cy+dy])
 };
 const queue=()=>{const edit=makeEdit();if(edit&&steps.length<16)setSteps(old=>[...old,{type:"transform",entity:selected,edit}])};
 const applyBatch=()=>run(async g=>{
  if(!sha||!steps.length||!window.confirm("Thực thi toàn bộ chuỗi lệnh trong một phiên native? Nếu một bước lỗi, không xuất bản CAD."))return;
  await nativeCad.engineBatch(handle,asset,revision,sha,steps);
  if(g===epoch.current){setSteps([]);setFrame(undefined);setSha("");setSelected("");setEntities([])}
  if(mounted.current)await onChanged();
 });
 const create=()=>run(async g=>{
  if(!layer||!feature||!Number.isInteger(sourceEpsg)||sourceEpsg<=0)return;
  const kind:GisCreate=createMode==="circle"?{type:createMode,radius:Number(radius)}:createMode==="arc"?{type:createMode,radius:Number(radius),start:Number(angles[0]),end:Number(angles[1])}:createMode==="block"?{type:createMode,name:block,scale:Number(scale),rotation:Number(rotation)}:{type:createMode};
  if(!window.confirm("Tạo entity CAD độc lập từ feature GIS (EPSG:"+sourceEpsg+")? Bán kính dùng đơn vị bản vẽ. Không tạo bản sao vào CAD đang liên kết."))return;
  const r=await nativeCad.engineCreateFromGis(handle,asset,revision,layer,feature.trim(),sourceEpsg,kind);
  if(g===epoch.current){setError("Đã tạo Handle "+r.entity);setFrame(undefined)}
  if(mounted.current)await onChanged()
 });
 return <details><summary>OpenVietCAD Engine – thao tác native</summary>
  <p>DWG/DXF: di chuyển, xoay và scale entity bằng engine gốc. Tối đa 512 entity; từ chối thay đổi phụ thuộc ngoài entity được chọn. Bản lưu phải vượt qua save_verified.</p>
  <button disabled={busy||disabled} onClick={()=>void load()}>Đọc entity từ engine</button>
  <button disabled={busy||disabled} onClick={()=>void render()}>Render native Model</button>
  {frame&&image&&<><div><button disabled={busy||disabled} onClick={()=>zoom(.5)}>Zoom +</button><button disabled={busy||disabled} onClick={()=>zoom(2)}>Zoom −</button><button disabled={busy||disabled} onClick={()=>void render()}>Fit</button><button disabled={busy||disabled||!selected} onClick={()=>void render()}>Render đánh dấu entity</button></div>
  <svg ref={picture} viewBox={`0 0 ${frame.width} ${frame.height}`} style={{width:"100%",maxHeight:600}} role="img" aria-label="OpenVietCAD native render">
   <image href={image} width={frame.width} height={frame.height}/>
   {frame.entities.map(e=><rect key={e.handle} x={e.bounds[0]} y={e.bounds[1]} width={Math.max(4,e.bounds[2]-e.bounds[0])} height={Math.max(4,e.bounds[3]-e.bounds[1])} fill="transparent" stroke={selected===e.handle?"#f59e0b":"transparent"} strokeWidth={2} style={{cursor:"pointer"}} onClick={()=>setSelected(e.handle)}><title>{e.handle} · {e.type} · {e.layer}</title></rect>)}
  </svg><p>Ảnh native CPU, chọn qua khung entity; không phải WebGPU tương tác thời gian thực.</p></>}

  {sha&&<><label>Entity <select value={selected} disabled={busy||disabled} onChange={e=>setSelected(e.target.value)}>{entities.map(v=><option key={v.handle} value={v.handle}>{v.handle} · {v.type} · {v.layer}</option>)}</select></label>
  <label>Thao tác <select value={mode} disabled={busy||disabled} onChange={e=>changeMode(e.target.value as EngineEdit["type"])}><option value="move">Di chuyển</option><option value="rotate">Xoay</option><option value="scale">Scale đều</option></select></label>
  {labels.map((l,i)=><label key={l}>{l}<input type="number" step="any" value={values[i]??""} disabled={busy||disabled} onChange={e=>setValues(old=>old.map((v,j)=>j===i?e.target.value:v))}/></label>)}
  <button disabled={busy||disabled||!selected} onClick={()=>void commit()}>Tạo phiên bản CAD đã xác minh</button>
  <button disabled={busy||disabled||!selected||steps.length>=16} onClick={queue}>Thêm lệnh vào chuỗi</button>
  <button disabled={busy||disabled||steps.length>=16||!steps.length} onClick={()=>setSteps(s=>[...s,{type:"undo"}])}>Thêm Undo</button>
  <button disabled={busy||disabled||steps.length>=16||!steps.length} onClick={()=>setSteps(s=>[...s,{type:"redo"}])}>Thêm Redo</button>
  {steps.length>0&&<><ol>{steps.map((s,i)=><li key={i}>{s.type==="transform"?s.entity+" · "+s.edit.type:s.type}</li>)}</ol><button disabled={busy||disabled} onClick={()=>setSteps(s=>s.slice(0,-1))}>Bỏ lệnh cuối</button><button disabled={busy||disabled} onClick={()=>void applyBatch()}>Chạy chuỗi native ({steps.length}/16)</button></>}</>}
  {layer&&<details><summary>Tạo CAD từ GIS (bản vẽ chưa liên kết)</summary>
   <label>UUID feature trong lớp đang chọn <input value={feature} onChange={e=>setFeature(e.target.value)} disabled={busy||disabled}/></label>
   <label>Kiểu CAD <select value={createMode} onChange={e=>setCreateMode(e.target.value as GisCreate["type"])}>{["point","line","polyline","hatch","circle","arc","block"].map(t=><option key={t}>{t}</option>)}</select></label>
   {(createMode==="circle"||createMode==="arc")&&<label>Bán kính đơn vị CAD <input type="number" value={radius} onChange={e=>setRadius(e.target.value)}/></label>}
   {createMode==="arc"&&angles.map((a,i)=><label key={i}>{i?"Góc cuối":"Góc đầu"}<input type="number" value={a} onChange={e=>setAngles(old=>old.map((v,j)=>i===j?e.target.value:v))}/></label>)}
   {createMode==="block"&&<><label>Block đã tồn tại<input value={block} onChange={e=>setBlock(e.target.value)}/></label><label>Scale<input type="number" value={scale} onChange={e=>setScale(e.target.value)}/></label><label>Rotation<input type="number" value={rotation} onChange={e=>setRotation(e.target.value)}/></label></>}
   <button disabled={busy||disabled||!feature.trim()} onClick={()=>void create()}>Tạo entity bằng engine native</button>
  </details>}
  {busy&&<p role="status">Đang chạy engine native…</p>}{error&&<p role="alert">{error}</p>}
 </details>
}
