import type {WorkbenchProject} from "../../../workbench-contract";
import { useEffect, useRef, useState, type MouseEvent } from "react";
import { ApiError, createOfflinePackage, getCurrentUser, getSpatialFeature, getSpatialLayer,
  listOfflinePackages, listSpatialLayers, loadCsrfToken, syncOfflineOutbox,
  type OfflinePackage, type SpatialLayer } from "@openvietgis/client-sdk";
import { Link, useParams } from "react-router-dom";
import { apiClient } from "../../../../../frontend/src/platform/web";
import { OfflineMap } from "./OfflineMap";
import { AttributeFieldControl } from "../../../attributes/AttributeEditor";
import { ProjectStorageMode, ProjectWorkbenchFrame, projectModePath } from "../../../ProjectWorkbenchFrame";
import { activeOfflineActor, installRecord, listLocalPackages, lockLocalScope, lockOfflineActor, makeRecord,
  normalizeField, observeOnlineActor, queueDraft, removeRecord, saveRecord,
  unlockOfflineActor, verifyRecord, verifySyncReceipt, wireDrafts,
  type Draft, type PackageRecord, type Snapshot, type Bounds, type Value, type WorkingForm } from "./offline-store";
import { createWorkspacePersistence, type WorkspaceMutation, type WorkspacePersistenceState } from "./workspace-persistence";
import "./offline.css";

const errorText = (err: unknown) => {
  if (err instanceof ApiError && err.status === 401) return "Hãy đăng nhập lại từ trang dự án, rồi quay lại gói khảo sát để tiếp tục.";
  return err instanceof Error ? err.message : "Thao tác thất bại.";
};
const displayTime = new Intl.DateTimeFormat("vi-VN", {dateStyle:"short",timeStyle:"short"});
const path = (org: string, prj: string, pkg: string) =>
  "/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(prj)+"/field/packages/"+encodeURIComponent(pkg);
type FlushWorkspace = {current: (() => Promise<PackageRecord>) | null};

function DraftEditor({ snapshot, draft, id, save, working, remember, discard, disabled }: {
  snapshot: Snapshot; draft: Draft | undefined; id: string; save: (draft: Draft) => Promise<void>; disabled: boolean;
  working?: WorkingForm; remember: (form: WorkingForm, immediate?: boolean) => Promise<void>; discard: () => Promise<void>;
}) {
  const base = draft?.properties ?? snapshot.features.find(f => f.feature_id === id)?.properties ?? {};
  const initial: WorkingForm = working ?? {
    featureId:id,
    values:Object.fromEntries(snapshot.fields.map(f => [f.field_id,String(base[f.field_id] ?? "")])),
    nulls:Object.fromEntries(snapshot.fields.map(f => [f.field_id,f.nullable && base[f.field_id] == null])),
    x:draft?.geometry?.coordinates[0].toString() ?? "", y:draft?.geometry?.coordinates[1].toString() ?? "",
    capture:draft?.capture
  };
  const [form,setForm] = useState(initial);
  const latest = useRef(form), alive = useRef(true), locationRequest = useRef(0);
  const [error,setError] = useState("");
  const [submitting,setSubmitting] = useState(false);
  const unavailable = useRef(disabled || submitting); unavailable.current = disabled || submitting;
  useEffect(() => {alive.current=true;return () => {alive.current=false;++locationRequest.current;};},[]);
  const {values,nulls,x,y,capture} = form;
  const isNew = draft?.op_type === "create" || id === "new-point";
  const report = (err: unknown) => {if(alive.current)setError(errorText(err));};
  function change(patch: Partial<WorkingForm>) {
    if(unavailable.current || !alive.current)return;
    const next = {...latest.current,...patch,featureId:id};
    latest.current=next;setForm(next);setError("");
    // Store raw input on every change; normalization belongs to the explicit draft action.
    void remember(next).catch(report);
  }
  function manual(axis: "x" | "y", value: string) {
    ++locationRequest.current;
    change({[axis]:value,capture:undefined});
  }
  function locate() {
    setError("");
    if(snapshot.crs_code!==4326 || !navigator.geolocation){setError("Chỉ hỗ trợ vị trí thiết bị trong EPSG:4326.");return;}
    const request=++locationRequest.current;
    navigator.geolocation.getCurrentPosition(p => {
      if(!alive.current || unavailable.current || request!==locationRequest.current)return;
      change({x:String(p.coords.longitude),y:String(p.coords.latitude),
        capture:{source:"device",time:new Date(p.timestamp).toISOString(),accuracy:Number.isFinite(p.coords.accuracy)?p.coords.accuracy:null}});
    },() => {if(alive.current && request===locationRequest.current)setError("Không có quyền hoặc không lấy được vị trí thiết bị.");},
    {enableHighAccuracy:false,maximumAge:0,timeout:15000});
  }
  async function submit() {
    if(unavailable.current)return;
    unavailable.current=true;setSubmitting(true);setError("");++locationRequest.current;
    try {
      const entered=latest.current, properties:Record<string,Value>={};
      for(const field of snapshot.fields)properties[field.field_id]=normalizeField(field,entered.values[field.field_id]??"",Boolean(entered.nulls[field.field_id]));
      if(isNew){
        const xx=Number(entered.x),yy=Number(entered.y),b=snapshot.aoi_bbox;
        if(!entered.x.trim()||!entered.y.trim()||!Number.isFinite(xx)||!Number.isFinite(yy)||
          xx<b.min_x||xx>b.max_x||yy<b.min_y||yy>b.max_y)throw Error("Tọa độ nằm ngoài vùng được cấp.");
        await save({op_type:"create",feature_id:draft?.feature_id??"field-"+crypto.randomUUID(),properties,
          geometry:{type:"Point",coordinates:[xx,yy]},
          capture:entered.capture??{source:"manual",time:new Date().toISOString(),accuracy:null}});
      } else await save({op_type:"update",feature_id:id,properties});
    }catch(err){report(err);}
    finally{if(alive.current){unavailable.current=disabled;setSubmitting(false);}}
  }
  return <form onSubmit={e=>{e.preventDefault();void submit();}} className="offline-form">
    <h3>{isNew?"Tạo điểm mới · bản nháp":"Sửa thuộc tính · "+id}</h3>
    {isNew && <>
      <label>X · EPSG:{snapshot.crs_code}<input aria-label="Tọa độ X" value={x} onChange={e=>manual("x",e.target.value)} disabled={disabled||submitting}/></label>
      <label>Y · EPSG:{snapshot.crs_code}<input aria-label="Tọa độ Y" value={y} onChange={e=>manual("y",e.target.value)} disabled={disabled||submitting}/></label>
      {snapshot.crs_code===4326 && <button type="button" onClick={locate} disabled={disabled||submitting}>Yêu cầu vị trí thiết bị</button>}
      <p>Nguồn: {capture?.source==="device"?"thiết bị":"nhập tay"} · {capture?.time??"thời điểm lưu"} · độ chính xác: {capture?.accuracy!=null?capture.accuracy+" m":"không rõ"}. Không phải tọa độ khảo sát.</p>
    </>}
    <fieldset disabled={disabled||submitting}>{snapshot.fields.map(field=>
      <AttributeFieldControl key={field.field_id} id={"offline-field-"+field.field_id} name={field.name}
        label={field.name+" ("+field.type+")"} type={field.type} nullable={field.nullable}
        raw={values[field.field_id]??""} nil={Boolean(nulls[field.field_id])}
        change={raw=>change({values:{...latest.current.values,[field.field_id]:raw}})}
        setNull={nil=>change({nulls:{...latest.current.nulls,[field.field_id]:nil}})}/>)}</fieldset>
    <button type="button" disabled={disabled||submitting} onClick={()=>void remember(latest.current,true).catch(report)}>Lưu để sửa tiếp</button>
    {working && <button type="button" disabled={disabled||submitting} onClick={()=>{
      if(window.confirm("Bỏ phần đang sửa trên thiết bị?"))void discard().catch(report);
    }}>Bỏ phần đang sửa</button>}
    <button type="submit" disabled={disabled||submitting}>{isNew?"Xác nhận tọa độ và lưu bản nháp":"Lưu bản nháp ngoại tuyến"}</button>
    {error && <p role="alert">{error}</p>}
  </form>;
}

function OpenPackage({ record, snapshot, online, save, sync, disabled, guard, flushWorkspace }: {
  record:PackageRecord; snapshot:Snapshot; online:boolean; save:(record:PackageRecord)=>Promise<PackageRecord>;
  sync:(record:PackageRecord)=>Promise<void>; disabled:boolean; guard:(record:PackageRecord)=>void; flushWorkspace:FlushWorkspace;
}) {
  const [selection,setSelection]=useState(record.resume?.featureId??"");
  const [view,setView]=useState(record.resume?.view??snapshot.aoi_bbox);
  const [editorEpoch,setEditorEpoch]=useState(0);
  const [compare,setCompare]=useState<unknown>(null);
  const [actionError,setActionError]=useState("");
  const [acting,setActing]=useState(false);
  const [persistence,setPersistence]=useState<WorkspacePersistenceState>({pending:0,error:null});
  const alive=useRef(true),actionFlight=useRef(false),compareRequest=useRef(0);
  const selectionRef=useRef(selection),viewRef=useRef(view);
  const props=useRef({record,save,guard});props.current={record,save,guard};
  const writerRef=useRef<ReturnType<typeof createWorkspacePersistence>|null>(null);
  function writer(){
    return writerRef.current??=createWorkspacePersistence(props.current.record,{
      save:next=>props.current.save(next),guard:next=>props.current.guard(next),delayMs:150,
      onState:state=>{if(alive.current)setPersistence(state);}
    });
  }
  useEffect(()=>{
    alive.current=true;
    const activeWriter=writer(),flush=()=>activeWriter.flush();
    flushWorkspace.current=flush;
    const warn=(event:BeforeUnloadEvent)=>{
      if(activeWriter.pending()||activeWriter.error()){event.preventDefault();event.returnValue="";}
    };
    const finish=()=>{if(activeWriter.pending())void activeWriter.flush().catch(()=>{});};
    const hide=()=>{if(document.visibilityState==="hidden")finish();};
    window.addEventListener("beforeunload",warn);window.addEventListener("pagehide",finish);
    document.addEventListener("visibilitychange",hide);
    return ()=>{
      alive.current=false;++compareRequest.current;
      if(flushWorkspace.current===flush)flushWorkspace.current=null;
      activeWriter.dispose();writerRef.current=null;
      window.removeEventListener("beforeunload",warn);window.removeEventListener("pagehide",finish);
      document.removeEventListener("visibilitychange",hide);
    };
  },[flushWorkspace]);
  useEffect(()=>{
    if(!writer().pending()){try{writer().accept(record);}catch{/* sticky save error is exposed by onState */}}
  },[record,persistence.pending]);
  const resume=(featureId:string,bounds=viewRef.current)=>({featureId,view:{...bounds},savedAt:Date.now()});
  function write(mutate:WorkspaceMutation,immediate=false){
    const queue=writer(),result=queue.update(mutate);
    if(immediate)void queue.flush().catch(()=>{});
    return result;
  }
  async function remember(form:WorkingForm,immediate=false){
    const copy=structuredClone(form),position=resume(form.featureId);
    await write(latest=>({...latest,workingForms:[...(latest.workingForms??[]).filter(f=>f.featureId!==copy.featureId),copy],resume:position}),immediate);
  }
  async function action(run:()=>Promise<void>){
    if(actionFlight.current||disabled)return;
    actionFlight.current=true;setActing(true);setActionError("");
    try{await run();}catch(err){if(alive.current)setActionError(errorText(err));throw err;}
    finally{actionFlight.current=false;if(alive.current)setActing(false);}
  }
  function select(id:string){
    if(disabled||acting||persistence.error)return;
    const position=resume(id);
    void action(async()=>{
      await write(latest=>({...latest,resume:position}),true);
      if(alive.current){selectionRef.current=id;setSelection(id);++compareRequest.current;setCompare(null);}
    }).catch(()=>{});
  }
  function move(next:Bounds){
    if(disabled||acting||persistence.error||![next.min_x,next.min_y,next.max_x,next.max_y].every(Number.isFinite)||
      next.min_x>=next.max_x||next.min_y>=next.max_y)return;
    viewRef.current=next;setView(next);
    const position=resume(selectionRef.current,next);
    void write(latest=>({...latest,resume:position})).catch(()=>{});
  }
  async function discard(){
    const selected=selectionRef.current,position=resume(selected);
    await action(async()=>{
      await write(latest=>({...latest,workingForms:(latest.workingForms??[]).filter(f=>f.featureId!==selected),resume:position}),true);
      if(alive.current)setEditorEpoch(n=>n+1);
    });
  }
  async function commit(draft:Draft){
    const selected=selectionRef.current,position=resume(draft.feature_id);
    await action(async()=>{
      await write(latest=>queueDraft({...latest,workingForms:(latest.workingForms??[]).filter(f=>f.featureId!==selected),resume:position},draft),true);
      if(alive.current){selectionRef.current=draft.feature_id;setSelection(draft.feature_id);setEditorEpoch(n=>n+1);}
    });
  }
  async function synchronize(){
    await action(async()=>{
      const latest=await writer().flush();
      if(latest.workingForms?.length)throw Error("Hoàn tất hoặc bỏ các biểu mẫu đang sửa trước khi đồng bộ.");
      await sync(latest);
    });
  }
  const draft=record.drafts.find(d=>d.feature_id===selection),baseline=snapshot.features.find(f=>f.feature_id===selection);
  const workingForms=record.workingForms??[],canEdit=!disabled&&!acting&&!persistence.error&&!record.batch?.attempted;
  const receipt=record.batch?.receipt,createdPoints=record.drafts.filter(d=>d.op_type==="create").length;
  const queueStatus=receipt?(receipt.status==="applied"?"đã đồng bộ":"cần đối chiếu"):(record.batch?.attempted?"đã gửi, chờ xác nhận":"đang chờ");
  async function compareCurrent(){
    const selected=selectionRef.current,request=++compareRequest.current;setCompare(null);
    try{
      const layer=await getSpatialLayer(apiClient,snapshot.organization_id,snapshot.project_id,snapshot.layer_id);
      const feature=await getSpatialFeature(apiClient,snapshot.organization_id,snapshot.project_id,snapshot.layer_id,selected,
        {content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision});
      if(alive.current&&request===compareRequest.current&&selected===selectionRef.current)setCompare(feature.feature);
    }catch{
      if(alive.current&&request===compareRequest.current&&selected===selectionRef.current)setCompare("Không được phép xem hoặc đối tượng không còn tồn tại.");
    }
  }
  return <>
    <h2>{record.name} · {snapshot.layer_name}</h2>
    <p>EPSG:{snapshot.crs_code} · Hết hạn <time dateTime={snapshot.expires_at}>{displayTime.format(new Date(snapshot.expires_at))}</time></p>
    <details><summary>Phiên bản gói khảo sát</summary>
      <p>Thời điểm tạo <time dateTime={snapshot.created_at}>{snapshot.created_at}</time><br/>Phiên bản dữ liệu <code>{snapshot.content_revision}</code></p>
    </details>
    <p role="status" data-testid="offline-persistence" data-state={persistence.error?"error":persistence.pending?"saving":record.resume?"saved":"idle"}>
      {persistence.error?"Chưa lưu được trên thiết bị. Giữ trang này để kiểm tra phần đang nhập.":persistence.pending?"Đang lưu trên thiết bị…":record.resume?"Đã lưu trên thiết bị.":"Thay đổi được tự lưu trên thiết bị."}
    </p>
    {(persistence.error||actionError)&&<p role="alert">{persistence.error?.message??actionError}</p>}
    <OfflineMap bounds={snapshot.aoi_bbox} view={view} setView={move} features={snapshot.features} drafts={record.drafts} selection={selection} select={select}/>
    <label>Chọn đối tượng
      <select value={selection} disabled={disabled||acting||!!persistence.error} onChange={e=>select(e.target.value)}>
        <option value="">Chọn đối tượng</option>
        {selection==="new-point"&&<option value="new-point">Điểm mới</option>}
        {snapshot.features.map(f=><option key={f.feature_id} value={f.feature_id}>{f.feature_id}</option>)}
        {record.drafts.filter(d=>d.op_type==="create").map(d=><option key={d.feature_id} value={d.feature_id}>Nháp: {d.feature_id}</option>)}
      </select>
    </label>
    {snapshot.geometry_family==="Point"&&<button type="button" disabled={!canEdit} onClick={()=>select("new-point")}>Điểm mới</button>}
    {baseline&&<details><summary>Thuộc tính gốc (chưa thay đổi)</summary><pre>{JSON.stringify(baseline.properties,null,2)}</pre></details>}
    {selection&&(baseline||draft||selection==="new-point")&&<DraftEditor key={selection+":"+editorEpoch} id={selection} snapshot={snapshot} draft={draft}
      disabled={!canEdit} working={workingForms.find(form=>form.featureId===selection)} remember={remember} discard={discard} save={commit}/>}
    {workingForms.length>0&&<section><h3>Biểu mẫu đang sửa · {workingForms.length}</h3>
      <p>Hoàn tất hoặc bỏ các biểu mẫu này trước khi đồng bộ.</p>
      {workingForms.map(form=><button key={form.featureId} type="button" disabled={disabled||acting||!!persistence.error} onClick={()=>select(form.featureId)}>
        Sửa tiếp · {form.featureId==="new-point"?"Điểm mới":form.featureId}</button>)}
    </section>}
    <h3>Hàng đợi bản nháp · {record.drafts.length}</h3>
    {!receipt&&<p>Các thay đổi sẽ được gửi cùng nhau khi đồng bộ.</p>}
    <ul>{record.drafts.map(d=><li key={d.feature_id}>
      {d.op_type==="create"?"Tạo điểm":"Sửa thuộc tính"} — {d.feature_id} — {queueStatus}
      <button type="button" disabled={disabled||acting} onClick={()=>select(d.feature_id)}>Xem</button>
      {canEdit&&<button type="button" disabled={persistence.pending>0||workingForms.some(form=>form.featureId===d.feature_id)} onClick={()=>{
        if(window.confirm("Bỏ bản nháp này?"))void action(async()=>{
          const current=await writer().flush();
          if(current.workingForms?.some(form=>form.featureId===d.feature_id))throw Error("Hoàn tất hoặc bỏ phần đang sửa của đối tượng trước khi bỏ bản nháp.");
          const nextSelection=selectionRef.current===d.feature_id&&!snapshot.features.some(f=>f.feature_id===d.feature_id)?"":selectionRef.current;
          const position=resume(nextSelection);
          await write(latest=>({...latest,drafts:latest.drafts.filter(x=>x.feature_id!==d.feature_id),resume:position}),true);
          if(alive.current){selectionRef.current=nextSelection;setSelection(nextSelection);setEditorEpoch(n=>n+1);}
        }).catch(()=>{});
      }}>Bỏ nháp</button>}
    </li>)}</ul>
    {!receipt&&<button type="button" disabled={!online||disabled||acting||!!persistence.error||persistence.pending>0||!record.drafts.length||workingForms.length>0} onClick={()=>{
      if(window.confirm("Gửi toàn bộ nhóm thay đổi để máy chủ kiểm tra quyền và phiên bản?"))void synchronize().catch(()=>{});
    }}>{record.batch?.attempted?"Thử lại đúng nhóm đã gửi":"Đồng bộ nhóm bản nháp"}</button>}
    {receipt&&<section data-testid="offline-receipt"><h3>Kết quả đồng bộ đã lưu</h3>
      <p>{receipt.status==="applied"?"Đã chấp nhận toàn bộ nhóm.":"Nhóm không được xuất bản. Xem xung đột trong biên nhận."}</p>
      <p>{createdPoints} điểm mới · {record.drafts.length-createdPoints} bản sửa thuộc tính</p>
      <details><summary>Chi tiết biên nhận</summary><pre>{JSON.stringify(receipt,null,2)}</pre></details>
      {receipt.status!=="applied"&&<>
        <p>Chọn đối tượng để đối chiếu với dữ liệu hiện tại. Tải gói mới trước khi chỉnh sửa và gửi lại.</p>
        {baseline&&<button type="button" disabled={!online||disabled} onClick={()=>void compareCurrent()}>Đối chiếu dữ liệu hiện tại</button>}
        {compare!=null&&<pre>{JSON.stringify(compare,null,2)}</pre>}
      </>}
    </section>}
  </>;
}

export function OfflineFieldPage({standalone=false, project, onReturn}: {standalone?:boolean; project?:WorkbenchProject; onReturn?:()=>void} = {}) {
  const route = useParams();
  const {organizationId: org = "", projectId: prj = ""} = project ?? route;
  return <ScopedOfflinePage key={org+":"+prj} org={org} prj={prj} standalone={standalone} onReturn={onReturn}/>;
}
function ScopedOfflinePage({org,prj,standalone,onReturn}:{org:string;prj:string;standalone:boolean;onReturn?:()=>void}) {
  const [online, setOnline] = useState(navigator.onLine);
  const [shellReady, setShellReady] = useState(Boolean(navigator.serviceWorker?.controller));
  const [actor, setActor] = useState<string | null>(null);
  const [records, setRecords] = useState<PackageRecord[]>([]);
  const [server, setServer] = useState<OfflinePackage[]>([]);
  const [layers, setLayers] = useState<SpatialLayer[]>([]);
  const [active, setActive] = useState(()=>new URLSearchParams(location.hash.slice(1)).get("package")??"");
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [layerId, setLayerId] = useState("");
  const [name, setName] = useState("Gói hiện trường");
  const [ttl, setTtl] = useState("48");
  const [bbox, setBbox] = useState<Record<keyof Bounds, string>>({min_x:"",min_y:"",max_x:"",max_y:""});
  const [consent, setConsent] = useState(false);
  const [now, setNow] = useState(Date.now());
  const generation=useRef(0),mounted=useRef(true),flight=useRef(false);
  const flushWorkspace=useRef<(()=>Promise<PackageRecord>)|null>(null);
  const refreshing=useRef(false),refreshAfterFlight=useRef(false);
  const currentActor=useRef(actor);currentActor.current=actor;
  useEffect(()=>{mounted.current=true;return()=>{mounted.current=false;++generation.current}},[]);
  const record = records.find(r => r.id === active);
  const chosen = layers.find(l => l.id === layerId);
  useEffect(()=>{
    if(actor&&record&&!record.locked)history.replaceState(history.state,"",location.pathname+location.search+"#"+new URLSearchParams({package:record.id}));
  },[active,actor]);

  async function reloadScope(explicit=false) {
    if(refreshing.current)return;
    if(flight.current){refreshAfterFlight.current=true;return;}
    refreshing.current=true;setChecking(true);
    try {
      try{await flushWorkspace.current?.();}
      catch(err){
        if(!explicit || !window.confirm("Phần đang nhập chưa lưu được. Tải lại sẽ bỏ phần chưa lưu ở cửa sổ này. Tiếp tục?"))throw err;
      }
      if(!mounted.current)return;
      ++generation.current;currentActor.current=null;setActor(null);setSnapshot(null);
      setRefresh(n=>n+1);
    }catch(err){if(mounted.current)setError(errorText(err));}
    finally{refreshing.current=false;if(mounted.current)setChecking(false);}
  }

  useEffect(() => {
    const status = () => {setOnline(navigator.onLine);void reloadScope();};
    const storage = (event:StorageEvent) => {
      if(event.key!==null && event.key!=="ovg-offline-actor-v1")return;
      // An account lock/change is immediate; pending edits may never publish into another session.
      ++generation.current;currentActor.current=null;setActor(null);setSnapshot(null);setRecords([]);setRefresh(n=>n+1);
    };
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    window.addEventListener("online", status); window.addEventListener("offline", status);
    window.addEventListener("storage", storage);
    const onFocus = () => {if (navigator.onLine&&!flight.current) status();};
    window.addEventListener("focus", onFocus);
    let mounted = true;
    const checkShell = () => {if (mounted) setShellReady(Boolean(navigator.serviceWorker?.controller));};
    navigator.serviceWorker?.addEventListener("controllerchange", checkShell);
    checkShell();
    void navigator.serviceWorker?.ready.then(checkShell);
    return () => {mounted = false; clearInterval(timer);window.removeEventListener("online", status);window.removeEventListener("offline", status);window.removeEventListener("storage", storage);window.removeEventListener("focus", onFocus);navigator.serviceWorker?.removeEventListener("controllerchange", checkShell);};
  }, []);
  useEffect(() => {
    let live = true;const seq=++generation.current;currentActor.current=null;
    const connected=navigator.onLine;setOnline(connected);
    setActor(null); setSnapshot(null); setRecords([]); setServer([]); setLayers([]);
    async function load() {
      let actorId: string | null = activeOfflineActor();
      try {
        let packages: OfflinePackage[] = [];
        let layerRows: SpatialLayer[] = [];
        if (connected) {
          const user = await getCurrentUser(apiClient);
          if (!live||generation.current!==seq) return;
          observeOnlineActor(user.id);
          actorId = user.status === "active" ? user.id : null;
          if (!actorId) { lockOfflineActor(); return; }
          const [p,l] = await Promise.all([listOfflinePackages(apiClient, org, prj), listSpatialLayers(apiClient, org, prj, {limit:100})]);
          if (!live||generation.current!==seq) return;
          packages = p.items; layerRows = l.items.filter(layer => layer.source.kind !== "reference_fixture" && layer.source.validation_state === "ready" && layer.source.lifecycle === "active" && layer.capabilities.some(c => c.name === "edit" && c.available && c.actor_authorized));
        } else actorId = activeOfflineActor();
        if (!actorId) throw new Error("Thiết bị chưa được mở khóa ngoại tuyến bởi tài khoản hợp lệ.");
        let local = await listLocalPackages(actorId, org, prj);
        if (!live||generation.current!==seq) return;
        if (connected) {
          local = await Promise.all(local.map(r => {
            const p = packages.find(item => item.id === r.id);
            return !r.locked && (!p || p.revoked_at || p.sha256 !== r.gpkgSha || p.expires_at!==r.expiresAt ||
              !p.layer_pins.some(pin=>pin.snapshot_sha256===r.snapshotSha)) ? saveRecord({...r, locked:true}) : Promise.resolve(r);
          }));
        }
        if (!live||generation.current!==seq) return;
        const eligible=local.filter(r=>!r.locked && Date.parse(r.expiresAt)>Date.now());
        const latest=eligible.filter(r=>r.resume).sort((a,b)=>b.resume!.savedAt-a.resume!.savedAt)[0];
        setActive(id=>eligible.some(r=>r.id===id)?id:latest?.id??"");
        currentActor.current=actorId;setRecords(local); setServer(packages); setLayers(layerRows); setActor(actorId);
        setError("");
      } catch (err) {
        if (!live||generation.current!==seq) return;
        if (err instanceof ApiError && [401,403,404].includes(err.status)) {
          lockOfflineActor();
          if (actorId && [403,404].includes(err.status)) {
            try { await lockLocalScope(actorId, org, prj); }
            catch (lockErr) { if (live) setError(errorText(lockErr)); return; }
          }
        }
        if (live) setError(errorText(err));
      }
    }
    void load();
    return () => {live = false;};
  }, [refresh, org, prj]);

  useEffect(() => {
    let live = true;
    setSnapshot(null);
    if (record && actor === record.actorId) void verifyRecord(record).then(s => { if(live) setSnapshot(s); })
      .catch(err => {if(live) setError(errorText(err));});
    return () => {live = false;};
  // Draft/viewport writes do not alter these verified bytes. Keep the editor mounted
  // and focused instead of rehashing the whole GeoPackage after every keystroke.
  }, [record?.id, record?.snapshotSha, record?.gpkgSha, record?.snapshotBytes, record?.gpkgBytes, record?.locked, record?.expiresAt, actor]);

  function ensureActor(): string {
    if (!mounted.current||!actor||currentActor.current!==actor) throw new Error("Cần xác thực tài khoản.");
    if (!navigator.onLine && activeOfflineActor() !== actor) throw new Error("Phiên ngoại tuyến đã khóa.");
    return actor;
  }
  async function verifyOnlineActor() {
    const expected = ensureActor(),seq=generation.current;
    if(!navigator.onLine)throw new Error("Cần kết nối để xác thực tài khoản.");
    let user;
    try{user=await getCurrentUser(apiClient);}
    catch(err){
      if(err instanceof ApiError&&[401,403,404].includes(err.status)&&mounted.current&&generation.current===seq){
        ++generation.current;currentActor.current=null;lockOfflineActor();setActor(null);setSnapshot(null);setRecords([]);setServer([]);setLayers([]);setError("Quyền truy cập không còn hợp lệ. Hãy đăng nhập lại.");
      }
      throw err;
    }
    if(!mounted.current||generation.current!==seq||currentActor.current!==expected)throw new Error("Phiên đã thay đổi.");
    if (user.id !== expected || user.status !== "active") {
      ++generation.current;currentActor.current=null;lockOfflineActor(); setActor(null); setSnapshot(null);setRecords([]); throw new Error("Tài khoản đã thay đổi; dữ liệu được khóa.");
    }
    return expected;
  }
  async function persist(next: PackageRecord) {
    if (ensureActor() !== next.actorId || next.organizationId!==org || next.projectId!==prj) throw new Error("Gói không thuộc tài khoản hoặc dự án.");
    const seq=generation.current;
    const updated = await saveRecord(next);
    if(!mounted.current||generation.current!==seq||currentActor.current!==next.actorId)throw new Error("Gói đã lưu; phiên thay đổi, hãy mở lại để kiểm tra.");
    setRecords(rows => rows.map(r => r.id === updated.id ? updated : r));
    return updated;
  }
  async function download(pkg: OfflinePackage, actorId: string) {
    if (!shellReady || !window.isSecureContext) throw new Error("Cần bản production HTTPS hoặc localhost với shell ngoại tuyến sẵn sàng.");
    if (records.length >= 5) throw new Error("Tối đa 5 gói trong dự án trên thiết bị; hãy xóa gói không dùng.");
    const base = path(org, prj, pkg.id);
    const requestGeneration=generation.current;
    let gpkg:Response,projection:Response;
    try {
      [gpkg,projection]=await Promise.all([
        apiClient.requestRaw(base+"/download",{cache:"no-store"}),
        apiClient.requestRaw(base+"/snapshot",{cache:"no-store"})
      ]);
    }catch(err){
      if(err instanceof ApiError&&[401,403,404].includes(err.status)){
        if(mounted.current&&generation.current===requestGeneration&&currentActor.current===actorId){
          ++generation.current;currentActor.current=null;lockOfflineActor();setActor(null);setSnapshot(null);setRecords([]);setServer([]);setLayers([]);
          setError("Quyền tải gói không còn hợp lệ. Dữ liệu trên thiết bị đã khóa.");
        }
        if([403,404].includes(err.status))await lockLocalScope(actorId,org,prj);
      }
      throw err;
    }
    const verified = await makeRecord(pkg, await projection.arrayBuffer(), await gpkg.arrayBuffer(), actorId, org, prj);
    await verifyOnlineActor();
    const seq=generation.current;
    const installed = await installRecord(verified);
    if(!mounted.current||generation.current!==seq||currentActor.current!==actorId)throw new Error("Gói đã lưu nhưng phiên thay đổi; không mở khóa thiết bị.");
    unlockOfflineActor(actorId);
    setRecords(rows => [...rows, installed]); setActive(pkg.id);
    setNotice("Gói đã kiểm tra checksum và lưu trên thiết bị.");
  }
  async function withBusy(fn: () => Promise<void>) {
    if(flight.current||refreshing.current)return;flight.current=true;const seq=generation.current;
    setBusy(true); setError(""); setNotice("");
    try {await flushWorkspace.current?.();await fn();} catch (err) {if(mounted.current&&generation.current===seq)setError(errorText(err));} finally {
      flight.current=false;if(mounted.current)setBusy(false);
      if(refreshAfterFlight.current){refreshAfterFlight.current=false;void reloadScope();}
    }
  }

  async function issue() {
    await withBusy(async () => {
      if (!consent || !chosen) throw new Error("Hãy chọn lớp và xác nhận chính sách lưu trên thiết bị.");
      const actorId = await verifyOnlineActor();
      const coords = Object.fromEntries(Object.entries(bbox).map(([k,v]) => [k, v.trim() ? Number(v) : NaN])) as Bounds;
      if (!Object.values(coords).every(Number.isFinite) || coords.min_x >= coords.max_x || coords.min_y >= coords.max_y) throw new Error("Vùng dữ liệu không hợp lệ.");
      const csrf = await loadCsrfToken(apiClient);
      const pkg = await createOfflinePackage(apiClient, org, prj, {name, layer_id: layerId, aoi_bbox:coords, ttl_hours:Number(ttl),local_storage_confirmed:true}, csrf);
      setServer(rows => [pkg,...rows]);
      await download(pkg, actorId);
    });
  }

  async function sync(record: PackageRecord) {
    if (!record.batch || record.batch.receipt) return;
    await withBusy(async () => {
      await verifyRecord(record);
      if(record.workingForms?.length)throw Error("Hoàn tất hoặc bỏ các biểu mẫu đang sửa trước khi đồng bộ.");
      await verifyOnlineActor();
      // Commit attempted state first, so retry after shutdown uses identical group ID/content.
      const seq=generation.current;
      let pending = record;
      if (!record.batch?.attempted) {
        if (!record.batch) throw new Error("Không có nhóm bản nháp.");
        pending = await saveRecord({...record, batch:{...record.batch, attempted:true}});
        if(!mounted.current||generation.current!==seq||currentActor.current!==pending.actorId)throw new Error("Nhóm đã đóng băng; mở lại gói để tiếp tục.");
        setRecords(rows => rows.map(r => r.id === pending.id ? pending : r));
      }
      if (!pending.batch) throw new Error("Không có nhóm bản nháp.");
      try {
        const csrf = await loadCsrfToken(apiClient);
        await verifyOnlineActor();
        if(generation.current!==seq)throw new Error("Phiên đã thay đổi.");
        const receipt = verifySyncReceipt(pending,await syncOfflineOutbox(apiClient, org, prj, pending.id, {operation_id:pending.batch.id,operations:wireDrafts(pending.drafts)}, csrf));
        if(!mounted.current||generation.current!==seq||currentActor.current!==pending.actorId)throw new Error("Phiên đã thay đổi; mở lại và gửi đúng nhóm để lấy biên nhận.");
        const completed = {...pending, batch:{...pending.batch, receipt}};
        await persist(completed);
        setNotice("Đã lưu kết quả máy chủ; bản nháp được giữ để đối chiếu.");
      } catch (err) {
        if (err instanceof ApiError && [401,403,404].includes(err.status)) {
          if(mounted.current&&generation.current===seq&&currentActor.current===pending.actorId){++generation.current;currentActor.current=null;lockOfflineActor(); setActor(null); setSnapshot(null); setRecords([]); setServer([]); setLayers([]);setError("Quyền truy cập không còn hợp lệ.");}
          if ([403,404].includes(err.status)) await lockLocalScope(pending.actorId, org, prj);
        } else if (err instanceof ApiError && [409,422].includes(err.status)) {
          throw new Error("Máy chủ báo lỗi "+err.status+". Chưa có biên nhận xác minh; giữ nguyên nhóm đã gửi để đối chiếu. Không tự đổi mã hoặc nội dung nhóm.");
        }
        throw err;
      }
    });
  }

  const content=<main className="offline-page" data-testid="offline-field-page">
    <h1>Khảo sát ngoại tuyến</h1>
    <p><strong data-testid="offline-connectivity">{online ? "Trực tuyến" : "Mất kết nối"}</strong> · {actor ? (online ? "Đã xác minh tài khoản" : "Đã mở khóa dữ liệu trên máy") : "Dữ liệu đang khóa"} · Ứng dụng ngoại tuyến <strong data-testid="offline-shell">{shellReady ? "đã sẵn sàng" : "chưa sẵn sàng"}</strong></p>
    <details><summary>Điều kiện lưu trên thiết bị</summary><p>Gói chỉ dành cho dữ liệu được phép lưu cục bộ trên thiết bị tin cậy. Không có mã hóa bổ sung hoặc xóa từ xa; hạn dùng dựa vào đồng hồ thiết bị. Thu hồi trên máy chủ được kiểm tra khi kết nối lại.</p></details>
    {online && <p>{onReturn ? <button type="button" disabled={busy || checking} onClick={()=>void withBusy(async()=>onReturn())}>Về dự án</button> : <Link reloadDocument to={`/app/organizations/${org}/projects/${prj}/platform-hub`} onClick={(event:MouseEvent<HTMLAnchorElement>)=>{
      if(event.ctrlKey||event.metaKey||event.shiftKey||event.altKey)return;
      event.preventDefault();const href=event.currentTarget.href;void withBusy(async()=>{location.assign(href);});
    }}>Về dự án</Link>} · <button disabled={busy||checking} onClick={() => void reloadScope(true)}>Kiểm tra lại quyền và gói</button></p>}
    {error && <p role="alert">{error}</p>}{notice && <p role="status">{notice}</p>}
    {record && snapshot && snapshot.package_id===record.id && snapshot.actor_id===actor && actor === record.actorId && !record.locked && Date.parse(record.expiresAt)>now &&
      <OpenPackage key={record.id} record={record} snapshot={snapshot} online={online} disabled={busy||checking}
        flushWorkspace={flushWorkspace} guard={next=>{
          if(ensureActor()!==next.actorId||next.organizationId!==org||next.projectId!==prj)throw Error("Phiên lưu không khớp tài khoản hoặc dự án.");
        }}
        save={async next => {
          if(Date.parse(next.expiresAt)<=Date.now()) throw new Error("Gói hết hạn.");
          try{return await persist(next);}catch(err){setError(errorText(err));throw err;}
        }} sync={sync}/>}
    {online && actor && <section className="offline-form">
      <h2>Chuẩn bị gói</h2>
      <p>Tối đa 5000 đối tượng, 14 ngày, dữ liệu nội bộ có quyền sửa; chỉ thuộc tính và điểm mới. Hệ tọa độ gốc, không tự chuyển đổi.</p>
      <label>Tên gói<input value={name} onChange={e=>setName(e.target.value)}/></label>
      <label>Lớp được cấp quyền<select value={layerId} onChange={e=>{setLayerId(e.target.value);setBbox({min_x:"",min_y:"",max_x:"",max_y:""});}}>
        <option value="">Chọn lớp</option>{layers.map(l=><option key={l.id} value={l.id}>{l.name} — EPSG:{l.source.stored_crs?.code} ({l.source.feature_count ?? "?"} đối tượng toàn lớp)</option>)}
      </select></label>
      {chosen && <p>EPSG:{chosen.source.stored_crs?.code} · Phiên bản {chosen.source.content_revision}. Chỉ đối tượng nằm hoàn toàn trong vùng chọn mới được bao gồm; đối tượng giao ranh giới bị loại, không cắt hình học. Lớp không hỗ trợ không được đóng gói.</p>}
      {chosen?.source.extent && <button type="button" onClick={() => {
        const e = chosen.source.extent;
        if(e) setBbox({min_x:String(e.min_x),min_y:String(e.min_y),max_x:String(e.max_x),max_y:String(e.max_y)});
      }}>Dùng biên lớp (có thể chỉnh)</button>}
      {(["min_x","min_y","max_x","max_y"] as const).map(k=><label key={k}>{k}<input value={bbox[k]} onChange={e => setBbox(b=>({...b,[k]:e.target.value}))}/></label>)}
      <label>Giờ hiệu lực (1–336)<input type="number" min="1" max="336" value={ttl} onChange={e=>setTtl(e.target.value)}/></label>
      <label><input type="checkbox" checked={consent} onChange={e=>setConsent(e.target.checked)}/> Tôi xác nhận lớp không chứa dữ liệu nhạy cảm/bảo vệ và được phép lưu trên thiết bị này.</label>
      <button disabled={busy || !consent || !chosen || !shellReady} type="button" onClick={()=>void issue()}>Tạo & tải gói đã xác minh</button>
      <h3>Gói đã cấp chưa tải</h3>
      <ul>{server.filter(p=>!records.some(r=>r.id===p.id) && !p.revoked_at && Date.parse(p.expires_at)>now).map(p=><li key={p.id}>{p.name} | {p.feature_count} đối tượng | {p.byte_size} byte
        <button type="button" disabled={busy || !consent || !shellReady} onClick={()=>void withBusy(async()=>download(p,await verifyOnlineActor()))}>Tải & xác minh</button>
      </li>)}</ul>
    </section>}
    {actor && <section>
      <h2>Gói lưu trên thiết bị</h2>
      {online && shellReady && <button type="button" disabled={busy} onClick={()=>void withBusy(async()=>{
        if (!window.confirm("Mở khóa các gói còn hiệu lực cho tài khoản này khi mất mạng?")) return;
        unlockOfflineActor(await verifyOnlineActor()); setNotice("Thiết bị đã mở khóa ngoại tuyến.");
      })}>Mở khóa ngoại tuyến cho tài khoản này</button>}
      {!records.length && <p>Chưa có gói được tải.</p>}
      <ul>{records.map(r=><li key={r.id}><strong>{r.name}</strong> · {r.locked ? "Bị khóa" : Date.parse(r.expiresAt)<=now ? "Hết hạn" : "Đã tải (kiểm tra khi mở)"} · {r.drafts.length} nháp
        <button type="button" disabled={busy || checking || r.locked || Date.parse(r.expiresAt)<=now} onClick={()=>void withBusy(async()=>{
          await flushWorkspace.current?.();setActive(r.id);
        })}>Mở gói</button>
        <button type="button" disabled={busy} onClick={()=>void withBusy(async()=>{
          const flushed=await flushWorkspace.current?.(),latest=flushed?.id===r.id?flushed:r;
          if(!window.confirm("Xóa gói cục bộ? " + (latest.drafts.length||latest.workingForms?.length ? "Bản nháp và phần đang sửa có thể không khôi phục được." : ""))) return;
          ensureActor(); await removeRecord(latest); setRecords(rows=>rows.filter(x=>x.id!==r.id)); if(active===r.id)setActive("");
        })}>Xóa gói</button>
      </li>)}</ul>
      <button type="button" disabled={busy||checking} onClick={()=>void withBusy(async()=>{
        await flushWorkspace.current?.();++generation.current;currentActor.current=null;lockOfflineActor();setActor(null);setSnapshot(null);setRecords([]);
      })}>Khóa thiết bị ngoại tuyến</button>
    </section>}
  </main>;
  return standalone?<ProjectWorkbenchFrame className="ovg-offline-workbench"
    project={<strong className="ovg-offline-project" title={prj}>{prj}</strong>}
    storage={<ProjectStorageMode mode="offline" switchHref={online?projectModePath("online",org,prj):undefined}
      switchMode={href=>withBusy(async()=>{location.assign(href);})} reason="Kết nối mạng để mở dự án trên máy chủ."/>}>
    {content}</ProjectWorkbenchFrame>:content;
}
