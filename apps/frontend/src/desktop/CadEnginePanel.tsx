import {useEffect,useRef,useState,type KeyboardEvent} from "react";
import {nativeCad,type EngineEdit,type EngineStep,type GisCreate,type NativeFrame,type CaptureRenderer,type NativeHistoryNavigation} from "../platform/desktop";
import {cadHandle,validateCadEdit,validateCadCreation,parseCadCommand,cadHistoryAfter,cadViewBounds,cadWorldPoint,cadPixelPoint,cadDistance,type CadXY} from "./cad-engine-tools";
import {registerSurface} from "@openvietgis/ui-react/workbench/surfaces";
type Entity={handle:string;type:string;layer:string};
const fmt=(v:number)=>v.toLocaleString("vi-VN",{maximumFractionDigits:6});
const stepLabel=(step:EngineStep)=>{
 if(step.type!=="transform")return step.type.toUpperCase();
 const e=step.edit;
 return step.entity+" · "+(e.type==="move"?`MOVE ${e.dx} ${e.dy}`:e.type==="rotate"?`ROTATE ${e.x} ${e.y} ${e.angle}`:`SCALE ${e.x} ${e.y} ${e.factor}`);
};
export default function CadEnginePanel({handle,asset,revision,layer,sourceEpsg,onChanged,disabled=false}:{handle:string;asset:string;revision:string;layer:string;sourceEpsg:number;onChanged:()=>Promise<void>;disabled?:boolean}){
 const [entities,setEntities]=useState<Entity[]>([]),[sha,setSha]=useState(""),[selected,setSelected]=useState(""),[mode,setMode]=useState<EngineEdit["type"]>("move"),[values,setValues]=useState(["0","0"]),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 const [nav,setNav]=useState<NativeHistoryNavigation>(),[navFailed,setNavFailed]=useState(false);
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
 const [shift,setShift]=useState<CadXY>([0,0]);
 const [commandText,setCommandText]=useState(""),[commandNotice,setCommandNotice]=useState("");
 const [measuring,setMeasuring]=useState(false),[measurePoints,setMeasurePoints]=useState<CadXY[]>([]);
 const [cursor,setCursor]=useState<CadXY|null>(null);
 const spacePan=useRef(false),suppressClick=useRef(false);
 const history=cadHistoryAfter(nav,steps);
 const canQueue=(step:EngineStep)=>!!sha&&!busy&&!disabled&&!!cadHistoryAfter(nav,[...steps,step]);
 const activeMeasure=frame?measurePoints.map(p=>cadPixelPoint(frame.pixel_to_world,p)):[];
 const inside=(p:DOMPoint|null)=>!!frame&&!!p&&p.x>=0&&p.x<=frame.width&&p.y>=0&&p.y<=frame.height;
 const pixel=(x:number,y:number)=>{const m=picture.current?.getScreenCTM();return m?new DOMPoint(x,y).matrixTransform(m.inverse()):null};

 useEffect(()=>{if(!frame){setImage("");return}const url=URL.createObjectURL(new Blob([Uint8Array.from(frame.png)],{type:"image/png"}));setImage(url);return()=>URL.revokeObjectURL(url)},[frame]);
 const epoch=useRef(0),lock=useRef(false),mounted=useRef(true);
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false}},[]);
 useEffect(()=>{epoch.current++;setEntities([]);setSha("");setSelected("");setEntityQuery("");setEntityLayer("");setError("");setReceipt(null);setFrame(undefined);setSteps([]);setShift([0,0]);setCommandText("");setCommandNotice("");setMeasuring(false);setMeasurePoints([]);setCursor(null);pan.current=null;spacePan.current=false;suppressClick.current=false;return()=>{epoch.current++}},[handle,asset,revision]);
 useEffect(()=>{let live=true;setNav(undefined);setNavFailed(false);void nativeCad.engineNavigation(handle,asset,revision).then(v=>{if(live)setNav(v)}).catch(()=>{if(live)setNavFailed(true)});return()=>{live=false}},[handle,asset,revision]);
 const run=async(f:(g:number)=>Promise<void>)=>{if(lock.current||disabled)return;lock.current=true;setBusy(true);setError("");const g=epoch.current;try{await f(g)}catch(e){if(g===epoch.current)setError(String(e))}finally{lock.current=false;if(mounted.current)setBusy(false)}};
 const load=()=>run(async g=>{
  if(!window.confirm("Mở bản sao trong OpenVietCAD native headless? Chỉ sử dụng bản vẽ bạn tin cậy."))return;
  const r=await nativeCad.engineEntities(handle,asset,revision);
  if(g===epoch.current){setEntities(r.entities);setSha(r.sha256);setSelected(r.entities[0]?.handle??"")}
 });
 const labels=mode==="move"?["ΔX","ΔY"]:mode==="rotate"?["Tâm X","Tâm Y","Góc (°)"]:["Tâm X","Tâm Y","Hệ số"];
 const changeMode=(v:EngineEdit["type"])=>{setMode(v);setValues(v==="move"?["0","0"]:v==="rotate"?["0","0","90"]:["0","0","2"])};
 const makeEdit=():EngineEdit|null=>selected&&sha&&cadHandle(selected)&&entities.some(e=>e.handle===selected)?validateCadEdit(mode,values):null;
 const draftEdit=makeEdit(),draftStep:EngineStep|null=draftEdit?{type:"transform",entity:selected,edit:draftEdit}:null;
 const creation=validateCadCreation(createMode,{radius,angles,block,scale,rotation});
 const canCreate=!!layer&&/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(feature.trim())&&Number.isSafeInteger(sourceEpsg)&&sourceEpsg>0&&sourceEpsg<=0xffffffff&&!!creation;
 const clearVersion=()=>{setEntities([]);setSha("");setSelected("");setFrame(undefined);setSteps([]);setNav(undefined);setReceipt(null);setMeasurePoints([]);setMeasuring(false);setCursor(null);setCommandNotice("")};
 const commit=()=>run(async g=>{
  const edit=makeEdit();if(!edit||steps.length||!cadHistoryAfter(nav,[{type:"transform",entity:selected,edit}]))return;
  if(!window.confirm("Chạy phép biến đổi trong OpenVietCAD Engine và chỉ nhận bản lưu đã kiểm tra? File gốc không đổi."))return;
  await nativeCad.engineTransform(handle,asset,revision,sha,selected,edit);
  if(g===epoch.current&&mounted.current){clearVersion();await onChanged()}
 });
 const render=(bounds:number[]|null=null)=>run(async g=>{
  if(!sha&&!window.confirm("Render bản sao bằng OpenVietCAD native? Chỉ dùng bản vẽ đáng tin cậy."))return;
  const f=await nativeCad.engineCapture(handle,asset,revision,bounds,selected||null,renderer);
  if(g===epoch.current){setFrame(f);setSha(f.sha256);setCursor(null);setEntities(old=>{const all=new Map(old.map(e=>[e.handle,e]));for(const e of f.entities)all.set(e.handle,e);return [...all.values()]})}
 });
 const zoom=(factor:number,delta:CadXY=[0,0],anchor?:CadXY)=>{
  if(!frame)return;
  const bounds=cadViewBounds(frame,factor,anchor,delta);
  if(bounds)void render(bounds);else setError("Khung nhìn CAD vượt giới hạn tọa độ.");
 };
 const append=(step:EngineStep)=>{
  if(!canQueue(step)){setError("Chuỗi lệnh vượt giới hạn hoặc Undo/Redo không khả dụng.");return false}
  setSteps(old=>[...old,step]);setError("");return true;
 };
 const queue=()=>{if(draftStep)append(draftStep)};
 const measure=()=>{if(!frame)return;setMeasuring(true);setMeasurePoints([]);setCommandNotice("Chọn hai vị trí trên khung nhìn để đo trong đơn vị bản vẽ.")};
 const executeCommand=()=>{
  if(busy||disabled||!commandText.trim())return;
  try{
   const command=parseCadCommand(commandText,selected);
   if(command.kind==="step"){
    const step=command.step;
    if(step.type==="transform"&&!entities.some(e=>e.handle===step.entity))throw Error("Handle không có trong danh sách đối tượng đã đọc.");
    if(!append(step))return;
    setCommandNotice("Đã thêm lệnh vào chuỗi. Chưa ghi bản vẽ.");
   }else if(command.kind==="fit"){if(!frame)throw Error("Hãy render bản vẽ trước.");void render();}
   else if(command.kind==="measure"){if(!frame)throw Error("Hãy render bản vẽ trước.");measure();}
   else {
    if(!entities.some(e=>e.handle===command.handle))throw Error("Handle không có trong danh sách đối tượng đã đọc.");
    setSelected(command.handle);setCommandNotice("Đã chọn Handle "+command.handle);
   }
   setCommandText("");setError("");
  }catch(e){setError(e instanceof Error?e.message:String(e))}
 };
 const canvasKey=(e:KeyboardEvent<SVGSVGElement>)=>{
  if(e.code==="Space"){spacePan.current=true;e.preventDefault();e.stopPropagation();}
  if(e.key==="Escape"&&measuring){e.preventDefault();e.stopPropagation();setMeasuring(false);setMeasurePoints([]);setCommandNotice("")}
 };
 const applyBatch=()=>run(async g=>{
  if(!sha||!steps.length||!history||!window.confirm("Thực thi toàn bộ chuỗi lệnh trong một phiên native? Nếu một bước lỗi, không xuất bản CAD."))return;
  await nativeCad.engineBatch(handle,asset,revision,sha,steps);
  if(g===epoch.current&&mounted.current){clearVersion();await onChanged()}
 });
 const navigate=(redo:boolean)=>run(async g=>{
  if(!sha||steps.length||!cadHistoryAfter(nav,[{type:redo?"redo":"undo"}])||!window.confirm("Phát lại nhật ký native và "+(redo?"Redo":"Undo")+" trên bản sao? Nếu bản dựng không khớp, từ chối ghi."))return;
  await nativeCad.engineBatch(handle,asset,revision,sha,[{type:redo?"redo":"undo"}]);
  if(g===epoch.current&&mounted.current){clearVersion();await onChanged()}
 });
 const create=()=>run(async g=>{
  if(!canCreate||!creation||steps.length)return;
  const kind=creation;
  if(!window.confirm("Tạo entity CAD từ feature GIS (EPSG:"+sourceEpsg+")? Bán kính dùng đơn vị bản vẽ. Nếu CAD đang liên kết, chỉ chấp nhận kiểu hình học tương đương và giữ UUID nguồn; cần tắt auto sync khi chọn tạo native."))return;
  const r=await nativeCad.engineCreateFromGis(handle,asset,revision,layer,feature.trim(),sourceEpsg,kind);
  if(g===epoch.current&&mounted.current){clearVersion();setCommandNotice("Đã tạo Handle "+r.entity);await onChanged()}
 });
 // Native top-layer modal (backdrop, trap, guarded Escape) holding an engine command chain; it joins the
 // surface registry only while open so map shortcuts stay blocked behind it and nothing else stacks above it.
 const openEditor=()=>{const d=dialog.current;if(!d)return;d.showModal();const off=registerSurface("cad.engine-editor","modal",d);d.addEventListener("close",off,{once:true})};
 const ribbonOff=busy||disabled,undoOff=ribbonOff||!sha||!!steps.length;
 const endMeasure=()=>{setMeasuring(false);setMeasurePoints([]);setCommandNotice("")};
 // Workstation layout: ribbon panels titled under their tools, model space with status bar and command line, properties palette.
 return <><button disabled={disabled} onClick={openEditor}>Mở không gian biên tập CAD</button>
 <dialog className="studio-survey-dialog studio-cad-dialog" ref={dialog} aria-label="Biên tập bản vẽ CAD" onCancel={e=>{if(busy||steps.length){e.preventDefault();setError("Hoàn tất hoặc bỏ chuỗi lệnh trước khi đóng.")}}}>
 <header className="studio-survey-header"><strong>OpenVietGIS Studio · CAD</strong><span>{asset.slice(0,8)} · {entities.length} entity · {currentEntity?.type??"Chưa chọn đối tượng"}{steps.length>0?" · "+steps.length+" lệnh chờ":""}</span><button disabled={busy||steps.length>0} title={steps.length?"Chạy hoặc bỏ chuỗi lệnh trước khi đóng":"Đóng không gian CAD (Esc)"} onClick={()=>dialog.current?.close()}>Đóng</button></header>
 <div className="studio-ribbon studio-cad-ribbon" role="toolbar" aria-label="Lệnh CAD">
 <div className="studio-ribbon-group" role="group" aria-label="Bản vẽ"><div className="studio-cad-tools"><button disabled={ribbonOff} title="Đọc danh sách entity từ OpenVietCAD Engine" onClick={()=>void load()}>Đọc entity</button><button disabled={ribbonOff} title="Render toàn bộ Model · Lệnh: FIT" onClick={()=>void render()}>Render Model</button><label className="studio-cad-field">Renderer<select value={renderer} disabled={ribbonOff} onChange={e=>setRenderer(e.target.value as CaptureRenderer)}><option value="cpu">CPU (deterministic)</option><option value="gpu">GPU native (yêu cầu adapter)</option><option value="auto">Auto</option></select></label></div><span aria-hidden="true">Bản vẽ</span></div>
 <div className="studio-ribbon-group" role="group" aria-label="Khung nhìn"><div className="studio-cad-tools"><button disabled={!frame||ribbonOff} title="Phóng to · cuộn chuột trên khung nhìn" onClick={()=>zoom(.5)}>Phóng to</button><button disabled={!frame||ribbonOff} title="Thu nhỏ · cuộn chuột trên khung nhìn" onClick={()=>zoom(2)}>Thu nhỏ</button><button disabled={ribbonOff} title="Vừa toàn bản vẽ · Lệnh: FIT" onClick={()=>void render()}>Fit</button><button disabled={!frame||ribbonOff} title="Đóng phiên render native, giữ danh sách entity" onClick={()=>void run(async g=>{await nativeCad.engineCloseViewport(handle);if(g===epoch.current)setFrame(undefined)})}>Giải phóng viewport</button></div><span aria-hidden="true">Khung nhìn</span></div>
 <div className="studio-ribbon-group" role="group" aria-label="Tiện ích"><div className="studio-cad-tools"><button disabled={!frame||ribbonOff} aria-pressed={measuring} title="Đo khoảng cách hai điểm · Lệnh: DIST · Esc để thoát" onClick={()=>{if(measuring)endMeasure();else measure()}}>Đo khoảng cách</button></div><span aria-hidden="true">Tiện ích</span></div>
 <div className="studio-ribbon-group" role="group" aria-label="Sửa đổi"><div className="studio-cad-tools">{(["move","rotate","scale"] as const).map(m=><button key={m} disabled={!sha||ribbonOff} aria-pressed={mode===m} title={"Lệnh: "+m.toUpperCase()} onClick={()=>changeMode(m)}>{{move:"Move",rotate:"Rotate",scale:"Scale"}[m]}</button>)}</div><span aria-hidden="true">Sửa đổi</span></div>
 <div className="studio-ribbon-group" role="group" aria-label="Lịch sử"><div className="studio-cad-tools"><button disabled={undoOff||!cadHistoryAfter(nav,[{type:"undo"}])} title="Hoàn tác phiên bản đã lưu · Lệnh: UNDO (xếp hàng)" onClick={()=>void navigate(false)}>Undo</button><button disabled={undoOff||!cadHistoryAfter(nav,[{type:"redo"}])} title="Làm lại phiên bản đã lưu · Lệnh: REDO (xếp hàng)" onClick={()=>void navigate(true)}>Redo</button><button disabled={ribbonOff} title="Xem nhật ký lệnh đã lưu của phiên bản này" onClick={()=>void run(async g=>{const r=await nativeCad.engineCommands(handle,asset,revision);if(g===epoch.current){setReceipt(r);if(!r)setError("Phiên bản này không có nhật ký chuỗi lệnh native")}})}>Nhật ký lệnh</button></div><span aria-hidden="true">Lịch sử</span></div>
 </div>
 <div className="studio-cad-body"><aside className="studio-survey-list" aria-label="Đối tượng"><h3>Đối tượng</h3><input aria-label="Tìm entity" placeholder="Handle, loại, lớp…" value={entityQuery} onChange={e=>setEntityQuery(e.target.value)}/><select aria-label="Lọc lớp CAD" value={entityLayer} onChange={e=>setEntityLayer(e.target.value)}><option value="">Tất cả lớp</option>{layers.map(l=><option key={l}>{l}</option>)}</select><div className="studio-survey-camera-list">{filtered.map(e=><button key={e.handle} disabled={busy||disabled} aria-pressed={selected===e.handle} onClick={()=>setSelected(e.handle)}><strong>{e.type} · {e.handle}</strong><small>{e.layer}</small></button>)}</div>{!entities.length&&<p className="studio-hint">Chọn “Đọc entity” để lấy danh sách đối tượng.</p>}{entities.length>0&&!filtered.length&&<p className="studio-hint">Không có entity khớp bộ lọc.</p>}</aside>
 <div className="studio-cad-canvas">
  <div className="studio-cad-viewport">
  {!frame&&<p className="studio-cad-empty" role="status">Chọn Render Model để xem bản vẽ từ Engine native.</p>}{frame&&image&&<svg ref={picture} viewBox={`0 0 ${frame.width} ${frame.height}`} role="application" tabIndex={0} aria-label="OpenVietCAD native render" className="studio-cad-model" style={{width:"100%",touchAction:"none"}}
    onKeyDown={canvasKey} onKeyUp={e=>{if(e.code==="Space"){spacePan.current=false;e.preventDefault();e.stopPropagation()}}}
    onBlur={()=>{spacePan.current=false}}
    onWheel={e=>{if(busy||disabled||pan.current||e.deltaY===0)return;const p=pixel(e.clientX,e.clientY);zoom(e.deltaY>0?1.2:1/1.2,[0,0],p&&inside(p)?[p.x,p.y]:undefined)}}
    onPointerDown={e=>{if(busy||disabled)return;suppressClick.current=false;const p=pixel(e.clientX,e.clientY);if(!p)return;if(e.button!==1&&!(e.button===0&&spacePan.current))return;pan.current={id:e.pointerId,x:p.x,y:p.y};suppressClick.current=true;e.currentTarget.setPointerCapture(e.pointerId);e.preventDefault()}}
    onPointerMove={e=>{const d=pan.current,p=pixel(e.clientX,e.clientY);if(p){if(d&&d.id===e.pointerId){setShift([p.x-d.x,p.y-d.y]);setCursor(null)}else setCursor(inside(p)?cadWorldPoint(frame.pixel_to_world,[p.x,p.y]):null)}}}
    onPointerUp={e=>{const d=pan.current,p=pixel(e.clientX,e.clientY);if(!d||d.id!==e.pointerId)return;pan.current=null;setShift([0,0]);if(e.currentTarget.hasPointerCapture(e.pointerId))e.currentTarget.releasePointerCapture(e.pointerId);if(p&&(p.x!==d.x||p.y!==d.y))zoom(1,[p.x-d.x,p.y-d.y])}}
    onPointerCancel={()=>{pan.current=null;setShift([0,0]);suppressClick.current=true}}
    onLostPointerCapture={()=>{pan.current=null;setShift([0,0])}}
    onPointerLeave={()=>setCursor(null)}
    onClick={e=>{if(suppressClick.current||!measuring||busy||disabled)return;const p=pixel(e.clientX,e.clientY);const world=p&&inside(p)?cadWorldPoint(frame.pixel_to_world,[p.x,p.y]):null;if(world)setMeasurePoints(old=>old.length>=2?[world]:[...old,world])}}>
   <g transform={`translate(${shift[0]} ${shift[1]})`}>
   <image href={image} width={frame.width} height={frame.height}/>
   {frame.entities.map(e=><rect key={e.handle} x={e.bounds[0]} y={e.bounds[1]} width={Math.max(4,e.bounds[2]-e.bounds[0])} height={Math.max(4,e.bounds[3]-e.bounds[1])} fill="transparent" strokeWidth={2} style={{cursor:"pointer",stroke:selected===e.handle?"var(--ovg-ui-focus)":"transparent"}} onClick={()=>{if(!measuring&&!suppressClick.current&&!busy&&!disabled)setSelected(e.handle)}}><title>{e.handle} · {e.type} · {e.layer}</title></rect>)}
   {measuring&&activeMeasure.length===2&&activeMeasure[0]&&activeMeasure[1]&&<line x1={activeMeasure[0][0]} y1={activeMeasure[0][1]} x2={activeMeasure[1][0]} y2={activeMeasure[1][1]} style={{stroke:"var(--ovg-ui-warning)"}} strokeWidth={2} vectorEffect="non-scaling-stroke" pointerEvents="none"/>}
   {measuring&&activeMeasure.map((p,i)=>p&&<circle key={i} cx={p[0]} cy={p[1]} r={4} style={{fill:"var(--ovg-ui-warning)",stroke:"var(--ovg-ui-surface)"}} pointerEvents="none"/>)}
  </g></svg>}
  </div>
  {measuring&&frame&&<div className="studio-cad-measure" role="group" aria-label="Đo khoảng cách">{measurePoints.map((p,i)=><span key={i}>{i===0?"A":"B"}: X {fmt(p[0])} · Y {fmt(p[1])}</span>)}{measurePoints.length===2&&<p role="status"><strong>Khoảng cách A–B:</strong> {fmt(cadDistance(measurePoints[0]!,measurePoints[1]!))} đơn vị bản vẽ</p>}<button onClick={()=>setMeasurePoints([])}>Xóa phép đo</button><small>Đo từ khung hình native, chưa bắt điểm hình học chính xác; không quy đổi sang mét.</small></div>}
  {frame&&<div className="studio-cad-statusbar"><span aria-live="off">Tọa độ con trỏ (đơn vị bản vẽ): {cursor?fmt(cursor[0])+" / "+fmt(cursor[1]):"—"}</span><span>Renderer: {frame.renderer}{frame.gpu_software?" · software GPU":""}{frame.gpu_fallback?" · fallback":""}</span><span>{frame.reused?"Phiên render tái sử dụng":"Phiên render mới"} · {frame.render_ms} ms (engine) / {frame.request_ms} ms (host)</span><span title="Render theo khung, không phải GPU canvas liên tục.">Pan: nút giữa hoặc Space · Zoom: cuộn</span></div>}
  <form className="studio-cad-commandline" onSubmit={e=>{e.preventDefault();executeCommand()}}>
   {commandNotice&&<p role="status">{commandNotice}</p>}
   <label><span aria-hidden="true">Lệnh:</span><input aria-label="Nhập lệnh CAD" value={commandText} maxLength={180} disabled={busy||disabled} onChange={e=>setCommandText(e.target.value)} placeholder="MOVE 10 5" title="SELECT A1 · MOVE dx dy · ROTATE x y độ · SCALE x y hệ_số · UNDO · REDO · FIT · DIST"/></label>
   <button type="submit" disabled={busy||disabled||!commandText.trim()}>Nhập lệnh</button>
  </form>
 </div><aside className="studio-survey-control studio-cad-properties" aria-label="Thuộc tính và lệnh">
  <section><h3>Thuộc tính</h3>{currentEntity?<p>Handle: {currentEntity.handle} · {currentEntity.type} · Lớp {currentEntity.layer}</p>:<p className="studio-hint">Chưa chọn đối tượng.</p>}</section>
  {sha&&<section><h3>Sửa đổi</h3><label>Entity <select value={selected} disabled={busy||disabled} onChange={e=>setSelected(e.target.value)}>{entities.map(v=><option key={v.handle} value={v.handle}>{v.handle} · {v.type} · {v.layer}</option>)}</select></label>
  <label>Thao tác <select value={mode} disabled={busy||disabled} onChange={e=>changeMode(e.target.value as EngineEdit["type"])}><option value="move">Di chuyển</option><option value="rotate">Xoay</option><option value="scale">Scale đều</option></select></label>
  <div className="studio-cad-fields">{labels.map((l,i)=><label key={l}>{l}<input type="number" step="any" value={values[i]??""} disabled={busy||disabled} onChange={e=>setValues(old=>old.map((v,j)=>j===i?e.target.value:v))}/></label>)}</div>
  {selected&&!draftEdit&&<p className="studio-hint">Nhập tham số hợp lệ và có thay đổi: MOVE khác 0, ROTATE không trùng vòng tròn, SCALE khác 1 hoặc 0.</p>}
  <div className="studio-cad-actions"><button disabled={!draftStep||!canQueue(draftStep)} onClick={queue}>Thêm lệnh vào chuỗi</button><button disabled={busy||disabled||!!steps.length||!draftStep||!cadHistoryAfter(nav,[draftStep])} onClick={()=>void commit()}>Tạo phiên bản CAD đã xác minh</button></div></section>}
  {sha&&<section><h3>Chuỗi lệnh</h3>
  <div className="studio-cad-actions"><button disabled={!canQueue({type:"undo"})} onClick={()=>append({type:"undo"})}>Thêm Undo</button><button disabled={!canQueue({type:"redo"})} onClick={()=>append({type:"redo"})}>Thêm Redo</button></div>
  {history&&<p>Lịch sử dự kiến: {history.position}/{history.length-1} · {history.commands}/{history.limit} lệnh (chưa ghi).</p>}
  {steps.length>0?<><ol>{steps.map((s,i)=><li key={i}>{stepLabel(s)}</li>)}</ol><div className="studio-cad-actions"><button disabled={busy||disabled} onClick={()=>setSteps(s=>s.slice(0,-1))}>Bỏ lệnh cuối</button><button disabled={busy||disabled} onClick={()=>{if(window.confirm("Bỏ chuỗi lệnh chưa thực thi?"))setSteps([])}}>Bỏ toàn bộ chuỗi</button><button className="studio-primary" disabled={busy||disabled||!history||!sha} onClick={()=>void applyBatch()}>Chạy chuỗi native ({steps.length}/16)</button></div></>:<p className="studio-hint">Chưa có lệnh chờ. Lệnh thay đổi được xếp hàng, chỉ ghi khi xác nhận.</p>}
  {!nav&&<p role="status">{navFailed?"Không đọc được lịch sử native; chưa cho phép thay đổi bản vẽ.":"Đang kiểm tra lịch sử native…"}</p>}</section>}
  {(nav&&nav.commands>0||receipt)&&<section><h3>Lịch sử native</h3>{nav&&nav.commands>0&&<><p>Stack native: {nav.position}/{nav.length-1} · {nav.commands}/{nav.limit} lệnh phát lại.</p><div className="studio-cad-actions"><button disabled={busy||disabled||!sha||!nav.undo||nav.commands>=nav.limit} onClick={()=>void navigate(false)}>Undo phiên trước</button><button disabled={busy||disabled||!sha||!nav.redo||nav.commands>=nav.limit} onClick={()=>void navigate(true)}>Redo phiên trước</button></div></>}
  {receipt&&<ol>{receipt.map((s,i)=><li key={i}>{s.type==="transform"?s.entity+" · "+JSON.stringify(s.edit):s.type}</li>)}</ol>}</section>}
  {layer&&<details><summary>Tạo CAD từ GIS (giữ UUID khi liên kết)</summary>
   <label>UUID feature trong lớp đang chọn <input value={feature} onChange={e=>setFeature(e.target.value)} disabled={busy||disabled}/></label>
   <label>Kiểu CAD <select value={createMode} onChange={e=>setCreateMode(e.target.value as GisCreate["type"])}>{["point","line","polyline","hatch","circle","arc","block"].map(t=><option key={t}>{t}</option>)}</select></label>
   {(createMode==="circle"||createMode==="arc")&&<label>Bán kính đơn vị CAD <input type="number" value={radius} onChange={e=>setRadius(e.target.value)}/></label>}
   {createMode==="arc"&&angles.map((a,i)=><label key={i}>{i?"Góc cuối":"Góc đầu"}<input type="number" value={a} onChange={e=>setAngles(old=>old.map((v,j)=>i===j?e.target.value:v))}/></label>)}
   {createMode==="block"&&<><label>Block đã tồn tại<input value={block} onChange={e=>setBlock(e.target.value)}/></label><label>Scale<input type="number" value={scale} onChange={e=>setScale(e.target.value)}/></label><label>Rotation<input type="number" value={rotation} onChange={e=>setRotation(e.target.value)}/></label></>}
   <button disabled={busy||disabled||!!steps.length||!canCreate} onClick={()=>void create()}>Tạo entity bằng engine native</button>
  </details>}
  <details className="studio-cad-help"><summary>Cú pháp lệnh và giới hạn</summary><p><code>SELECT A1 · MOVE dx dy · ROTATE x y độ · SCALE x y hệ_số · UNDO · REDO · FIT · DIST</code></p><p>DWG/DXF: di chuyển, xoay và scale entity bằng engine gốc. Tối đa 512 entity; từ chối thay đổi phụ thuộc ngoài entity được chọn. Bản lưu phải vượt qua save_verified.</p><p>Kéo nút giữa hoặc giữ Space khi khung nhìn được focus để pan; cuộn để zoom tại con trỏ. Render theo khung, không phải GPU canvas liên tục.</p></details>
  {busy&&<p role="status">Đang chạy engine native…</p>}{error&&<p role="alert">{error}</p>}
 </aside></div></dialog></>
}