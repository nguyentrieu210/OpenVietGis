import {DesktopAppearance} from "./DesktopAppearance";
import {useCallback,useEffect,useRef,useState} from "react";
import DesktopProject from "./DesktopProject";
import UnifiedWorkbench from "./UnifiedWorkbench";
import {desktop,localPlugins,type ConnectedStatus,type Capabilities,type Project,type Opened} from "./transport";
import "./desktop.css";

export default function DesktopEntry(){
  const [unifiedMode,setUnifiedMode]=useState(false);
  const [dockMode,setDockMode]=useState(()=>{try{return localStorage.getItem("ovg:desktop-dockview")!=="0"}catch{return true}});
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
  const create=useCallback(async()=>{
    const p=await desktop.create();await refresh();await open(p.id);
  },[refresh,open]);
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
  return <div className="ovg-desktop">
    <header><strong>OpenVietGIS Studio</strong><span>Độc lập</span><DesktopAppearance/></header>
    <div className={"ovg-desktop-body"+(opened||unifiedMode?" ovg-desktop-active":"")}>
      <aside aria-label="Dự án"><details open={!opened&&!unifiedMode}><summary>Dự án và công cụ</summary>
        <button disabled={!caps||busy} aria-pressed={unifiedMode} onClick={()=>void execute(async()=>{await close();setUnifiedMode(v=>!v)})}>{unifiedMode?"Quay về GeoPackage":"Kho ACID thống nhất (thử nghiệm)"}</button>
        {!unifiedMode&&<><h2>Dự án cục bộ</h2><label><input type="checkbox" checked={dockMode} disabled={!!opened||busy} onChange={e=>{setDockMode(e.target.checked);try{localStorage.setItem("ovg:desktop-dockview",e.target.checked?"1":"0")}catch{/* optional */}}}/> Workbench Dockview</label>
        <button disabled={!caps||busy} onClick={()=>void execute(create)}>Tạo dự án</button>
        <button disabled={!caps||busy} onClick={()=>void execute(async()=>{const p=await desktop.restoreSnapshot();if(p){await refresh();await open(p.id)}})}>Khôi phục bản sao GPKG</button>
        <button disabled={!caps||busy} onClick={()=>void execute(async()=>{const p=await desktop.restoreProject();if(p){await refresh();await open(p.id)}})}>Khôi phục dự án nhiều lớp</button>
        <button disabled={!opened||busy} onClick={()=>void execute(async()=>{if(opened)await desktop.backupProject(opened.handle)})}>Sao lưu toàn bộ dự án</button>
        <button disabled={!opened||busy} onClick={()=>void execute(async()=>{if(!opened||!window.confirm("Xuất bản SQLite thử nghiệm, giữ nguyên dự án đang dùng. Bản xuất chưa dùng để chỉnh sửa trên Desktop."))return;const r=await desktop.exportUnifiedCandidate(opened.handle);if(r)setMessage("Đã xuất "+r.length+" lớp; "+r.reduce((n,l)=>n+l.live,0)+" đối tượng; "+r.reduce((n,l)=>n+l.tombstones,0)+" tombstone.")})}>Xuất kho thống nhất (thử nghiệm)</button>
        <button disabled={!caps||busy} onClick={()=>void execute(refresh)}>Làm mới</button>
        <ul>{projects.map(p=><li key={p.id}><button title={p.id} disabled={busy} aria-current={opened?.id===p.id} onClick={()=>void execute(()=>open(p.id))}>{p.id.slice(0,8)}</button></li>)}</ul>
        <button disabled={!opened||busy} onClick={()=>void execute(close)}>Đóng dự án</button>
        <h2>AI Copilot · Cloud</h2>
        <p>AI Platform v1. Đăng nhập trong trình duyệt tại <code>https://openvietgis.cloud/</code>. Dự án local không được gửi lên cloud. AI native chưa khả dụng.</p>
        <button disabled title="Cần nghiệm thu cloud identity và native tool bridge">AI Copilot native</button>
        <h2>Khả năng</h2>
        <p>Cloud và đồng bộ chưa kích hoạt. Local MVT/raster ở chế độ thử nghiệm.</p>
        <button disabled={!opened||busy||!caps?.transform} onClick={()=>void transform()}>Thử chuyển CRS 4326 → 3857</button>
        <button disabled={!jobActive} onClick={()=>void cancel()}>Hủy tác vụ</button>
        {result&&<output>{result}</output>}</>}
      <details><summary>Kết nối / Hybrid</summary>
        <p>{connection?.cloud&&connection.managed?"Đã bật kết nối":"Chưa cho phép đăng nhập native hoặc đồng bộ dữ liệu được bảo vệ."}</p>
        {connection?.managed_candidate&&<><p>Adapter SQLCipher, PKCE và điều phối đồng bộ đã có mã nguồn riêng.</p><p>Còn thiếu transport xác thực, kho khóa OS, API cấp phiên và nghiệm thu hai thiết bị.</p></>}
        <p>Không tự chuyển dữ liệu được bảo vệ sang kho standalone. Không yêu cầu token hoặc mật khẩu tại đây.</p></details>
      </details></aside>
      <main>{unifiedMode?<UnifiedWorkbench docked={dockMode}/>:opened&&caps?.local_edit&&caps.viewport?<DesktopProject key={opened.handle} rootHandle={opened.handle} projectId={opened.id} docked={dockMode}/>:<p>Chọn hoặc tạo dự án để mở bản đồ cục bộ.</p>}</main>
    </div>
    <footer role="status">{message|| (busy?"Đang xử lý…":opened? "Đang mở "+opened.id:"Chọn hoặc tạo dự án, không cần tài khoản.")}</footer>
  </div>;
}
