import {DesktopAppearance} from "./DesktopAppearance";
import {useCallback,useEffect,useRef,useState} from "react";
import DesktopProject from "./DesktopProject";
import UnifiedWorkbench,{type AdvancedMode} from "./UnifiedWorkbench";
import {desktop,localPlugins,type ConnectedStatus,type Capabilities,type Project,type Opened,type WorkspaceDisplay} from "./transport";
import "./desktop.css";
import "./studio.css";
import {StudioHome,StudioCommands,STUDIO_COMMAND_EVENT,type StudioMode,type Command,readRecent,saveRecent} from "./StudioShell";

const MAX_DOCUMENTS=3; // Host also enforces its shared eight-handle budget.
type StudioDocument=Opened & {mode:StudioMode};
export default function DesktopEntry(){
  const [unifiedMode,setUnifiedMode]=useState(false);
  const unifiedRef=useRef(false);
  unifiedRef.current=unifiedMode;
  const [advancedMode,setAdvancedMode]=useState<AdvancedMode>("cad");
  const [mode,setMode]=useState<StudioMode>("gis");
  const [recent,setRecent]=useState(readRecent);
  const [diagnostics,setDiagnostics]=useState(false);
  const [displays,setDisplays]=useState<WorkspaceDisplay[]>([]);
  const [displayPicker,setDisplayPicker]=useState(false);
  const [palette,setPalette]=useState(false);
  const [caps,setCaps]=useState<Capabilities>();
  const [connection,setConnection]=useState<ConnectedStatus>();
  const [projects,setProjects]=useState<Project[]>([]);
  const [documents,setDocuments]=useState<StudioDocument[]>([]);
  const documentsRef=useRef<StudioDocument[]>([]);
  const [activeId,setActiveId]=useState<string>();
  const opened=documents.find(d=>d.id===activeId);
  const [home,setHome]=useState(true);
  const [busy,setBusy]=useState(false);
  const [activity,setActivity]=useState<Record<string,boolean>>({});
  const activityRef=useRef<Record<string,boolean>>({});
  const reportActivity=useCallback((id:string,value:boolean)=>{
    activityRef.current={...activityRef.current,[id]:value};
    setActivity(old=>old[id]===value?old:{...old,[id]:value});
  },[]);
  const projectBusy=!!(activeId&&activity[activeId]);
  const [message,setMessage]=useState("");
  const [result,setResult]=useState("");
  const [jobActive,setJobActive]=useState(false);
  const active=useRef<Opened|undefined>(undefined);
  const running=useRef(false);
  const mounted=useRef(true);
  const job=useRef<{handle:string;id:string}|undefined>(undefined);
  const refresh=useCallback(async()=>setProjects(await desktop.list()),[]);
  const execute=useCallback(async (f:()=>Promise<void>)=>{
    if(running.current)return;
    running.current=true;setBusy(true);setMessage("");
    try{await f()}catch(e){if(mounted.current)setMessage(String(e))}
    finally{running.current=false;if(mounted.current)setBusy(false)}
  },[]);
  const selectDocument=useCallback((id:string)=>{
    const d=documentsRef.current.find(v=>v.id===id);if(!d)return;
    active.current=d;setActiveId(id);setMode(d.mode);setHome(false);setResult("");
  },[]);
  const closeDocument=useCallback(async(id:string)=>{
    const w=documentsRef.current.find(d=>d.id===id);if(!w)return;
    if(activityRef.current[id])throw Error("Hãy hoàn tất hoặc hủy bản nháp/tác vụ của dự án trước khi đóng.");
    await desktop.close(w.handle);
    const next=documentsRef.current.filter(d=>d.id!==id);documentsRef.current=next;setDocuments(next);
    delete activityRef.current[id];setActivity(old=>Object.fromEntries(Object.entries(old).filter(([key])=>key!==id)));
    if(active.current?.id===id){const other=next.at(-1);if(other)selectDocument(other.id);else{active.current=undefined;setActiveId(undefined);setHome(true);setResult("")}}
  },[selectDocument]);
  const close=useCallback(async()=>{if(active.current)await closeDocument(active.current.id)},[closeDocument]);
  const open=useCallback(async(id:string,requestedMode:StudioMode="gis")=>{
    if(documentsRef.current.some(d=>d.id===id)){selectDocument(id);return}
    if(documentsRef.current.length>=MAX_DOCUMENTS)throw Error("Tối đa ba dự án mở đồng thời. Hãy đóng một dự án.");
    let w:Opened;try{w=await desktop.open(id)}catch(e){if(String(e).includes("RESOURCE_LIMIT"))throw Error("Đã đạt giới hạn phiên native (8 handle dùng chung cho dự án và lớp). Đóng bớt lớp hoặc dự án.");throw e}
    if(!mounted.current){await desktop.close(w.handle);return}
    const next=[...documentsRef.current,{...w,mode:requestedMode}];documentsRef.current=next;setDocuments(next);selectDocument(id);
  },[selectDocument]);
  const remember=useCallback((id:string,name?:string)=>setRecent(old=>{const next={...old,[id]:{name:name||old[id]?.name||"Dự án "+id.slice(0,8),lastOpened:Date.now()}};saveRecent(next);return next}),[]);
  const create=useCallback(async(name?:string,requestedMode:StudioMode="gis")=>{
    if(documentsRef.current.length>=MAX_DOCUMENTS)throw Error("Đã đạt giới hạn dự án mở.");
    const p=await desktop.create();remember(p.id,name);await refresh();await open(p.id,requestedMode);
  },[refresh,open,remember]);
  useEffect(()=>{
    mounted.current=true;
    void execute(async()=>{const c=await desktop.capabilities();if(c.protocol_version!==1||!c.standalone)throw new Error("INCOMPATIBLE_HOST");setCaps(c);await refresh();setConnection(await localPlugins.status())});
    let unlisten:(()=>void)|undefined;let disposed=false;
    void desktop.menu(id=>{if(unifiedRef.current){setMessage("Dùng các lệnh dự án trong workspace SQLite.");return}if(id==="new")void execute(create);if(id==="close-workspace")void execute(close)})
      .then(fn=>{if(disposed)fn();else unlisten=fn}).catch(e=>setMessage(String(e)));
    return()=>{disposed=true;mounted.current=false;unlisten?.();for(const w of documentsRef.current)void desktop.close(w.handle).catch(()=>{})};
  },[execute,refresh,create,close]);
  const transform=()=>execute(async()=>{
    const w=active.current;if(!w)return;setResult("");
    const id=await desktop.transform(w.handle,4326,3857,[106.7,11]);
    job.current={handle:w.handle,id};setJobActive(true);
    try{
      for(let i=0;i<200;i++){
        if(!mounted.current||job.current?.id!==id)return;
        const p=await desktop.poll(w.handle,id);
        if(job.current?.id!==id)return;
        if(p.status==="complete"){setResult(p.xy.map(x=>x.toFixed(3)).join(", "));return}
        await new Promise(r=>setTimeout(r,50));
      }
      await desktop.cancel(w.handle,id);throw new Error("JOB_TIMEOUT");
    }finally{if(job.current?.id===id){job.current=undefined;if(mounted.current)setJobActive(false)}}
  });
  const cancel=async()=>{
    const j=job.current;if(!j)return;job.current=undefined;setJobActive(false);
    try{await desktop.cancel(j.handle,j.id)}catch(e){setMessage(String(e))}
  };
  const ready=!!caps&&!busy;
  const projectReady=ready&&!projectBusy;
  const createProject=(name:string,workspace:StudioMode)=>{void execute(()=>create(name,workspace))};
  const restore=()=>void execute(async()=>{const p=await desktop.restoreProject();if(p){remember(p.id);await refresh();await open(p.id)}});
  const switchAdvanced=(next:AdvancedMode)=>{
    if(unifiedMode){setAdvancedMode(next);return}
    if(!documents.length||window.confirm("Mở kho SQLite riêng cho CAD/3D/phân tích? Các dự án GeoPackage vẫn mở trong phiên. Dữ liệu không tự động chuyển đổi.")){setAdvancedMode(next);setUnifiedMode(true)}
  };
  const returnLocal=(next:StudioMode)=>{
    if(unifiedMode&&!window.confirm("Đóng không gian SQLite và trở về GeoPackage? Hãy lưu các chỉnh sửa trước khi rời."))return;
    setUnifiedMode(false);setMode(next);
    const id=active.current?.id;if(id){const docs=documentsRef.current.map(d=>d.id===id?{...d,mode:next}:d);documentsRef.current=docs;setDocuments(docs);setHome(false)}
  };
  const advancedTabs:readonly {id:AdvancedMode;label:string}[]=[{id:"cad",label:"CAD"},{id:"scene",label:"3D"},{id:"analysis",label:"Phân tích"},{id:"layout",label:"In & xuất bản"}];
  const dispatchStudio=(id:string)=>window.dispatchEvent(new CustomEvent(STUDIO_COMMAND_EVENT,{detail:id}));
  const command=(id:string,group:string,vi:string,en:string,enabled:boolean,run:()=>void):Command=>({id,group,labels:{vi,en},platforms:["desktop"],enabled:()=>enabled,run});
  const commands:Command[]=[
    command("project.new","Tệp","Dự án mới","New project",ready&&!unifiedMode&&documents.length<MAX_DOCUMENTS,()=>{const name=window.prompt("Tên dự án","Dự án mới");if(name?.trim())createProject(name.trim().slice(0,128),mode)}),
    command("project.open","Tệp","Mở dự án khác","Open project",ready&&!unifiedMode,()=>setHome(true)),
    command("project.restore","Tệp","Khôi phục dự án","Restore project",projectReady&&!unifiedMode,restore),
    command("project.restore_gpkg","Tệp","Khôi phục GeoPackage","Restore GeoPackage",projectReady&&!unifiedMode,()=>void execute(async()=>{const p=await desktop.restoreSnapshot();if(p){remember(p.id);await refresh();await open(p.id)}})),
    command("project.backup","Tệp","Sao lưu dự án","Back up project",projectReady&&!!opened&&!unifiedMode,()=>void execute(async()=>{if(opened)await desktop.backupProject(opened.handle)})),
    command("project.close","Tệp","Đóng dự án","Close project",projectReady&&!!opened&&!unifiedMode&&!home,()=>void execute(close)),
    command("edit.undo","Biên tập","Hoàn tác","Undo",projectReady&&!!opened&&!unifiedMode,()=>dispatchStudio("edit.undo")),
    command("edit.redo","Biên tập","Làm lại","Redo",projectReady&&!!opened&&!unifiedMode,()=>dispatchStudio("edit.redo")),
    command("view.layers","Hiển thị","Lớp & dữ liệu","Layers and data",projectReady&&!!opened&&!unifiedMode,()=>dispatchStudio("view.layers")),
    command("view.attributes","Hiển thị","Bảng thuộc tính","Attribute table",projectReady&&!!opened&&!unifiedMode,()=>dispatchStudio("view.attributes")),
    command("layer.manage","Lớp","Quản lý lớp","Manage layers",projectReady&&!!opened&&!unifiedMode,()=>dispatchStudio("view.layers")),
    command("layer.import_geojson","Lớp","Nhập GeoJSON","Import GeoJSON",projectReady&&!!opened&&!unifiedMode,()=>dispatchStudio("layer.import_geojson")),
    command("workspace.gis","GIS","Không gian GIS","GIS workspace",ready,()=>returnLocal("gis")),
    command("workspace.cad","CAD","Không gian CAD","CAD workspace",projectReady,()=>switchAdvanced("cad")),
    command("workspace.3d","3D","Không gian 3D","3D workspace",projectReady,()=>switchAdvanced("scene")),
    command("workspace.photo","Flycam","Xử lý ảnh Flycam","Photogrammetry workspace",ready,()=>returnLocal("photo")),
    command("view.photo","Flycam","Bảng xử lý Flycam","Photogrammetry panel",projectReady&&!!opened&&!unifiedMode,()=>dispatchStudio("view.photo")),
    command("workspace.processing","Xử lý","Công cụ xử lý","Processing workspace",projectReady,()=>switchAdvanced("analysis")),
    command("workspace.plugins","Plugins","Plugin & Processing","Plugins and processing",projectReady,()=>switchAdvanced("analysis")),
    command("workspace.layout","Cửa sổ","In & xuất bản","Print and layout",projectReady,()=>switchAdvanced("layout")),
    command("window.move_display","Cửa sổ","Di chuyển sang màn hình khác","Move to another display",ready,()=>void execute(async()=>{setDisplays(await desktop.displays());setDisplayPicker(true)})),
    command("help.diagnostics","Trợ giúp","Chẩn đoán hệ thống","System diagnostics",true,()=>setDiagnostics(v=>!v)),
  ];
  useEffect(()=>{const key=(e:KeyboardEvent)=>{if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==="k"){e.preventDefault();setPalette(v=>!v)}if((e.ctrlKey||e.metaKey)&&!e.repeat&&!e.defaultPrevented&&!unifiedMode&&!document.querySelector("dialog[open]")){if(e.key.toLowerCase()==="n"&&!e.shiftKey){e.preventDefault();if(ready)setHome(true)}if(e.key.toLowerCase()==="w"&&e.shiftKey){e.preventDefault();if(projectReady)void execute(close)}}if(e.key==="Escape")setPalette(false)};window.addEventListener("keydown",key);return()=>window.removeEventListener("keydown",key)},[unifiedMode,ready,projectReady,execute,close]);
  useEffect(()=>{document.title=opened&&!home&&!unifiedMode?(recent[opened.id]?.name??"Dự án")+" — OpenVietGIS Studio":"OpenVietGIS Studio"},[opened,home,unifiedMode,recent]);
  return <div className="ovg-desktop ovg-studio">
    <div className="studio-menubar"><StudioCommands commands={commands} palette={palette} onClose={()=>setPalette(false)} onError={setMessage} context={()=>({scope:opened?.id??"desktop-home",locale:"vi",platform:"desktop",documentType:unifiedMode?advancedMode:mode,capabilities:new Set(Object.entries(caps??{}).filter(([,v])=>v===true).map(([k])=>k))})}/><span className="studio-spacer"/><button className="studio-search" title="Tìm lệnh (Ctrl+K)" onClick={()=>setPalette(true)}>Tìm lệnh <kbd>Ctrl K</kbd></button><details className="studio-appearance-menu"><summary title="Giao diện">Giao diện</summary><div><DesktopAppearance/></div></details></div>
    <nav className="studio-workspaces" aria-label="Không gian làm việc"><button aria-pressed={!unifiedMode&&mode==="gis"} disabled={!ready} onClick={()=>returnLocal("gis")}>GIS</button>{advancedTabs.map(t=><button key={t.id} aria-pressed={unifiedMode&&advancedMode===t.id} disabled={!projectReady} onClick={()=>switchAdvanced(t.id)}>{t.label}</button>)}<button aria-pressed={!unifiedMode&&mode==="photo"} disabled={!ready} onClick={()=>returnLocal("photo")}>Xử lý ảnh Flycam</button><span className="studio-spacer"/><span>{connection?.cloud&&connection.managed?"Kết nối khả dụng":"Cục bộ · Offline"}</span></nav>
    {displayPicker&&<section className="studio-display-picker" aria-label="Chọn màn hình"><strong>Di chuyển cửa sổ Studio</strong>{displays.map(d=><button key={JSON.stringify(d.key)} disabled={busy||d.current} onClick={()=>void execute(async()=>{await desktop.moveDisplay(d.key);setDisplays(await desktop.displays());setDisplayPicker(false)})}>{d.name} · {d.key.width} × {d.key.height}{d.current?" (hiện tại)":""}</button>)}<button onClick={()=>setDisplayPicker(false)}>Đóng</button><small>Di chuyển cửa sổ hiện tại; chưa hỗ trợ cửa sổ tài liệu độc lập.</small></section>}
    {!unifiedMode&&<nav className="studio-document-tabs" aria-label="Dự án đang mở"><button aria-pressed={home} disabled={!ready} onClick={()=>setHome(true)}>＋ Dự án</button>{documents.map(d=><div key={d.id} className="studio-document-tab"><button aria-pressed={!home&&d.id===activeId} disabled={!ready} onClick={()=>selectDocument(d.id)}>{recent[d.id]?.name??"Dự án "+d.id.slice(0,8)}{activity[d.id]?" •":""}</button><button aria-label={"Đóng "+(recent[d.id]?.name??d.id)} disabled={!ready||activity[d.id]} onClick={()=>void execute(()=>closeDocument(d.id))}>×</button></div>)}</nav>}
    <main className="studio-main">
      {documents.map(d=><div key={d.handle} className="studio-document-body" hidden={unifiedMode||home||d.id!==activeId}>{caps?.local_edit&&caps.viewport?<StudioProjectDocument document={d} reportActivity={reportActivity}/>:<p role="alert">Host chưa cung cấp bản đồ cục bộ.</p>}</div>)}
      {unifiedMode?<UnifiedWorkbench mode={advancedMode}/>:home?<StudioHome projects={projects} recent={recent} mode={mode} ready={ready} onCreate={createProject} onOpen={id=>void execute(async()=>{await open(id,mode);remember(id)})} onRestore={restore} onRefresh={()=>void execute(refresh)}/>:null}
    </main>
    {diagnostics&&<section className="studio-diagnostics"><strong>Chẩn đoán hệ thống</strong><button onClick={()=>setDiagnostics(false)}>Đóng</button><p>AI native, cloud và đồng bộ chỉ khả dụng nếu host hỗ trợ. Không tự động tải dữ liệu lên mạng.</p><p>Host: {caps?.protocol_version??"—"} · MVT: {caps?.local_tiles?"Có":"Không"}</p><button disabled={!opened||busy||!caps?.transform} onClick={()=>void transform()}>Kiểm tra CRS</button><button disabled={!jobActive} onClick={()=>void cancel()}>Hủy tác vụ</button>{result&&<output>{result}</output>}<button disabled={!opened||busy} onClick={()=>void execute(async()=>{if(opened&&window.confirm("Xuất bản sao SQLite, giữ nguyên nguồn?")){const r=await desktop.exportUnifiedCandidate(opened.handle);if(r)setMessage("Đã xuất "+r.length+" lớp")}})}>Xuất bản sao SQLite</button></section>}
    <footer className="studio-status" role="status"><span>{message||(busy||projectBusy?"Đang xử lý hoặc biên tập…":opened?"Dự án đang mở":"Sẵn sàng · Không cần tài khoản")}</span><span className="studio-spacer"/><span>{unifiedMode?"Kho nâng cao":"GeoPackage"}</span><span>OpenVietGIS Studio</span></footer>
  </div>;
}

function StudioProjectDocument({document,reportActivity}:{document:StudioDocument;reportActivity:(id:string,value:boolean)=>void}){
 const onActivity=useCallback((value:boolean)=>reportActivity(document.id,value),[document.id,reportActivity]);
 return <DesktopProject rootHandle={document.handle} projectId={document.id} mode={document.mode} onActivity={onActivity}/>;
}
