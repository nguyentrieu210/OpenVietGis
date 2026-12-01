import {useCallback,useEffect,useRef,useState} from "react";
import * as maplibregl from "maplibre-gl";
import {managedCandidate,type ManagedCandidateStatus,type ManagedCommand,type ManagedFeature,type ManagedIntent} from "./transport";

// Same trusted Tauri owner window as Studio; the process boundary, not this
// component, owns the identity, signed grant, SQLCipher key and current scope.
const safeFeatures=(value:unknown):ManagedFeature[]=>{
 if(!value||typeof value!=="object"||!("features" in value))throw Error("INVALID_MANAGED_REPLY");
 const rows=(value as {features:unknown}).features;
 if(!Array.isArray(rows)||rows.length>50)throw Error("INVALID_MANAGED_REPLY");
 const checked=rows.filter((row):row is ManagedFeature=>{
  if(!row||typeof row!=="object")return false;
  const f=row as Partial<ManagedFeature>;
  return typeof f.feature_id==="string"&&f.feature_id.length<=128&&
    !!f.geometry&&typeof f.geometry==="object"&&!!f.properties&&typeof f.properties==="object";
 });
 if(checked.length!==rows.length)throw Error("INVALID_MANAGED_REPLY");
 return checked;
};
function MapPreview({features,onSelect}:{features:ManagedFeature[];onSelect:(feature:string)=>void}){
 const holder=useRef<HTMLDivElement>(null),map=useRef<maplibregl.Map|null>(null),pick=useRef(onSelect);pick.current=onSelect;
 useEffect(()=>{
  if(!holder.current)return;
  const m=new maplibregl.Map({
   container:holder.current,interactive:true,attributionControl:false,
   center:[106.7,11],zoom:5,
   style:{version:8,sources:{managed:{type:"geojson",data:{type:"FeatureCollection",features:[]}}},layers:[
    {id:"managed-fill",type:"fill",source:"managed",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#2b7a9b","fill-opacity":0.25}},
    {id:"managed-line",type:"line",source:"managed",filter:["==",["geometry-type"],"LineString"],paint:{"line-color":"#2876a1","line-width":2}},
    {id:"managed-point",type:"circle",source:"managed",filter:["==",["geometry-type"],"Point"],paint:{"circle-radius":6,"circle-color":"#2076a0"}},
   ]},
  });
  map.current=m;
  const onClick=(event:maplibregl.MapMouseEvent)=>{
   const hit=m.queryRenderedFeatures(event.point,{layers:["managed-fill","managed-line","managed-point"]})[0];
   const key=hit?.properties?.__managed_feature_id;
   if(typeof key==="string")pick.current(key);
  };
  m.on("click",onClick);
  const resize=new ResizeObserver(()=>m.resize());resize.observe(holder.current);
  return()=>{resize.disconnect();m.off("click",onClick);m.remove();map.current=null};
 },[]);
 useEffect(()=>{
  const collection:GeoJSON.FeatureCollection={type:"FeatureCollection",features:features.map(f=>({
   type:"Feature",geometry:f.geometry,properties:{...f.properties,__managed_feature_id:f.feature_id},
  }))};
  const replace=()=>{
   const source=map.current?.getSource("managed") as maplibregl.GeoJSONSource|undefined;
   if(!source)return;
   source.setData(collection);
   // Never send the viewport to remote services; this is a blank local map.
  };
  const m=map.current;if(!m)return;
  if(m.isStyleLoaded())replace();else m.once("load",replace);
 },[features]);
 return <div ref={holder} style={{height:230,minHeight:140,width:"100%",borderRadius:5,overflow:"hidden"}} aria-label="Bản đồ bản nháp native đang cấp quyền"/>;
}
export default function ManagedCandidateWorkbench(){
 const [state,setState]=useState<ManagedCandidateStatus|null>(null);
 const [layers,setLayers]=useState<string[]>([]);
 const [canEdit,setCanEdit]=useState(false);
 const [selectedLayer,setSelectedLayer]=useState("");
 const [pins,setPins]=useState<{content_revision:string;schema_revision:string}|null>(null);
 const [features,setFeatures]=useState<ManagedFeature[]>([]);
 const [selected,setSelected]=useState<ManagedFeature|null>(null);
 const [attrs,setAttrs]=useState("{}"),[lon,setLon]=useState(""),[lat,setLat]=useState("");
 const [outbox,setOutbox]=useState<{operation:string;state:string}[]>([]);
 const [busy,setBusy]=useState(false),[error,setError]=useState(""),[notice,setNotice]=useState("");
 const guard=useRef(false),live=useRef(true);
 const refreshStatus=useCallback(async()=>{const value=await managedCandidate.status();if(live.current)setState(value);return value},[]);
 useEffect(()=>{
  live.current=true;void refreshStatus().catch(e=>setError(String(e)));
  let removed=false,unlisten:(()=>void)|undefined;
  void managedCandidate.onAuthUpdated(()=>{if(!removed)void refreshStatus().catch(e=>setError(String(e)))})
    .then(fn=>{if(removed)fn();else unlisten=fn}).catch(()=>{});
  return()=>{live.current=false;removed=true;unlisten?.()};
 },[refreshStatus]);
 const execute=useCallback(async(action:()=>Promise<void>)=>{
  if(guard.current)return;guard.current=true;setBusy(true);setError("");setNotice("");
  try{await action()}catch(e){if(live.current)setError(String(e))}
  finally{guard.current=false;if(live.current)setBusy(false)}
 },[]);
 const send=(command:ManagedCommand)=>managedCandidate.request(command);
 const refreshOutbox=useCallback(async()=>{
  const value=await send({kind:"outbox",after:null,limit:100});
  const rows=value.items;
  if(!Array.isArray(rows)||rows.length>100)throw Error("INVALID_MANAGED_REPLY");
  if(live.current)setOutbox(rows.filter(x=>x&&typeof x.operation==="string"&&typeof x.state==="string"));
 },[]);
 const loadLayer=useCallback(async(layer:string)=>{
  const p=await send({kind:"layer_pins",layer});
  if(typeof p.content_revision!=="string"||typeof p.schema_revision!=="string")throw Error("INVALID_MANAGED_REPLY");
  const result=await send({kind:"features",layer,after:null,limit:50});
  if(live.current){setSelectedLayer(layer);setPins({content_revision:p.content_revision,schema_revision:p.schema_revision});setFeatures(safeFeatures(result));setSelected(null)}
 },[]);
 const choose=(feature:ManagedFeature)=>{
  if(selected&&selected.feature_id!==feature.feature_id&&attrs!==JSON.stringify(selected.properties,null,2)){
   if(!window.confirm("Bỏ phần nhập chưa lưu?"))return;
  }
  setSelected(feature);setAttrs(JSON.stringify(feature.properties,null,2));
  if(feature.geometry.type==="Point"&&Array.isArray(feature.geometry.coordinates)){
   setLon(String(feature.geometry.coordinates[0]));setLat(String(feature.geometry.coordinates[1]));
  }else{setLon("");setLat("")}
 };
 const queue=()=>execute(async()=>{
  if(!pins||!selected||!selectedLayer)throw Error("MANAGED_NOT_OPEN");
  if(outbox.some(row=>row.state==="queued")&&!window.confirm("Hàng chờ có bản nháp. Tiếp tục ghi một thao tác mới?"))return;
  const properties:unknown=JSON.parse(attrs);
  if(!properties||typeof properties!=="object"||Array.isArray(properties))throw Error("INVALID_ATTRIBUTES");
  const edit:ManagedIntent["edits"][number]={
   op_type:"update",feature_id:selected.feature_id,properties:properties as Record<string,unknown>,
  };
  if(selected.geometry.type==="Point"){
   const x=Number(lon),y=Number(lat);
   if(!Number.isFinite(x)||!Number.isFinite(y)||Math.abs(x)>180||Math.abs(y)>90||!lon.trim()||!lat.trim())throw Error("INVALID_COORDINATES");
   edit.geometry={type:"Point",coordinates:[x,y]};
  }
  const intent:ManagedIntent={operation:crypto.randomUUID(),layer:selectedLayer,
   base_content_revision:pins.content_revision,base_schema_revision:pins.schema_revision,
   edits:[edit]};
  const result=await send({kind:"queue",intent});
  if(result.kind!=="queued")throw Error("INVALID_MANAGED_REPLY");
  await refreshOutbox();setNotice("Đã mã hóa và lưu bản nháp vào hàng chờ trên máy.");
 });
 const openStatus=async(status:Awaited<ReturnType<typeof managedCandidate.resume>>)=>{
  if(status.kind!=="status"||!Array.isArray(status.layers)||status.layers.length<1||status.layers.length>8)throw Error("INVALID_MANAGED_REPLY");
  setLayers(status.layers);setCanEdit(status.can_edit===true);await refreshOutbox();if(status.layers[0])await loadLayer(status.layers[0]);await refreshStatus();
 };
 const reopen=()=>execute(async()=>openStatus(await managedCandidate.resume()));
 const enroll=()=>execute(async()=>{
  if(!state?.enrollment_available||state.authorization_status!=="callback_validated")return;
  if(!window.confirm("Tạo kho offline đầu tiên cho dự án đã cấu hình? Bản thử nghiệm không thay thế bất kỳ kho dữ liệu cũ nào."))return;
  try{await openStatus(await managedCandidate.completeEnrollment());setNotice("Đã xác minh gói dữ liệu có chữ ký và mở kho native.")}
  finally{await refreshStatus();}
 });
 const disconnect=(lock:boolean)=>execute(async()=>{
  await send({kind:lock?"lock":"close"});setLayers([]);setSelectedLayer("");setPins(null);
  setFeatures([]);setSelected(null);setOutbox([]);await refreshStatus();
 });
 const review=(operation:string)=>execute(async()=>{
  const result=await send({kind:"inspect",operation});
  const intent=result.intent as {edits?:Array<{properties?:Record<string,unknown>;geometry?:GeoJSON.Geometry}>}|undefined;
  if(!intent?.edits?.length)throw Error("MANAGED_DRAFT_NOT_FOUND");
  setNotice("Bản nháp đã lưu: "+JSON.stringify(intent.edits[0]).slice(0,500));
 });
 return <section aria-label="Phiên quản lý bản đồ native thử nghiệm" style={{marginTop:12}}>
  <h3>Kho dữ liệu bảo vệ · Thử nghiệm</h3>
  <p>Truy cập do Windows và tiến trình native kiểm soát. Không đồng nghĩa Studio đã được bật cloud. Chỉ dùng dữ liệu thử nghiệm.</p>
  {!state?<p role="status">Đang kiểm tra host…</p>:!state.candidate_enabled?
   <p>Chưa bật trên bản phát hành; cần EXE được pin hash và phiên đã cấp quyền.</p>:<>
    <p>{state.connected?"Đang mở phiên bảo vệ":state.enrolled?"Đã tìm thấy phiên native":"Chưa cấp quyền trên máy này"}</p>
    {state.authorization_status==="waiting_for_browser"&&<p role="status">Đang chờ mã một lần từ trình duyệt Windows.</p>}
    {state.project_id&&<p>Dự án được ghim: {state.project_id} · {state.request_edit?"Đọc và sửa (máy chủ kiểm tra quyền)":"Chỉ đọc"}</p>}
    {!state.enrollment_available&&!state.enrolled&&!state.connected&&state.native_login_configured&&<p>Phát hiện kho cũ hoặc trạng thái chưa hoàn tất. Không cấp quyền mới để tránh làm mất bản nháp.</p>}
    {state.authorization_status==="callback_validated"&&<p role="status">Callback PKCE đã xác minh. Chọn cấp quyền dữ liệu để đổi mã và kiểm tra gói có chữ ký.</p>}
    <div style={{display:"flex",gap:8,flexWrap:"wrap"}}>
     {!state.connected?<><button disabled={!state.enrolled||busy} onClick={()=>void reopen()}>Mở lại phiên native</button>
      {state.native_login_configured&&state.enrollment_available&&<button disabled={busy||state.authorization_status==="waiting_for_browser"} onClick={()=>void execute(async()=>{
        await managedCandidate.beginLogin();await refreshStatus();
        setNotice("Đã mở trình duyệt hệ thống. Xác minh callback trước khi tạo phiên bảo vệ.");
      })}>Thử cấp quyền qua trình duyệt Windows</button>}
      {state.authorization_status==="callback_validated"&&state.enrollment_available&&<button disabled={busy} onClick={()=>void enroll()}>Cấp quyền và mở kho offline</button>}
      {state.authorization_status!=="not_authorized"&&<button disabled={busy} onClick={()=>void execute(async()=>{
        await managedCandidate.cancelLogin();await refreshStatus();
      })}>Hủy xác thực</button>}
     </>:<>
      <button disabled={busy} onClick={()=>void execute(refreshOutbox)}>Làm mới hàng chờ</button>
      <button disabled={busy} onClick={()=>void disconnect(false)}>Đóng phiên</button>
      <button disabled={busy} onClick={()=>void disconnect(true)}>Khóa phiên</button>
     </>}
    </div>
    {!!layers.length&&<div style={{display:"flex",gap:8,flexWrap:"wrap",marginTop:8}}>{layers.map((layer,i)=>
      <button key={layer} disabled={busy} aria-pressed={selectedLayer===layer} onClick={()=>void execute(()=>loadLayer(layer))}>Lớp {i+1}</button>)}</div>}
    {!!selectedLayer&&<div style={{display:"grid",gridTemplateColumns:"minmax(180px,1fr) minmax(220px,1fr)",gap:10,marginTop:12}}>
     <div><MapPreview features={features} onSelect={id=>{const f=features.find(f=>f.feature_id===id);if(f)choose(f)}}/>
      <p>{features.length} đối tượng (trang đầu, tối đa 50)</p>
      <div style={{maxHeight:170,overflowY:"auto"}}>{features.map(f=><button key={f.feature_id} style={{display:"block",width:"100%",textAlign:"left"}} aria-pressed={selected?.feature_id===f.feature_id} disabled={busy} onClick={()=>choose(f)}>{f.feature_id}</button>)}</div>
     </div>
     <div><strong>Thuộc tính đối tượng</strong>
      {selected?<><p>{selected.feature_id}</p><textarea value={attrs} onChange={e=>setAttrs(e.target.value)} rows={6} style={{width:"100%"}} aria-label="Thuộc tính JSON"/>
       {selected.geometry.type==="Point"&&<div style={{display:"flex",gap:6}}><label>Kinh độ <input type="number" step="any" value={lon} onChange={e=>setLon(e.target.value)}/></label><label>Vĩ độ <input type="number" step="any" value={lat} onChange={e=>setLat(e.target.value)}/></label></div>}
       <button disabled={busy||!canEdit} onClick={()=>void queue()}>Lưu nháp mã hóa</button></>:<p>Chọn một đối tượng để sửa thuộc tính.</p>}
     </div>
    </div>}
    {outbox.length>0&&<div style={{marginTop:8}}><strong>Thao tác chờ đồng bộ</strong>{outbox.map(item=><button key={item.operation} style={{display:"block",textAlign:"left"}} onClick={()=>void review(item.operation)} disabled={busy}>{item.operation.slice(0,8)} · {item.state}</button>)}</div>}
   </>}
  {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
 </section>;
}
