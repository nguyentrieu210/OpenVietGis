import {DesktopAppearance} from "./DesktopAppearance";
import {useCallback,useEffect,useRef,useState} from "react";
import DesktopProject from "./DesktopProject";
import UnifiedWorkbench from "./UnifiedWorkbench";
import {desktop,localPlugins,type ConnectedStatus,type Capabilities,type Project,type Opened} from "./transport";
import "./desktop.css";
import "./studio.css";
import {StudioHome,StudioCommands,type StudioMode,type Command,readRecent,saveRecent} from "./StudioShell";

export default function DesktopEntry(){
  const [unifiedMode,setUnifiedMode]=useState(false);
  const [mode,setMode]=useState<StudioMode>("gis");
  const [recent,setRecent]=useState(readRecent);
  const [diagnostics,setDiagnostics]=useState(false);
  const [palette,setPalette]=useState(false);
  const [caps,setCaps]=useState<Capabilities>();
  const [connection,setConnection]=useState<ConnectedStatus>();
  const [projects,setProjects]=useState<Project[]>([]);
  const [opened,setOpened]=useState<Opened>();
  const [busy,setBusy]=useState(false);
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
    await desktop.close(w.handle);active.current=undefined;setOpened(undefined);setResult("");
  },[]);
  const open=useCallback(async(id:string)=>{
    if(active.current?.id===id)return;
    await close();const w=await desktop.open(id);
    active.current=w;setOpened(w);
  },[close]);
  const remember=useCallback((id:string,name?:string)=>setRecent(old=>{const next={...old,[id]:{name:name||old[id]?.name||"Dự án "+id.slice(0,8),lastOpened:Date.now()}};saveRecent(next);return next}),[]);
  const create=useCallback(async(name?:string)=>{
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
  const createProject=(name:string,workspace:StudioMode)=>{setMode(workspace);void execute(()=>create(name))};
  const restore=()=>void execute(async()=>{const p=await desktop.restoreProject();if(p){remember(p.id);await refresh();await open(p.id)}});
  const changeStorage=()=>{if(window.confirm("Chuyển không gian lưu trữ? Dự án hiện tại sẽ đóng. Không tự động chuyển đổi dữ liệu."))void execute(async()=>{await close();setUnifiedMode(v=>!v)})};
  const commands:Command[]=[
    {group:"Tệp",name:"Dự án mới",disabled:!ready||unifiedMode,run:()=>{const name=window.prompt("Tên dự án","Dự án mới");if(name?.trim())createProject(name.trim().slice(0,128),mode)}},
    {group:"Tệp",name:"Khôi phục dự án",disabled:!ready||unifiedMode,run:restore},
    {group:"Tệp",name:"Khôi phục GeoPackage",disabled:!ready||unifiedMode,run:()=>void execute(async()=>{const p=await desktop.restoreSnapshot();if(p){remember(p.id);await refresh();await open(p.id)}})},
    {group:"Tệp",name:"Sao lưu dự án",disabled:!ready||!opened||unifiedMode,run:()=>void execute(async()=>{if(opened)await desktop.backupProject(opened.handle)})},
    {group:"Tệp",name:"Đóng dự án",disabled:!ready||!opened||unifiedMode,run:()=>void execute(close)},
    {group:"Không gian làm việc",name:"GIS",disabled:unifiedMode,run:()=>setMode("gis")},
    {group:"Không gian làm việc",name:"Xử lý ảnh Flycam",disabled:unifiedMode,run:()=>setMode("photo")},
    {group:"Không gian làm việc",name:"Kho dữ liệu nâng cao",disabled:!ready,run:changeStorage},
    {group:"Trợ giúp",name:"Chẩn đoán hệ thống",run:()=>setDiagnostics(v=>!v)},
  ];
  useEffect(()=>{document.title="OpenVietGIS Studio";const key=(e:KeyboardEvent)=>{if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==="k"){e.preventDefault();setPalette(v=>!v)}if(e.key==="Escape")setPalette(false)};window.addEventListener("keydown",key);return()=>window.removeEventListener("keydown",key)},[]);
  return <div className="ovg-desktop ovg-studio">
    <header className="studio-title"><img src={import.meta.env.BASE_URL+"brand/ovg-icon-192.png"} alt="OpenVietGIS" width={32} height={32}/><strong>OpenVietGIS Studio</strong><span>{opened?recent[opened.id]?.name||"Dự án "+opened.id.slice(0,8):"Không gian làm việc"}</span><button className="studio-search" onClick={()=>setPalette(true)}>Tìm lệnh <kbd>Ctrl K</kbd></button><DesktopAppearance/></header>
    <StudioCommands commands={commands} palette={palette} onClose={()=>setPalette(false)}/>
    <nav className="studio-workspaces" aria-label="Không gian làm việc"><button aria-pressed={!unifiedMode&&mode==="gis"} disabled={unifiedMode} onClick={()=>setMode("gis")}>GIS</button><button aria-pressed={!unifiedMode&&mode==="photo"} disabled={unifiedMode} onClick={()=>setMode("photo")}>Xử lý ảnh Flycam</button><button aria-pressed={unifiedMode} disabled={!ready} onClick={changeStorage}>CAD · 3D · Kho nâng cao</button><span className="studio-spacer"/><span>{connection?.cloud&&connection.managed?"Kết nối khả dụng":"Cục bộ · Offline"}</span></nav>
    <main className="studio-main">{unifiedMode?<UnifiedWorkbench/>:opened&&caps?.local_edit&&caps.viewport?<DesktopProject key={opened.handle} rootHandle={opened.handle} projectId={opened.id} mode={mode}/>:opened?<p role="alert">Host chưa cung cấp bản đồ cục bộ.</p>:<StudioHome projects={projects} recent={recent} mode={mode} ready={ready} onCreate={createProject} onOpen={id=>void execute(async()=>{await open(id);remember(id)})} onRestore={restore} onRefresh={()=>void execute(refresh)}/>}</main>
    {diagnostics&&<section className="studio-diagnostics"><strong>Chẩn đoán hệ thống</strong><button onClick={()=>setDiagnostics(false)}>Đóng</button><p>AI native, cloud và đồng bộ chỉ khả dụng nếu host hỗ trợ. Không tự động tải dữ liệu lên mạng.</p><p>Host: {caps?.protocol_version??"—"} · MVT: {caps?.local_tiles?"Có":"Không"}</p><button disabled={!opened||busy||!caps?.transform} onClick={()=>void transform()}>Kiểm tra CRS</button><button disabled={!jobActive} onClick={()=>void cancel()}>Hủy tác vụ</button>{result&&<output>{result}</output>}<button disabled={!opened||busy} onClick={()=>void execute(async()=>{if(opened&&window.confirm("Xuất bản sao SQLite, giữ nguyên nguồn?")){const r=await desktop.exportUnifiedCandidate(opened.handle);if(r)setMessage("Đã xuất "+r.length+" lớp")}})}>Xuất bản sao SQLite</button></section>}
    <footer className="studio-status" role="status"><span>{message||(busy?"Đang xử lý…":opened?"Dự án đang mở":"Sẵn sàng · Không cần tài khoản")}</span><span className="studio-spacer"/><span>{unifiedMode?"Kho nâng cao":"GeoPackage"}</span><span>OpenVietGIS Studio</span></footer>
  </div>;
}
