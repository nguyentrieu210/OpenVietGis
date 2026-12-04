import {useEffect,useRef,useState} from "react";
import {ApiError,projectApiPath,type ApiClient} from "../../../../../packages/client-sdk/src/http";
import {currentCamera} from "../../../../web-next/src/cartography/LayoutRender";
import {useActorClient} from "../collaboration/scoped-client";
import {readRights,scopeKey} from "../platform/access";
import {errorText,useGis} from "./context";
import {parseLayoutCatalog,parseLayoutDocument,parseSavedLayout,sameLayoutDocument,type LayoutDocument,type LayoutItem,type SavedLayoutDocument} from "./layout-document";

export function LayoutTemplates() {
  const c=useGis(),client=useActorClient(c.client,c.accountId);
  const [open,setOpen]=useState(false);
  return <details onToggle={e=>{if(e.currentTarget.open)setOpen(true);}}><summary>Thư viện mẫu dàn trang</summary>
    {open && client && <TemplateLibrary key={scopeKey(c)} client={client}/>}</details>;
}

function TemplateLibrary({client}:{client:ApiClient}) {
  const c=useGis(),{project,access,surface}=c;
  const base=projectApiPath(project.organization_id,project.id)+"/cartography/designer";
  const [catalog,setCatalog]=useState<SavedLayoutDocument[]>([]),[original,setOriginal]=useState<SavedLayoutDocument|null>(null);
  const [doc,setDoc]=useState<LayoutDocument|null>(null),[name,setName]=useState(""),[selected,setSelected]=useState("");
  const [dirty,setDirty]=useState(false),[busy,setBusy]=useState(false),[reload,setReload]=useState(0);
  const [loading,setLoading]=useState(true);
  const [error,setError]=useState(""),[notice,setNotice]=useState(""),[uncertain,setUncertain]=useState(false);
  const flight=useRef(false),lifetime=useRef<AbortController|null>(null);
  const editable=access.full && access.write && project.status==="active";
  const frames=doc?.items.filter(i=>i.kind==="map") ?? [],frame=frames.find(i=>i.id===selected);
  useEffect(()=>{
    const ctrl=new AbortController();lifetime.current=ctrl;setLoading(true);
    client.request<unknown>(base,{signal:ctrl.signal,cache:"no-store"}).then(parseLayoutCatalog).then(rows=>{
      if(!ctrl.signal.aborted)setCatalog(rows);
    }).catch(e=>{if(!ctrl.signal.aborted)setError(errorText(e));}).finally(()=>{if(!ctrl.signal.aborted)setLoading(false);});
    return ()=>ctrl.abort();
  },[base,client,reload]);
  function choose(row:SavedLayoutDocument|null) {
    setOriginal(row);setDoc(row?.document ?? null);setName(row?.name ?? "");setSelected(row?.document.items.find(i=>i.kind==="map")?.id ?? "");
    setError("");setNotice("");setDirty(false);
  }
  function patch(value:Partial<LayoutItem>) {
    if(!doc || !frame || frame.locked)return;
    setDoc({...doc,items:doc.items.map(i=>i.id===frame.id?{...i,...value}:i)});setDirty(true);setNotice("");
  }
  function newFrame() {
    if(!surface.current)return;
    const id=crypto.randomUUID(),item:LayoutItem={id,kind:"map",x:10,y:10,w:277,h:190,text:"",font_size:4,color:"#15383b",
      border:true,grid:false,map_id:null,camera:currentCamera(surface.current)};
    choose(null);setDoc({version:1,paper:"A4",landscape:true,dpi:150,items:[item]});setName("Mẫu khung bản đồ");setSelected(id);setDirty(true);
  }
  async function importFile(file:File) {
    const signal=lifetime.current?.signal;
    if(!signal || flight.current || !editable)return;
    flight.current=true;setBusy(true);setError("");
    try {
      if(file.size>200000)throw Error("Mẫu JSON vượt 200.000 byte.");
      const raw=JSON.parse(await file.text());signal.throwIfAborted();
      const imported=parseLayoutDocument(raw?.document ?? raw);
      if(new TextEncoder().encode(JSON.stringify(imported)).length>120000)throw Error("Tài liệu dàn trang vượt 120.000 byte.");
      choose(null);setDoc(imported);setName(typeof raw.name==="string"?raw.name.slice(0,120):file.name.replace(/\.json$/i,"").slice(0,120));
      setSelected(imported.items.find(i=>i.kind==="map")?.id ?? "");setDirty(true);
    }catch(e){if(!signal.aborted)setError(errorText(e));}
    finally{flight.current=false;if(!signal.aborted)setBusy(false);}
  }
  async function save() {
    const signal=lifetime.current?.signal;
    if(!signal || !doc || !editable || !dirty || !name.trim() || flight.current || uncertain)return;
    flight.current=true;setBusy(true);setError("");setNotice("");
    let submitted=false;
    try {
      if(!(await readRights({...c,client}))?.has("project.edit"))throw Error("Quyền sửa toàn dự án đã thay đổi.");
      signal.throwIfAborted();submitted=true;
      const receipt=parseSavedLayout(await client.request<unknown>(original?base+"/"+original.id:base,{method:original?"PUT":"POST",signal,
        body:JSON.stringify({name:name.trim(),document:doc,...(original?{revision:original.revision}:{})})}));
      signal.throwIfAborted();
      if(receipt.name!==name.trim() || (original ? receipt.id!==original.id || receipt.revision!==original.revision+1 : receipt.revision!==1) ||
        !sameLayoutDocument(doc,receipt.document))
        throw Error("Phiếu lưu mẫu không khớp.");
      choose(receipt);setCatalog(rows=>[receipt,...rows.filter(r=>r.id!==receipt.id)]);setNotice("Đã lưu mẫu · v"+receipt.revision);
    }catch(e){
      if(signal.aborted)return;
      if(e instanceof ApiError && e.status===409)setError("Mẫu đã đổi trên máy chủ. Bản nháp vẫn còn; tải lại để mở phiên bản mới.");
      else if(submitted && (!(e instanceof ApiError) || e.status>=500)){
        setUncertain(true);setError("Chưa xác định kết quả lưu. Kiểm tra lại danh mục trên máy chủ trước khi tạo mẫu khác.");
      }else setError(errorText(e));
    }finally{flight.current=false;if(!signal.aborted)setBusy(false);}
  }
  return <fieldset disabled={busy || loading}><legend>Mẫu Layout Designer của dự án</legend>
    <label>Mẫu dàn trang<select value={original?.id ?? ""} disabled={dirty} onChange={e=>choose(catalog.find(r=>r.id===e.target.value) ?? null)}>
      <option value="">Chọn mẫu</option>{catalog.map(r=><option key={r.id} value={r.id}>{r.name} · v{r.revision}</option>)}</select></label>
    <button onClick={()=>{choose(null);setCatalog([]);setReload(n=>n+1);}}>{dirty?"Bỏ nháp và tải lại danh mục":"Tải lại danh mục mẫu"}</button>
    {editable && <><button disabled={dirty || uncertain || !surface.current} onClick={newFrame}>Mẫu mới từ camera hiện tại</button>
      <label>Nhập mẫu Layout Designer JSON<input type="file" accept=".json,application/json" disabled={dirty || uncertain}
        onChange={e=>{const f=e.target.files?.[0];e.target.value="";if(f)void importFile(f);}}/></label></>}
    {doc && <><label>Tên mẫu dàn trang<input value={name} disabled={!editable} maxLength={120} onChange={e=>{setName(e.target.value);setDirty(true);}}/></label>
      <p>{doc.paper} · {doc.dpi} DPI · {doc.items.length} thành phần</p>
      <label>Khung bản đồ<select value={selected} onChange={e=>setSelected(e.target.value)}>{frames.map((i,n)=>
        <option key={i.id} value={i.id}>Khung {n+1}{i.locked?" · khóa":""}</option>)}</select></label>
      {frame && <fieldset disabled={!editable || frame.locked}><legend>Vị trí trên giấy (mm)</legend>
        {([["x","Trái"],["y","Trên"],["w","Rộng"],["h","Cao"]] as const).map(([k,l])=><label key={k}>{l}<input type="number"
          step="0.1" min={k==="w" || k==="h"?5:0} max={1200} value={frame[k]} onChange={e=>{
            const v=e.target.valueAsNumber;if(Number.isFinite(v))patch({[k]:v});
          }}/></label>)}
        <label><input type="checkbox" checked={frame.grid} onChange={e=>patch({grid:e.target.checked})}/>Lưới tọa độ của khung</label>
        <button disabled={!surface.current} onClick={()=>{if(surface.current)patch({camera:currentCamera(surface.current)});}}>Gán camera hiện tại cho khung</button>
      </fieldset>}
      {editable && <button disabled={!dirty || !name.trim() || uncertain} onClick={()=>void save()}>Lưu mẫu dàn trang</button>}</>}
    {notice && <p role="status">{notice}</p>}{error && <p role="alert">{error}</p>}
  </fieldset>;
}
