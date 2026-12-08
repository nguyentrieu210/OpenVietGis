import {uiConfirm} from "./ui-dialog";
import {useEffect,useMemo,useRef,useState,type ReactNode} from "react";
import {ApiClient,ApiError,loadCsrfToken} from "@openvietgis/client-sdk";
import type {CadFileVersion} from "./cad/CadEditorPanel";
import {appendDxf,editDxf,dxfUnitsLabel,parseDxf,visibleDxfShapes,type Drawing,type DxfView,type Kind,type Shape} from "./cad/native-dxf";
import type {ProjectScope} from "@openvietgis/spatial-workspace/session";
import {readCadDraft} from "./cad/CadDraftStorage";
const sha256=async(bytes:ArrayBuffer)=>Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes)),v=>v.toString(16).padStart(2,"0")).join("");
export function NativeDxfPanel({client,path,document,scope,writable,canEdit,close,expire,onBusy,onVerified,snapshot=false,underlay}:{client:ApiClient;path:string;document:CadFileVersion;scope:ProjectScope;writable:boolean;canEdit:boolean;close:()=>void;expire:()=>void;onBusy?:(busy:boolean)=>void;onVerified?:(doc:CadFileVersion)=>void;snapshot?:boolean;underlay?:(view:DxfView)=>ReactNode}){
 const [drawing,setDrawing]=useState<Drawing|null>(null),[text,setText]=useState(""),[baseline,setBaseline]=useState(""),[version,setVersion]=useState(document.version),[message,setMessage]=useState("Đang tải DXF…"),[saving,setSaving]=useState(false),[selected,setSelected]=useState<number|null>(null),[kind,setKind]=useState<Kind>("LINE"),[values,setValues]=useState(["0","0","10","10"]),[zoom,setZoom]=useState(1),[undo,setUndo]=useState<string[]>([]),[redo,setRedo]=useState<string[]>([]);
 const [draftAccess,setDraftAccess]=useState<Awaited<ReturnType<typeof readCadDraft>>|null>(null),[draftError,setDraftError]=useState(false);
 const root=path+"/"+document.id+"/versions", abort=useRef<AbortController|null>(null),permit=useRef(canEdit);permit.current=canEdit;
 const dirty=text!==baseline,canWrite=!snapshot&&writable&&canEdit&&draftAccess?.kind==="ready"&&version<20&&!!drawing&&drawing.canAppend&&!drawing.unsupported&&!saving;
 useEffect(()=>{
  const a=new AbortController();abort.current=a;
  setDrawing(null);setDraftAccess(null);setDraftError(false);setSaving(false);
  setText("");setBaseline("");setUndo([]);setRedo([]);setSelected(null);setMessage("Đang tải DXF…");
  void(async()=>{
   try{
    if(document.byte_size>4*1024*1024)throw Error("DXF nội bộ tối đa 4 MiB.");
    const response=await client.requestRaw(root+"/"+document.version+"/download",{signal:a.signal,cache:"no-store"});
    const bytes=await response.arrayBuffer();
    if(bytes.byteLength!==document.byte_size||await sha256(bytes)!==document.sha256)throw Error("SHA-256 bản vẽ không khớp.");
    const serverText=new TextDecoder("utf-8",{fatal:true}).decode(bytes);
    let shown=serverText, parsed=parseDxf(serverText);
    let access=snapshot||!canEdit?null:await readCadDraft(scope,document);
    if(access?.kind==="ready"&&access.draft){
     try{parsed=parseDxf(access.draft.text);shown=access.draft.text}
     catch{access={kind:"preserved"}}
    }
    if(a.signal.aborted)return;
    setVersion(document.version);setText(shown);setBaseline(serverText);setDrawing(parsed);setDraftAccess(access);
    onVerified?.(document);
    setMessage(snapshot?"Phiên bản đã lưu · chỉ đọc.":shown!==serverText?"Đã phục hồi bản nháp chưa lưu.":parsed.unsupported?"Có đối tượng không hỗ trợ; chỉ xem hình học nhận diện được.":!parsed.canAppend?"Bản vẽ nhập vào: chỉ xem để bảo toàn cấu trúc gốc.":"Đã mở bản vẽ.");
   }catch(e){if(!a.signal.aborted){if(e instanceof ApiError&&e.status===401)expire();else setMessage(e instanceof Error?e.message:"Không mở được DXF.")}}
  })();
  return()=>a.abort();
 },[client,root,document.version,document.sha256,document.byte_size,scope.accountId,scope.organizationId,scope.projectId,snapshot,canEdit]);
 useEffect(()=>{if(!dirty&&!saving)return;const f=(e:BeforeUnloadEvent)=>{e.preventDefault();e.returnValue=""};window.addEventListener("beforeunload",f);return()=>window.removeEventListener("beforeunload",f)},[dirty,saving]);
 useEffect(()=>{onBusy?.(dirty||saving)},[dirty,saving,onBusy]);
 useEffect(()=>()=>onBusy?.(false),[onBusy]);
 const persistDraft=(next:string)=>{
  if(draftAccess?.kind!=="ready")return;
  const a=abort.current;
  void draftAccess.update(next===baseline?null:next).then(ok=>{if(!a?.signal.aborted)setDraftError(!ok)});
 };

 const shape=drawing?.shapes.find(s=>s.id===selected);
 const bounds=useMemo(()=>{let l=Infinity,r=-Infinity,b=Infinity,t=-Infinity;for(const s of drawing?.shapes??[]){for(const [x,y] of s.points){const q=s.radius??0;l=Math.min(l,x-q);r=Math.max(r,x+q);b=Math.min(b,y-q);t=Math.max(t,y+q)}}if(!Number.isFinite(l))return {x:-10,y:-10,w:20,h:20};const w=Math.max(1,r-l),h=Math.max(1,t-b),pad=Math.max(w,h)*.1;return {x:l-pad,y:-t-pad,w:w+2*pad,h:h+2*pad}},[drawing]);
 const view={x:bounds.x+bounds.w*(1-1/zoom)/2,y:bounds.y+bounds.h*(1-1/zoom)/2,w:bounds.w/zoom,h:bounds.h/zoom};
 const visible=useMemo(()=>visibleDxfShapes(drawing?.shapes??[],view),[drawing,view.x,view.y,view.w,view.h]);
 const pick=(s:Shape)=>{setSelected(s.id);if(s.editable&&drawing){setKind(s.kind as Kind);setValues(s.fields.map(i=>drawing.lines[i]!.trim()))}};
 const chooseKind=(k:Kind)=>{setSelected(null);setKind(k);setValues(k==="LINE"?["0","0","10","10"]:k==="CIRCLE"?["0","0","5"]:["0","0"])};
 const updateDrawing=(next:string)=>{
  const parsed=parseDxf(next);
  persistDraft(next);
  setText(next);setDrawing(parsed);setSelected(null);
 };
 const commit=(next:string)=>{updateDrawing(next);setUndo(v=>[...v.slice(-49),text]);setRedo([])};
 const undoEdit=()=>{const next=undo.at(-1);if(!canWrite||next===undefined)return;updateDrawing(next);setUndo(v=>v.slice(0,-1));setRedo(v=>[...v.slice(-49),text])};
 const redoEdit=()=>{const next=redo.at(-1);if(!canWrite||next===undefined)return;updateDrawing(next);setRedo(v=>v.slice(0,-1));setUndo(v=>[...v.slice(-49),text])};
 const apply=()=>{if(!canWrite||!drawing)return;try{if(values.some(v=>!v.trim()))throw Error("Nhập đầy đủ tọa độ.");const n=values.map(Number),t=shape?editDxf(drawing,shape,n):appendDxf(drawing,kind,n);commit(t);setMessage("Đã cập nhật bản nháp.");setZoom(1)}catch(e){setMessage(e instanceof Error?e.message:"Không chỉnh được đối tượng.")}};
 const save=async()=>{
  if(!canWrite||!dirty||draftAccess?.kind!=="ready"||!abort.current)return;
  const a=abort.current;
  setSaving(true);
  try{
   const bytes=new TextEncoder().encode(text),hash=await sha256(bytes.buffer);
   await loadCsrfToken(client);
   if(a.signal.aborted||!permit.current)return;
   const body=new FormData();body.set("file",new Blob([bytes]),document.filename);body.set("expected_version",String(version));
   const result=await client.request<CadFileVersion>(root,{method:"POST",body,signal:a.signal});
   if(result.id!==document.id||result.version!==version+1||result.format!=="dxf"||result.sha256!==hash||result.byte_size!==bytes.byteLength)throw Error("Biên nhận không khớp, tải lại kho trước khi thử lại.");
   if(a.signal.aborted||!permit.current)return;
   const cleared=await draftAccess.update(null);
   const next=await readCadDraft(scope,result);
   if(a.signal.aborted)return;
   setVersion(result.version);setBaseline(text);setUndo([]);setRedo([]);
   setDraftAccess(next.kind==="ready"&&next.draft?{kind:"preserved"}:next);
   setDraftError(false);onVerified?.(result);
   setMessage(cleared?`Đã lưu phiên bản ${result.version}.`:`Đã lưu phiên bản ${result.version}. Bản nháp cũ vẫn còn trong kho phục hồi.`);
  }catch(e){if(!a.signal.aborted){if(e instanceof ApiError&&e.status===401)expire();else setMessage(e instanceof ApiError&&e.status===409?"Phiên bản đã đổi; quay lại kho và tải lại.":e instanceof Error?e.message:"Không lưu được.")}}
  finally{if(!a.signal.aborted)setSaving(false)}
 };
 const closeEditor=async()=>{
  const a=abort.current;
  const duplicate=draftAccess?.kind==="ready"&&draftAccess.draft?.text===baseline;
  if(!dirty&&(!duplicate||!permit.current)){close();return}
  if(dirty&&!await uiConfirm("Bỏ thay đổi chưa lưu?"))return;
  if(!a||a.signal.aborted||!permit.current||draftAccess?.kind!=="ready")return;
  setSaving(true);
  const cleared=await draftAccess.update(null);
  if(a.signal.aborted)return;
  if(cleared)close();
  else{setSaving(false);setMessage("Không thể bỏ bản nháp phục hồi. Hãy tải lại bản vẽ để kiểm tra bản nháp.")}
 };
 const labels=kind==="LINE"?["X1","Y1","X2","Y2"]:kind==="CIRCLE"?["X tâm","Y tâm","Bán kính"]:["X","Y"];
 return <section className="ovg-native-dxf" data-ovg-cad-dirty={dirty||saving?true:undefined}><header><strong>{document.filename} · v{version}</strong><span role="status">{dirty?"Chưa lưu · ":""}{message}</span><button disabled={!canWrite||!dirty} onClick={()=>void save()}>Lưu phiên bản</button><button disabled={saving} onClick={()=>void closeEditor()}>{snapshot?"Đóng bản đối chiếu":"Về kho CAD"}</button></header>
 {draftAccess?.kind==="preserved"&&<p role="alert">Đã giữ bản nháp không thể phục hồi cho phiên bản này. Bản vẽ mở ở chế độ chỉ đọc.</p>}
 {draftAccess?.kind==="unavailable"&&<p role="alert">Không đọc được kho bản nháp phục hồi. Bản vẽ mở ở chế độ chỉ đọc.</p>}
 {draftError&&<p role="alert">Không lưu được bản nháp phục hồi. Hãy lưu phiên bản trước khi rời bản vẽ.</p>}
 <div className="ovg-dxf-tools"><button disabled={!undo.length||!canWrite} onClick={undoEdit}>Hoàn tác</button><button disabled={!redo.length||!canWrite} onClick={redoEdit}>Làm lại</button><button onClick={()=>setZoom(v=>Math.min(32,v*1.5))}>Phóng to</button><button onClick={()=>setZoom(v=>Math.max(.25,v/1.5))}>Thu nhỏ</button><button onClick={()=>setZoom(1)}>Toàn bản vẽ</button><span>{visible.length}/{drawing?.shapes.length??0} đang hiển thị · {drawing?.unsupported??0} không hỗ trợ · tọa độ gốc CAD{drawing&&" · "+dxfUnitsLabel(drawing.unitCode)}</span></div>
 <div className="ovg-dxf-work"><svg aria-label="Bản vẽ DXF 2D" viewBox={view.x+" "+view.y+" "+view.w+" "+view.h} preserveAspectRatio="xMidYMid meet">{underlay&&<g aria-hidden="true" pointerEvents="none">{underlay(view)}</g>}<g fill="none" stroke="#b5e7ff" strokeWidth={Math.max(view.w,view.h)/400}>
 {visible.map(s=>{const props={stroke:s.id===selected?"#ffba4d":undefined,onClick:()=>pick(s),"data-dxf-entity":s.kind};const [x,y]=s.points[0]!;if(s.kind==="LINE")return <line key={s.id} {...props} x1={x} y1={-y} x2={s.points[1]![0]} y2={-s.points[1]![1]}/>;if(s.kind==="CIRCLE"||s.kind==="POINT")return <circle key={s.id} {...props} cx={x} cy={-y} r={s.radius??Math.max(view.w,view.h)/140}/>;const pts=s.points.map(([x,y])=>x+","+(-y)).join(" ");return s.closed?<polygon key={s.id} {...props} points={pts}/>:<polyline key={s.id} {...props} points={pts}/>})}</g></svg>
 <aside><h3>Công cụ DXF 2D</h3><p>LINE, CIRCLE, POINT. Xem polyline thẳng. Không hỗ trợ DWG, DXF nhị phân, block, đường cong hoặc 3D.</p><label>Đối tượng <select aria-label="Đối tượng" value={selected??""} onChange={e=>{const s=drawing?.shapes.find(s=>String(s.id)===e.target.value);if(s)pick(s);else chooseKind(kind)}}><option value="">Thêm đối tượng</option>{visible.map(s=><option key={s.id} value={s.id}>{s.kind} · {s.layer} · {s.id}</option>)}</select></label>
 <label>Loại <select aria-label="Loại" value={kind} disabled={!!shape||!canWrite||!drawing?.canAppend} onChange={e=>chooseKind(e.target.value as Kind)}><option>LINE</option><option>CIRCLE</option><option>POINT</option></select></label>{shape&&!shape.editable?<p>Chỉ xem đối tượng này.</p>:labels.map((label,i)=><label key={label}>{label}<input type="number" step="any" value={values[i]??""} disabled={!canWrite} onChange={e=>setValues(v=>v.map((x,j)=>i===j?e.target.value:x))}/></label>)}
 <button disabled={!canWrite||!(shape?shape.editable:drawing?.canAppend)} onClick={apply}>{shape?"Cập nhật tọa độ":"Vẽ đối tượng"}</button><p>{drawing&&!drawing.canAppend?"Bản vẽ nhập chỉ xem. Tạo DXF mới để vẽ và chỉnh sửa an toàn.":""}</p></aside></div></section>
}
