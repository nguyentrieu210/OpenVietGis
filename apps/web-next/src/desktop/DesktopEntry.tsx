import {DesktopAppearance} from "./DesktopAppearance";
import {useCallback,useEffect,useRef,useState} from "react";
import DesktopProject from "./DesktopProject";
import UnifiedWorkbench,{type AdvancedMode} from "./UnifiedWorkbench";
import {desktop,localPlugins,type ConnectedStatus,type Capabilities,type Project,type Opened,type WorkspaceDisplay} from "./transport";
import "./desktop.css";
import "./studio.css";
import {StudioHome,StudioCommands,type StudioMode,type Command,readRecent,saveRecent} from "./StudioShell";

export default function DesktopEntry(){
  const [unifiedMode,setUnifiedMode]=useState(false);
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
  const [opened,setOpened]=useState<Opened>();
  const [busy,setBusy]=useState(false);
  const [projectBusy,setProjectBusy]=useState(false);
  const projectBusyRef=useRef(false);
  const reportActivity=useCallback((v:boolean)=>{projectBusyRef.current=v;setProjectBusy(v)},[]);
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
  const close=useCallback(async()=>{
    const w=active.current;if(!w)return;
    if(projectBusyRef.current)throw Error("Hãy hoàn tất hoặc hủy tác vụ đang chạy trước khi đóng dự án.");
    await desktop.close(w.handle);active.current=undefined;setOpened(undefined);setResult("");
  },[]);
  const open=useCallback(async(id:string)=>{
    if(active.current?.id===id)return;
    await close();const w=await desktop.open(id);
    active.current=w;setOpened(w);
  },[close]);
  const remember=useCallback((id:string,name?:string)=>setRecent(old=>{const next={...old,[id]:{name:name||old[id]?.name||"Dự án "+id.slice(0,8),lastOpened:Date.now()}};saveRecent(next);return next}),[]);
  const create=useCallback(async(name?:string)=>{
    if(projectBusyRef.current)throw Error("Dự án đang có tác vụ hoặc bản nháp chưa hoàn tất.");
    const p=await desktop.create();remember(p.id,name);await refresh();await open(p.id);
  },[refresh,open,remember]);
  useEffect(()=>{
    mounted.current=true;
    void execute(async()=>{const c=await desktop.capabilities();if(c.protocol_version!==1||!c.standalone)throw new Error("INCOMPATIBLE_HOST");setCaps(c);await refresh();setConnection(await localPlugins.status())});
    let unlisten:(()=>void)|undefined;let disposed=false;
    void desktop.menu(id=>{if(id==="new")void execute(create);if(id==="close-workspace")void execute(close)})
      .then(fn=>{if(disposed)fn();else unlisten=fn}).catch(e=>setMessage(String(e)));
    return()=>{disposed=true;mounted.current=false;unlisten?.();const w=active.current;if(w)void desktop.close(w.handle).catch(()=>{})};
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
  const createProject=(name:string,workspace:StudioMode)=>{setMode(workspace);void execute(()=>create(name))};
  const restore=()=>void execute(async()=>{const p=await desktop.restoreProject();if(p){remember(p.id);await refresh();await open(p.id)}});
  const switchAdvanced=(next:AdvancedMode)=>{
    if(unifiedMode){setAdvancedMode(next);return}
    if(!opened||window.confirm("Mở kho SQLite riêng cho CAD/3D/phân tích? Dự án GeoPackage hiện tại sẽ đóng. Dữ liệu không tự động chuyển đổi."))void execute(async()=>{await close();setAdvancedMode(next);setUnifiedMode(true)});
  };
  const returnLocal=(next:StudioMode)=>{if(!unifiedMode){setMode(next);return}if(window.confirm("Đóng không gian SQLite và trở về GeoPackage? Hãy lưu các chỉnh sửa trước khi rời.")){setUnifiedMode(false);setMode(next)}};
  const advancedTabs:readonly {id:AdvancedMode;label:string}[]=[{id:"cad",label:"CAD"},{id:"scene",label:"3D"},{id:"analysis",label:"Phân tích"},{id:"layout",label:"In & xuất bản"}];
  const commands:Command[]=[
    {group:"Tệp",name:"Dự án mới",disabled:!projectReady||unifiedMode,run:()=>{const name=window.prompt("Tên dự án","Dự án mới");if(name?.trim())createProject(name.trim().slice(0,128),mode)}},
    {group:"Tệp",name:"Khôi phục dự án",disabled:!projectReady||unifiedMode,run:restore},
    {group:"Tệp",name:"Khôi phục GeoPackage",disabled:!projectReady||unifiedMode,run:()=>void execute(async()=>{const p=await desktop.restoreSnapshot();if(p){remember(p.id);await refresh();await open(p.id)}})},
    {group:"Tệp",name:"Sao lưu dự án",disabled:!projectReady||!opened||unifiedMode,run:()=>void execute(async()=>{if(opened)await desktop.backupProject(opened.handle)})},
    {group:"Tệp",name:"Đóng dự án",disabled:!projectReady||!opened||unifiedMode,run:()=>void execute(close)},
    {group:"Không gian làm việc",name:"GIS",disabled:!ready,run:()=>returnLocal("gis")},
    {group:"Không gian làm việc",name:"Xử lý ảnh Flycam",disabled:!ready,run:()=>returnLocal("photo")},
    ...advancedTabs.map(t=>({group:"Không gian làm việc",name:t.label,disabled:!projectReady,run:()=>switchAdvanced(t.id)})),
    {group:"Cửa sổ",name:"Di chuyển sang màn hình khác",disabled:!ready,run:()=>void execute(async()=>{setDisplays(await desktop.displays());setDisplayPicker(true)})},
    {group:"Trợ giúp",name:"Chẩn đoán hệ thống",run:()=>setDiagnostics(v=>!v)},
  ];
  useEffect(()=>{document.title="OpenVietGIS Studio";const key=(e:KeyboardEvent)=>{if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==="k"){e.preventDefault();setPalette(v=>!v)}if(e.key==="Escape")setPalette(false)};window.addEventListener("keydown",key);return()=>window.removeEventListener("keydown",key)},[]);
  return <div className="ovg-desktop ovg-studio">
    <header className="studio-title"><img src={import.meta.env.BASE_URL+"brand/ovg-icon-192.png"} alt="OpenVietGIS" width={32} height={32}/><strong>OpenVietGIS Studio</strong><span>{opened?recent[opened.id]?.name||"Dự án "+opened.id.slice(0,8):"Không gian làm việc"}</span><button className="studio-search" onClick={()=>setPalette(true)}>Tìm lệnh <kbd>Ctrl K</kbd></button><DesktopAppearance/></header>
    <StudioCommands commands={commands} palette={palette} onClose={()=>setPalette(false)}/>
    <nav className="studio-workspaces" aria-label="Không gian làm việc"><button aria-pressed={!unifiedMode&&mode==="gis"} disabled={!ready} onClick={()=>returnLocal("gis")}>GIS</button>{advancedTabs.map(t=><button key={t.id} aria-pressed={unifiedMode&&advancedMode===t.id} disabled={!projectReady} onClick={()=>switchAdvanced(t.id)}>{t.label}</button>)}<button aria-pressed={!unifiedMode&&mode==="photo"} disabled={!ready} onClick={()=>returnLocal("photo")}>Xử lý ảnh Flycam</button><span className="studio-spacer"/><span>{connection?.cloud&&connection.managed?"Kết nối khả dụng":"Cục bộ · Offline"}</span></nav>
    {displayPicker&&<section className="studio-display-picker" aria-label="Chọn màn hình"><strong>Di chuyển cửa sổ Studio</strong>{displays.map(d=><button key={JSON.stringify(d.key)} disabled={busy||d.current} onClick={()=>void execute(async()=>{await desktop.moveDisplay(d.key);setDisplays(await desktop.displays());setDisplayPicker(false)})}>{d.name} · {d.key.width} × {d.key.height}{d.current?" (hiện tại)":""}</button>)}<button onClick={()=>setDisplayPicker(false)}>Đóng</button><small>Di chuyển cửa sổ hiện tại; chưa hỗ trợ cửa sổ tài liệu độc lập.</small></section>}
    <main className="studio-main">{unifiedMode?<UnifiedWorkbench mode={advancedMode}/>:opened&&caps?.local_edit&&caps.viewport?<DesktopProject key={opened.handle} rootHandle={opened.handle} projectId={opened.id} mode={mode} onActivity={reportActivity}/>:opened?<p role="alert">Host chưa cung cấp bản đồ cục bộ.</p>:<StudioHome projects={projects} recent={recent} mode={mode} ready={ready} onCreate={createProject} onOpen={id=>void execute(async()=>{await open(id);remember(id)})} onRestore={restore} onRefresh={()=>void execute(refresh)}/>}</main>
    {diagnostics&&<section className="studio-diagnostics"><strong>Chẩn đoán hệ thống</strong><button onClick={()=>setDiagnostics(false)}>Đóng</button><p>AI native, cloud và đồng bộ chỉ khả dụng nếu host hỗ trợ. Không tự động tải dữ liệu lên mạng.</p><p>Host: {caps?.protocol_version??"—"} · MVT: {caps?.local_tiles?"Có":"Không"}</p><button disabled={!opened||busy||!caps?.transform} onClick={()=>void transform()}>Kiểm tra CRS</button><button disabled={!jobActive} onClick={()=>void cancel()}>Hủy tác vụ</button>{result&&<output>{result}</output>}<button disabled={!opened||busy} onClick={()=>void execute(async()=>{if(opened&&window.confirm("Xuất bản sao SQLite, giữ nguyên nguồn?")){const r=await desktop.exportUnifiedCandidate(opened.handle);if(r)setMessage("Đã xuất "+r.length+" lớp")}})}>Xuất bản sao SQLite</button></section>}
    <footer className="studio-status" role="status"><span>{message||(busy||projectBusy?"Đang xử lý hoặc biên tập…":opened?"Dự án đang mở":"Sẵn sàng · Không cần tài khoản")}</span><span className="studio-spacer"/><span>{unifiedMode?"Kho nâng cao":"GeoPackage"}</span><span>OpenVietGIS Studio</span></footer>
  </div>;
}
