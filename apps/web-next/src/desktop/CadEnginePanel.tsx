import {useEffect,useRef,useState} from "react";
import {nativeCad,type EngineEdit,type EngineStep,type GisCreate,type NativeFrame,type CaptureRenderer,type NativeHistoryNavigation} from "./transport";
type Entity={handle:string;type:string;layer:string};
export default function CadEnginePanel({handle,asset,revision,layer,sourceEpsg,onChanged,disabled=false}:{handle:string;asset:string;revision:string;layer:string;sourceEpsg:number;onChanged:()=>Promise<void>;disabled?:boolean}){
 const [entities,setEntities]=useState<Entity[]>([]),[sha,setSha]=useState(""),[selected,setSelected]=useState(""),[mode,setMode]=useState<EngineEdit["type"]>("move"),[values,setValues]=useState(["0","0"]),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 const [nav,setNav]=useState<NativeHistoryNavigation>();
 const [receipt,setReceipt]=useState<EngineStep[]|null>(null);
 const [frame,setFrame]=useState<NativeFrame>(),[image,setImage]=useState(""),[steps,setSteps]=useState<EngineStep[]>([]);
 const [feature,setFeature]=useState(""),[createMode,setCreateMode]=useState<GisCreate["type"]>("point"),[radius,setRadius]=useState("1"),[angles,setAngles]=useState(["0","90"]),[block,setBlock]=useState(""),[scale,setScale]=useState("1"),[rotation,setRotation]=useState("0");
 const picture=useRef<SVGSVGElement>(null);
 const dialog=useRef<HTMLDialogElement>(null);
 const [entityQuery,setEntityQuery]=useState(""),[entityLayer,setEntityLayer]=useState("");
 const currentEntity=entities.find(e=>e.handle===selected);
 const filtered=entities.filter(e=>(!entityLayer||e.layer===entityLayer)&&[e.handle,e.type,e.layer].some(v=>v.toLowerCase().includes(entityQuery.toLowerCase())));
 const layers=[...new Set(entities.map(e=>e.layer))].sort();
 const [renderer,setRenderer]=useState<CaptureRenderer>("cpu");
 const pan=useRef<{id:number;x:number;y:number}|null>(null);
 const [shift,setShift]=useState<[number,number]>([0,0]);
 const pixel=(x:number,y:number)=>{const m=picture.current?.getScreenCTM();return m?new DOMPoint(x,y).matrixTransform(m.inverse()):null};

 useEffect(()=>{if(!frame){setImage("");return}const url=URL.createObjectURL(new Blob([Uint8Array.from(frame.png)],{type:"image/png"}));setImage(url);return()=>URL.revokeObjectURL(url)},[frame]);
 const epoch=useRef(0),lock=useRef(false),mounted=useRef(true);
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false}},[]);
 useEffect(()=>{epoch.current++;setEntities([]);setSha("");setSelected("");setEntityQuery("");setEntityLayer("");setError("");setReceipt(null);setFrame(undefined);setSteps([]);setShift([0,0]);pan.current=null;return()=>{epoch.current++}},[handle,asset,revision]);
 useEffect(()=>{let live=true;setNav(undefined);void nativeCad.engineNavigation(handle,asset,revision).then(v=>{if(live)setNav(v)}).catch(()=>{});return()=>{live=false}},[handle,asset,revision]);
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
  if(!sha&&!window.confirm("Render bản sao bằng OpenVietCAD native? Chỉ dùng bản vẽ đáng tin cậy."))return;
  const f=await nativeCad.engineCapture(handle,asset,revision,bounds,selected||null,renderer);
  if(g===epoch.current){setFrame(f);setSha(f.sha256);setEntities(old=>{const all=new Map(old.map(e=>[e.handle,e]));for(const e of f.entities)all.set(e.handle,e);return [...all.values()]})}
 });
 const zoom=(factor:number,delta:[number,number]=[0,0])=>{
  if(!frame)return;const [a,b,c,d,x,y]=frame.pixel_to_world;
  const corners=[[0,0],[frame.width,0],[0,frame.height],[frame.width,frame.height]].map(([u,v])=>[a*u+b*v+x,c*u+d*v+y]);
  const minX=Math.min(...corners.map(p=>p[0])),maxX=Math.max(...corners.map(p=>p[0])),minY=Math.min(...corners.map(p=>p[1])),maxY=Math.max(...corners.map(p=>p[1]));
  const cx=(minX+maxX)/2-a*delta[0]-b*delta[1],cy=(minY+maxY)/2-c*delta[0]-d*delta[1],dx=(maxX-minX)*factor/2,dy=(maxY-minY)*factor/2;
  void render([cx-dx,cy-dy,cx+dx,cy+dy])
 };
 const queue=()=>{const edit=makeEdit();if(edit&&steps.length<16)setSteps(old=>[...old,{type:"transform",entity:selected,edit}])};
 const applyBatch=()=>run(async g=>{
  if(!sha||!steps.length||!window.confirm("Thực thi toàn bộ chuỗi lệnh trong một phiên native? Nếu một bước lỗi, không xuất bản CAD."))return;
  await nativeCad.engineBatch(handle,asset,revision,sha,steps);
  if(g===epoch.current){setSteps([]);setFrame(undefined);setSha("");setSelected("");setEntities([])}
  if(mounted.current)await onChanged();
 });
 const navigate=(redo:boolean)=>run(async g=>{
  if(!sha||!window.confirm("Phát lại nhật ký native và "+(redo?"Redo":"Undo")+" trên bản sao? Nếu bản dựng không khớp, từ chối ghi."))return;
  await nativeCad.engineBatch(handle,asset,revision,sha,[{type:redo?"redo":"undo"}]);
  if(g===epoch.current){setSteps([]);setFrame(undefined);setSha("");setSelected("");setEntities([])}
  if(mounted.current)await onChanged()
 });
 const create=()=>run(async g=>{
  if(!layer||!feature||!Number.isInteger(sourceEpsg)||sourceEpsg<=0)return;
  const kind:GisCreate=createMode==="circle"?{type:createMode,radius:Number(radius)}:createMode==="arc"?{type:createMode,radius:Number(radius),start:Number(angles[0]),end:Number(angles[1])}:createMode==="block"?{type:createMode,name:block,scale:Number(scale),rotation:Number(rotation)}:{type:createMode};
  if(!window.confirm("Tạo entity CAD từ feature GIS (EPSG:"+sourceEpsg+")? Bán kính dùng đơn vị bản vẽ. Nếu CAD đang liên kết, chỉ chấp nhận kiểu hình học tương đương và giữ UUID nguồn; cần tắt auto sync khi chọn tạo native."))return;
  const r=await nativeCad.engineCreateFromGis(handle,asset,revision,layer,feature.trim(),sourceEpsg,kind);
  if(g===epoch.current){setError("Đã tạo Handle "+r.entity);setFrame(undefined)}
  if(mounted.current)await onChanged()
 });
 return <><button disabled={disabled} onClick={()=>dialog.current?.showModal()}>Mở không gian biên tập CAD</button>
 <dialog className="studio-survey-dialog studio-cad-dialog" ref={dialog} aria-label="Biên tập bản vẽ CAD" onCancel={e=>{if(busy||steps.length){e.preventDefault();setError("Hoàn tất hoặc bỏ chuỗi lệnh trước khi đóng.")}}}>
 <header className="studio-survey-header"><strong>OpenVietGIS Studio · CAD</strong><span>{asset.slice(0,8)} · {entities.length} entity · {currentEntity?.type??"Chưa chọn đối tượng"}</span><button disabled={busy||steps.length>0} onClick={()=>dialog.current?.close()}>Đóng</button></header>
 <div className="studio-ribbon" role="toolbar" aria-label="Lệnh CAD">
 <div className="studio-ribbon-group"><span>Bản vẽ</span><button disabled={busy||disabled} onClick={()=>void load()}>Đọc entity</button><button disabled={busy||disabled} onClick={()=>void render()}>Render Model</button></div>
 <div className="studio-ribbon-group"><span>Khung nhìn</span><button disabled={!frame||busy||disabled} onClick={()=>zoom(.5)}>Phóng to</button><button disabled={!frame||busy||disabled} onClick={()=>zoom(2)}>Thu nhỏ</button><button disabled={busy||disabled} onClick={()=>void render()}>Fit</button></div>
 <div className="studio-ribbon-group"><span>Biến đổi</span>{(["move","rotate","scale"] as const).map(m=><button key={m} disabled={!sha||busy||disabled} aria-pressed={mode===m} onClick={()=>changeMode(m)}>{{move:"Move",rotate:"Rotate",scale:"Scale"}[m]}</button>)}</div>
 <div className="studio-ribbon-group"><span>Lịch sử</span><button disabled={busy||disabled||!sha||!nav?.undo||nav.commands>=nav.limit} onClick={()=>void navigate(false)}>Undo</button><button disabled={busy||disabled||!sha||!nav?.redo||nav.commands>=nav.limit} onClick={()=>void navigate(true)}>Redo</button></div>
 </div>
 <div className="studio-cad-body"><aside className="studio-survey-list"><h3>Đối tượng</h3><input aria-label="Tìm entity" placeholder="Handle, loại, lớp…" value={entityQuery} onChange={e=>setEntityQuery(e.target.value)}/><select aria-label="Lọc lớp CAD" value={entityLayer} onChange={e=>setEntityLayer(e.target.value)}><option value="">Tất cả lớp</option>{layers.map(l=><option key={l}>{l}</option>)}</select><div className="studio-survey-camera-list">{filtered.map(e=><button key={e.handle} disabled={busy||disabled} aria-pressed={selected===e.handle} onClick={()=>setSelected(e.handle)}><strong>{e.type} · {e.handle}</strong><small>{e.layer}</small></button>)}</div></aside>
 <div className="studio-cad-canvas">
  {!frame&&<p role="status">Chọn Render Model để xem bản vẽ từ Engine native.</p>}{frame&&image&&<>
  <svg ref={picture} viewBox={`0 0 ${frame.width} ${frame.height}`} role="application" aria-label="OpenVietCAD native render" className="studio-cad-model" style={{width:"100%",touchAction:"none"}}
    onWheel={e=>{if(busy||disabled||pan.current||e.deltaY===0)return;zoom(e.deltaY>0?1.2:1/1.2)}}
    onPointerDown={e=>{if(busy||disabled||e.button!==1)return;const p=pixel(e.clientX,e.clientY);if(!p)return;pan.current={id:e.pointerId,x:p.x,y:p.y};e.currentTarget.setPointerCapture(e.pointerId);e.preventDefault()}}
    onPointerMove={e=>{const d=pan.current,p=pixel(e.clientX,e.clientY);if(d&&p&&d.id===e.pointerId)setShift([p.x-d.x,p.y-d.y])}}
    onPointerUp={e=>{const d=pan.current,p=pixel(e.clientX,e.clientY);if(!d||d.id!==e.pointerId)return;pan.current=null;setShift([0,0]);if(e.currentTarget.hasPointerCapture(e.pointerId))e.currentTarget.releasePointerCapture(e.pointerId);if(p)zoom(1,[p.x-d.x,p.y-d.y])}}
    onPointerCancel={()=>{pan.current=null;setShift([0,0])}}>
   <g transform={`translate(${shift[0]} ${shift[1]})`}>
   <image href={image} width={frame.width} height={frame.height}/>
   {frame.entities.map(e=><rect key={e.handle} x={e.bounds[0]} y={e.bounds[1]} width={Math.max(4,e.bounds[2]-e.bounds[0])} height={Math.max(4,e.bounds[3]-e.bounds[1])} fill="transparent" stroke={selected===e.handle?"#f59e0b":"transparent"} strokeWidth={2} style={{cursor:"pointer"}} onClick={()=>setSelected(e.handle)}><title>{e.handle} · {e.type} · {e.layer}</title></rect>)}
  </g></svg><p>Renderer: {frame.renderer}{frame.gpu_software?" · software GPU":""}{frame.gpu_fallback?" · fallback":""}. {frame.reused?" · phiên render tái sử dụng":" · phiên render mới"} · {frame.render_ms} ms (engine) / {frame.request_ms} ms (host). Kéo nút giữa để pan; cuộn để zoom. Render theo khung, không phải GPU canvas liên tục.</p></>}

 </div><aside className="studio-survey-control"><h3>Thuộc tính và lệnh</h3>{currentEntity&&<p>Handle: {currentEntity.handle} · {currentEntity.type} · Lớp {currentEntity.layer}</p>}
  <p>DWG/DXF: di chuyển, xoay và scale entity bằng engine gốc. Tối đa 512 entity; từ chối thay đổi phụ thuộc ngoài entity được chọn. Bản lưu phải vượt qua save_verified.</p>
  <button disabled={busy||disabled} onClick={()=>void load()}>Đọc entity từ engine</button>
  <button disabled={busy||disabled} onClick={()=>void run(async g=>{const r=await nativeCad.engineCommands(handle,asset,revision);if(g===epoch.current){setReceipt(r);if(!r)setError("Phiên bản này không có nhật ký chuỗi lệnh native")}})}>Xem nhật ký lệnh đã lưu</button>
  {receipt&&<ol>{receipt.map((s,i)=><li key={i}>{s.type==="transform"?s.entity+" · "+JSON.stringify(s.edit):s.type}</li>)}</ol>}
  <label>Renderer <select value={renderer} disabled={busy||disabled} onChange={e=>setRenderer(e.target.value as CaptureRenderer)}><option value="cpu">CPU (deterministic)</option><option value="gpu">GPU native (yêu cầu adapter)</option><option value="auto">Auto</option></select></label>
  <button disabled={busy||disabled} onClick={()=>void render()}>Render native Model</button>
  {nav&&nav.commands>0&&<p>Stack native: {nav.position}/{nav.length-1} · {nav.commands}/{nav.limit} lệnh phát lại. <button disabled={busy||disabled||!sha||!nav.undo||nav.commands>=nav.limit} onClick={()=>void navigate(false)}>Undo phiên trước</button><button disabled={busy||disabled||!sha||!nav.redo||nav.commands>=nav.limit} onClick={()=>void navigate(true)}>Redo phiên trước</button></p>}
  {sha&&<><label>Entity <select value={selected} disabled={busy||disabled} onChange={e=>setSelected(e.target.value)}>{entities.map(v=><option key={v.handle} value={v.handle}>{v.handle} · {v.type} · {v.layer}</option>)}</select></label>
  <label>Thao tác <select value={mode} disabled={busy||disabled} onChange={e=>changeMode(e.target.value as EngineEdit["type"])}><option value="move">Di chuyển</option><option value="rotate">Xoay</option><option value="scale">Scale đều</option></select></label>
  {labels.map((l,i)=><label key={l}>{l}<input type="number" step="any" value={values[i]??""} disabled={busy||disabled} onChange={e=>setValues(old=>old.map((v,j)=>j===i?e.target.value:v))}/></label>)}
  <button disabled={busy||disabled||!makeEdit()} onClick={()=>void commit()}>Tạo phiên bản CAD đã xác minh</button>
  <button disabled={busy||disabled||!makeEdit()||steps.length>=16} onClick={queue}>Thêm lệnh vào chuỗi</button>
  <button disabled={busy||disabled||steps.length>=16||(!steps.length&&!nav?.undo)} onClick={()=>setSteps(s=>[...s,{type:"undo"}])}>Thêm Undo</button>
  <button disabled={busy||disabled||steps.length>=16||(!steps.length&&!nav?.redo)} onClick={()=>setSteps(s=>[...s,{type:"redo"}])}>Thêm Redo</button>
  {steps.length>0&&<><ol>{steps.map((s,i)=><li key={i}>{s.type==="transform"?s.entity+" · "+s.edit.type:s.type}</li>)}</ol><button disabled={busy||disabled} onClick={()=>setSteps(s=>s.slice(0,-1))}>Bỏ lệnh cuối</button><button disabled={busy||disabled} onClick={()=>void applyBatch()}>Chạy chuỗi native ({steps.length}/16)</button></>}</>}
  {layer&&<details><summary>Tạo CAD từ GIS (giữ UUID khi liên kết)</summary>
   <label>UUID feature trong lớp đang chọn <input value={feature} onChange={e=>setFeature(e.target.value)} disabled={busy||disabled}/></label>
   <label>Kiểu CAD <select value={createMode} onChange={e=>setCreateMode(e.target.value as GisCreate["type"])}>{["point","line","polyline","hatch","circle","arc","block"].map(t=><option key={t}>{t}</option>)}</select></label>
   {(createMode==="circle"||createMode==="arc")&&<label>Bán kính đơn vị CAD <input type="number" value={radius} onChange={e=>setRadius(e.target.value)}/></label>}
   {createMode==="arc"&&angles.map((a,i)=><label key={i}>{i?"Góc cuối":"Góc đầu"}<input type="number" value={a} onChange={e=>setAngles(old=>old.map((v,j)=>i===j?e.target.value:v))}/></label>)}
   {createMode==="block"&&<><label>Block đã tồn tại<input value={block} onChange={e=>setBlock(e.target.value)}/></label><label>Scale<input type="number" value={scale} onChange={e=>setScale(e.target.value)}/></label><label>Rotation<input type="number" value={rotation} onChange={e=>setRotation(e.target.value)}/></label></>}
   <button disabled={busy||disabled||!feature.trim()} onClick={()=>void create()}>Tạo entity bằng engine native</button>
  </details>}
  {steps.length>0&&<button disabled={busy||disabled} onClick={()=>{if(window.confirm("Bỏ chuỗi lệnh chưa thực thi?"))setSteps([])}}>Bỏ toàn bộ chuỗi</button>}
  {frame&&<button disabled={busy||disabled} onClick={()=>void run(async g=>{await nativeCad.engineCloseViewport(handle);if(g===epoch.current)setFrame(undefined)})}>Giải phóng viewport</button>}
  {busy&&<p role="status">Đang chạy engine native…</p>}{error&&<p role="alert">{error}</p>}
 </aside></div></dialog></>
}
