import {WorkbenchStatusRegion} from "@openvietgis/ui-react/statusbar";
import {ProjectStorageMode,ProjectSwitcherButton,ProjectWorkbenchFrame} from "../ProjectWorkbenchFrame";
import {AdaptiveRail,WorkbenchSearchButton} from "../AdaptiveRail";
import {visibleModal} from "@openvietgis/ui-react";
import {shortcutTargetsSurface} from "@openvietgis/ui-react/workbench/surfaces";
import {IconSettings} from "@openvietgis/ui-react/arco-icons";
import type {WorkArea,RailEntry} from "../adaptive-workbench";
import {CoreCommandBar,CoreRibbon,type CoreCommand} from "../CoreCommandBar";
import {aliasBySemanticId} from "../workbench-command-aliases";
import {ProjectOpenDialog} from "../ProjectOpenDialog";
import {uiConfirm,uiPrompt} from "../ui-dialog";
import {DesktopAppearance} from "./DesktopAppearance";
import LocalPluginPanel from "./LocalPluginPanel";
import {Modal} from "../studio-ui";
import ManagedCandidateWorkbench from "./ManagedCandidateWorkbench";
import {configureMapSurface} from "../map-surface";
import {useCallback,useEffect,useRef,useState} from "react";
import DesktopProject from "./DesktopProject";
import UnifiedWorkbench,{type AdvancedMode} from "./UnifiedWorkbench";
import {desktop,localPlugins,type ConnectedStatus,type Capabilities,type Project,type Opened,type WorkspaceDisplay,type DetachedPayload} from "../platform/desktop";
// The shared toolbar, layer rows and attribute grid take their layout from the same
// stylesheet as Web; without it the Desktop toolbar stacked each group on its own row.
import "@openvietgis/ui-react/workbench/styles/qgis-workspace.css";
import "./desktop.css";
import "./studio.css";
import {StudioHome,STUDIO_COMMAND_EVENT,type StudioMode,type Command,type StudioDocumentActivity,type StudioDocumentLifecycle,type StudioMapStatus,readRecent,saveRecent} from "./StudioShell";
import {CommandRegistry,commandSpec,type CatalogCommandId,type CommandContext} from "@openvietgis/ui-react/commands";

configureMapSurface();
const MAX_DOCUMENTS=3; // Host also enforces its shared eight-handle budget.
const workspaceCommands = {
  gis:"workspace.gis", cad:"workspace.cad", "3d":"workspace.3d",
  flycam:"workspace.photo", plugin:"workspace.plugins",
} as const;
const advancedAreas:Record<AdvancedMode,WorkArea> = {
  cad:"cad", scene:"3d", analysis:"gis", plugins:"gis", layout:"gis",
};
type StudioDocument=Opened & {mode:StudioMode};
export default function DesktopEntry(){
  const [unifiedMode,setUnifiedMode]=useState(false);
  const [pluginOpen,setPluginOpen]=useState(false);
  const [advancedBusy,setAdvancedBusy]=useState(false);
  const [advancedProject,setAdvancedProject]=useState<string>();
  const [advancedMode,setAdvancedMode]=useState<AdvancedMode>("cad");
  const [mode,setMode]=useState<StudioMode>("gis");
  const [recent,setRecent]=useState(readRecent);
  const [diagnostics,setDiagnostics]=useState(false);
  const [displays,setDisplays]=useState<WorkspaceDisplay[]>([]);
  const [displayPicker,setDisplayPicker]=useState(false);
  const detached=useRef(new Set<string>());const [detachedCount,setDetachedCount]=useState(0);
  const [caps,setCaps]=useState<Capabilities>();
  const [connection,setConnection]=useState<ConnectedStatus>();
  const [projects,setProjects]=useState<Project[]>([]);
  const [documents,setDocuments]=useState<StudioDocument[]>([]);
  const documentsRef=useRef<StudioDocument[]>([]);
  const [activeId,setActiveId]=useState<string>();
  const opened=documents.find(d=>d.id===activeId);
  const [pickingProject,setPickingProject]=useState(false);
  const [home,setHome]=useState(true);
  const [busy,setBusy]=useState(false);
  const [activity,setActivity]=useState<Record<string,StudioDocumentActivity>>({});
  const activityRef=useRef<Record<string,StudioDocumentActivity>>({});
  const lifecycles=useRef(new Map<string,StudioDocumentLifecycle>());
  const [mapStatus,setMapStatus]=useState<Record<string,StudioMapStatus>>({});
  const reportActivity=useCallback((id:string,value:StudioDocumentActivity)=>{
    activityRef.current={...activityRef.current,[id]:value};
    setActivity(old=>old[id]?.busy===value.busy&&old[id]?.dirty===value.dirty?old:{...old,[id]:value});
  },[]);
  const reportLifecycle=useCallback((id:string,api:StudioDocumentLifecycle|null)=>{if(api)lifecycles.current.set(id,api);else lifecycles.current.delete(id)},[]);
  const projectBusy=!!(activeId&&activity[activeId]?.busy);
  const [pending,setPending]=useState<{sourceId:string;label:string;proceed:()=>void}|null>(null);
  const [pendingBusy,setPendingBusy]=useState(false);const pendingDialog=useRef<HTMLDialogElement>(null);
  useEffect(()=>{const d=pendingDialog.current;if(!d)return;if(pending&&!d.open)d.showModal();else if(!pending&&d.open)d.close()},[pending]);
  const [message,setMessage]=useState("");
  const [result,setResult]=useState("");
  const [jobActive,setJobActive]=useState(false);
  const active=useRef<Opened|undefined>(undefined);
  const running=useRef(false);
  const nativeCommandRef=useRef<(id:string)=>void>(()=>{});
  const mounted=useRef(true);
  const job=useRef<{handle:string;id:string}|undefined>(undefined);
  const refresh=useCallback(async()=>setProjects(await desktop.list()),[]);
  const execute=useCallback(async (f:()=>Promise<void>)=>{
    if(running.current)return;
    running.current=true;setBusy(true);setMessage("");
    try{await f()}catch(e){if(mounted.current)setMessage(String(e))}
    finally{running.current=false;if(mounted.current)setBusy(false)}
  },[]);
  const selectDocumentNow=useCallback((id:string)=>{
    const d=documentsRef.current.find(v=>v.id===id);if(!d)return;
    active.current=d;setActiveId(id);setMode(d.mode);setHome(false);setResult("");
  },[]);
  const requestTransition=useCallback((sourceId:string|undefined,label:string,proceed:()=>void)=>{if(!sourceId){proceed();return}const state=activityRef.current[sourceId];if(state?.busy){setMessage("Tác vụ đang chạy; hãy hoàn tất hoặc hủy tác vụ trước khi rời tài liệu.");return}if(state?.dirty){setPending({sourceId,label,proceed});return}proceed()},[]);
  const selectDocument=useCallback((id:string)=>{if(id===active.current?.id){selectDocumentNow(id);return}requestTransition(active.current?.id,"chuyển tài liệu",()=>selectDocumentNow(id))},[requestTransition,selectDocumentNow]);
  const forceCloseDocument=useCallback(async(id:string)=>{
    const w=documentsRef.current.find(d=>d.id===id);if(!w)return;await desktop.close(w.handle);
    const next=documentsRef.current.filter(d=>d.id!==id);documentsRef.current=next;setDocuments(next);lifecycles.current.delete(id);setMapStatus(old=>Object.fromEntries(Object.entries(old).filter(([key])=>key!==id)));delete activityRef.current[id];setActivity(old=>Object.fromEntries(Object.entries(old).filter(([key])=>key!==id)));
    if(active.current?.id===id){const other=next.at(-1);if(other)selectDocumentNow(other.id);else{active.current=undefined;setActiveId(undefined);setHome(true);setResult("")}}
  },[selectDocumentNow]);
  const requestCloseDocument=useCallback((id:string)=>requestTransition(id,"đóng tài liệu",()=>void execute(()=>forceCloseDocument(id))),[requestTransition,execute,forceCloseDocument]);
  const close=useCallback(()=>{const id=active.current?.id;if(id)requestCloseDocument(id)},[requestCloseDocument]);
  const resolvePending=useCallback(async(save:boolean)=>{const req=pending;if(!req||pendingBusy)return;setPendingBusy(true);try{const api=lifecycles.current.get(req.sourceId);if(save){if(!api||!await api.save()){setMessage("Không thể lưu toàn bộ bản nháp. Tài liệu vẫn được giữ nguyên.");return}}else if(!api||await api.discard()===false){setMessage("Không thể bỏ bản nháp. Tài liệu vẫn được giữ nguyên.");return}setPending(null);req.proceed()}finally{setPendingBusy(false)}},[pending,pendingBusy]);
  const open=useCallback(async(id:string,requestedMode:StudioMode="gis")=>{
    if(documentsRef.current.some(d=>d.id===id)){selectDocument(id);return}
    if(documentsRef.current.length>=MAX_DOCUMENTS)throw Error("Tối đa ba dự án mở đồng thời. Hãy đóng một dự án.");
    let w:Opened;try{w=await desktop.open(id)}catch(e){if(String(e).includes("RESOURCE_LIMIT"))throw Error("Đã đạt giới hạn phiên native (8 handle dùng chung cho dự án và lớp). Đóng bớt lớp hoặc dự án.");throw e}
    if(!mounted.current){await desktop.close(w.handle);return}
    const next=[...documentsRef.current,{...w,mode:requestedMode}];documentsRef.current=next;setDocuments(next);selectDocumentNow(id);
  },[selectDocument,selectDocumentNow]);
  const remember=useCallback((id:string,name?:string)=>setRecent(old=>{const next={...old,[id]:{name:name||old[id]?.name||"Dự án "+id.slice(0,8),lastOpened:Date.now()}};saveRecent(next);return next}),[]);
  const create=useCallback(async(name?:string,requestedMode:StudioMode="gis")=>{
    if(documentsRef.current.length>=MAX_DOCUMENTS)throw Error("Đã đạt giới hạn dự án mở.");
    const p=await desktop.create();remember(p.id,name);await refresh();await open(p.id,requestedMode);
  },[refresh,open,remember]);
  useEffect(()=>{
    mounted.current=true;
    void execute(async()=>{const c=await desktop.capabilities();if(c.protocol_version!==1||!c.standalone)throw new Error("INCOMPATIBLE_HOST");setCaps(c);await refresh();setConnection(await localPlugins.status())});
    let unlisten:(()=>void)|undefined;let disposed=false;
    void desktop.menu(id=>nativeCommandRef.current(id))
      .then(fn=>{if(disposed)fn();else unlisten=fn}).catch(e=>setMessage(String(e)));
    return()=>{disposed=true;mounted.current=false;unlisten?.();void desktop.closeDetached().catch(()=>{});detached.current.clear();for(const w of documentsRef.current)void desktop.close(w.handle).catch(()=>{})};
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
  const safeDetached=(value:string,max:number)=>value.replace(/[\u0000-\u001f\u007f]/g," ").trim().slice(0,max)||"—";
  const detachedPayload:DetachedPayload={title:"Tổng quan · OpenVietGIS Studio",project:safeDetached(opened?(recent[opened.id]?.name??"Dự án "+opened.id.slice(0,8)):"Chưa mở dự án",160),mode:safeDetached(unifiedMode?advancedMode.toUpperCase():mode==="photo"?"Flycam":"GIS",64),status:safeDetached(busy||projectBusy?"Đang xử lý hoặc biên tập…":opened&&!home?"Sẵn sàng":"Trang dự án",240)};
  const detachOverview=()=>void execute(async()=>{const label=await desktop.openDetached(detachedPayload);if(!mounted.current){await desktop.closeDetached();return}detached.current.add(label);setDetachedCount(detached.current.size);setMessage("Đã tách cửa sổ tổng quan chỉ đọc")});
  const closeDetached=()=>void execute(async()=>{await desktop.closeDetached();detached.current.clear();setDetachedCount(0);setMessage("Đã đóng các cửa sổ phụ")});
  const detachedState=useRef(detachedPayload);detachedState.current=detachedPayload;
  useEffect(()=>{if(!caps?.native_window||!detachedCount)return;let disposed=false;let timer:ReturnType<typeof setTimeout>|undefined;
    const sync=async()=>{for(const label of [...detached.current]){if(disposed)return;try{const ok=await desktop.updateDetached(label,detachedState.current);if(!disposed&&!ok&&detached.current.delete(label))setDetachedCount(detached.current.size)}catch(_){/* transient errors do not discard a registered window */}}if(!disposed)timer=setTimeout(sync,1000)};
    void sync();return()=>{disposed=true;if(timer!==undefined)clearTimeout(timer)};
  },[caps?.native_window,detachedCount]);
  const createProject=(name:string,workspace:StudioMode)=>{void execute(()=>create(name,workspace))};
  const restore=()=>void execute(async()=>{const p=await desktop.restoreProject();if(p){remember(p.id);await refresh();await open(p.id)}});
  const switchAdvanced=(next:AdvancedMode)=>{
    if(unifiedMode){setAdvancedMode(next);return}
    if((next==="layout"||next==="analysis")&&!home&&mode==="gis"&&opened){
      dispatchStudio(next==="layout"?"workspace.layout":"workspace.processing");return;
    }
    const proceed=async()=>{if(!documents.length||await uiConfirm("Mở không gian SQLite cho CAD, 3D, phân tích và plugin? Các dự án GeoPackage vẫn mở trong phiên. Dữ liệu không tự động chuyển đổi.")){setAdvancedMode(next);setUnifiedMode(true)}};
    requestTransition(active.current?.id,"chuyển không gian làm việc",proceed)
  };
  const mayLeaveAdvanced=()=>!unifiedMode||(!advancedBusy&&window.confirm("Đóng không gian SQLite và trở về GeoPackage? Hãy lưu các chỉnh sửa trước khi rời."));
  const returnLocal=(next:StudioMode)=>{
    if(!mayLeaveAdvanced())return;
    const id=active.current?.id;
    requestTransition(!unifiedMode&&mode!==next?id:undefined,"chuyển phân hệ",()=>{
      setUnifiedMode(false);setMode(next);
      if(id){
        const docs=documentsRef.current.map(d=>d.id===id?{...d,mode:next}:d);
        documentsRef.current=docs;setDocuments(docs);setHome(false);
      }
    });
  };
  const saveActive=()=>{const id=active.current?.id,api=id?lifecycles.current.get(id):undefined;if(!id||!api)return;void execute(async()=>{if(!await api.save())throw Error("Không thể lưu toàn bộ bản nháp của dự án")})};
  const requestHome=()=>{
    if(!mayLeaveAdvanced())return;
    requestTransition(unifiedMode?undefined:active.current?.id,"mở trang dự án",()=>{setUnifiedMode(false);setHome(true)});
  };
  const dispatchStudio=(id:string)=>{if(!home&&!unifiedMode&&opened)window.dispatchEvent(new CustomEvent(STUDIO_COMMAND_EVENT,{detail:{id,projectId:opened.id}}))};
  const command=(id:CatalogCommandId,enabled:boolean,run:()=>void):Command=>{const spec=commandSpec(id);return {id,group:spec.group.vi,labels:spec.labels,icon:spec.icon||undefined,shortcut:spec.shortcut??undefined,capability:spec.capability??undefined,permission:spec.permission??undefined,platforms:spec.platforms,documentTypes:spec.documentTypes,enabled:()=>enabled,run}};
  const commands:Command[]=[
    command("project.new",ready&&!unifiedMode&&documents.length<MAX_DOCUMENTS,async()=>{const name=await uiPrompt("Tên dự án","Dự án mới");if(name?.trim())requestTransition(active.current?.id,"tạo dự án mới",()=>createProject(name.trim().slice(0,128),mode))}),
    command("project.open",ready&&!(unifiedMode&&advancedBusy),()=>setPickingProject(true)),
    command("project.save",projectReady&&!!opened&&!unifiedMode,saveActive),
    command("project.restore",projectReady&&!unifiedMode,()=>requestTransition(active.current?.id,"khôi phục dự án",restore)),
    command("project.restore_gpkg",projectReady&&!unifiedMode,()=>requestTransition(active.current?.id,"khôi phục GeoPackage",()=>void execute(async()=>{const p=await desktop.restoreSnapshot();if(p){remember(p.id);await refresh();await open(p.id)}}))),
    command("project.backup",projectReady&&!!opened&&!unifiedMode,()=>void execute(async()=>{if(opened)await desktop.backupProject(opened.handle)})),
    command("project.close",projectReady&&!!opened&&!unifiedMode&&!home,close),
    command("edit.undo",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("edit.undo")),
    command("edit.redo",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("edit.redo")),
    command("view.layers",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("view.layers")),
    command("view.attributes",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("view.attributes")),
    command("layer.manage",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("view.layers")),
    command("layer.import_geojson",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("layer.import_geojson")),
    command("layer.export_geojson",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("layer.export_geojson")),
    command("workspace.gis",ready,()=>returnLocal("gis")),
    command("workspace.cad",projectReady,()=>switchAdvanced("cad")),
    command("workspace.3d",projectReady,()=>switchAdvanced("scene")),
    command("workspace.photo",ready,()=>returnLocal("photo")),
    command("view.photo",projectReady&&!!opened&&!unifiedMode&&!home,()=>dispatchStudio("view.photo")),
    command("workspace.processing",projectReady,()=>switchAdvanced("analysis")),
    command("workspace.plugins",projectReady,()=>setPluginOpen(true)),
    command("workspace.layout",projectReady,()=>switchAdvanced("layout")),
    command("window.move_display",ready,()=>void execute(async()=>{setDisplays(await desktop.displays());setDisplayPicker(true)})),
    command("window.detach_overview",ready&&!!caps?.native_window,detachOverview),
    command("window.close_detached",ready&&!!caps?.native_window&&detachedCount>0,closeDetached),
    command("help.diagnostics",true,()=>setDiagnostics(v=>!v)),
    command("command.palette",true,()=>window.dispatchEvent(new Event("ovg:open-command-palette"))),
  ];
  const commandContext=():CommandContext=>({scope:opened?.id??"desktop-home",locale:"vi",platform:"desktop",documentType:unifiedMode?advancedMode:mode,capabilities:new Set(Object.entries(caps??{}).filter(([,v])=>v===true).map(([k])=>k))});
  const registryRef=useRef<CommandRegistry|null>(null);
  if(!registryRef.current)registryRef.current=new CommandRegistry();
  const registry=registryRef.current;registry.replaceAll(commands);
  const reportDenied=(err:unknown)=>setMessage(err instanceof Error?err.message:String(err));
  nativeCommandRef.current=(id:string)=>{void registry.execute(id,commandContext).catch(reportDenied)};
  const ribbonCommands:CoreCommand[]=commands.map(c=>{
    const reason=registry.reason(c.id,commandContext());
    return {
      alias:aliasBySemanticId.get(c.id as CatalogCommandId)??c.id.toUpperCase(),semanticId:c.id,label:c.labels.vi,
      group:c.group,ribbonGroup:c.group==="Tệp"?"Dự án":c.group,
      hint:c.shortcut?.toUpperCase(),disabled:!!reason,
      disabledReason:reason==="forbidden"?"Thiếu quyền hoặc khả năng cần thiết.":reason==="unsupported-document"?"Không áp dụng cho tài liệu hiện tại.":"Không khả dụng trong trạng thái hiện tại.",
      run:async args=>{
        if(args.trim())throw Error("Lệnh này không nhận tham số.");
        await registry.execute(c.id,commandContext);
      }
    };
  });
  useEffect(()=>{
    const key=(event:KeyboardEvent)=>{
      if(visibleModal()||shortcutTargetsSurface(event.target)&&!event.ctrlKey&&!event.metaKey||document.querySelector(".core-ribbon-menu-fixed"))return;
      void registry.keyboard(event,commandContext).catch(reportDenied);
    };
    window.addEventListener("keydown",key);
    return ()=>window.removeEventListener("keydown",key);
  },[registry,commandContext]);
  useEffect(()=>{document.title=opened&&!home&&!unifiedMode?(recent[opened.id]?.name??"Dự án")+" — OpenVietGIS Studio":"OpenVietGIS Studio"},[opened,home,unifiedMode,recent]);
  const headerProject=unifiedMode?advancedProject:home?undefined:opened?.id;
  const activeArea=unifiedMode?advancedAreas[advancedMode]:home?"home":mode==="photo"?"flycam":"gis";
  const railReason=(area:RailEntry)=>{
    if(area==="ai")return "Chưa có nhà cung cấp AI cho dự án trên thiết bị.";
    if(!ready||advancedBusy)return "Hoàn tất thao tác hiện tại trước khi chuyển phân hệ.";
    if(area!=="home"&&registry.reason(workspaceCommands[area],commandContext()))return "Không khả dụng trong dự án hiện tại.";
  };
  return <ProjectWorkbenchFrame className="ovg-desktop ovg-studio" adaptive compactHeader
    onHome={railReason("home") ? undefined : requestHome}
    rail={<AdaptiveRail active={activeArea} unavailable={railReason} onChoose={area=>{
      if(area==="home")requestHome();
      else nativeCommandRef.current(workspaceCommands[area]);
    }} onUtility={utility=>{if(utility==="plugin")nativeCommandRef.current(workspaceCommands.plugin)}}/>}
    project={<div className="ovg-workspace-picker"><ProjectSwitcherButton scope="Máy này"
      name={headerProject?(recent[headerProject]?.name??"Dự án "+headerProject.slice(0,8)):"Chọn dự án"}
      title="Mở dự án trên máy" open={pickingProject} disabled={!ready||(unifiedMode&&advancedBusy)} onClick={()=>setPickingProject(true)}/></div>}
    tools={<WorkbenchSearchButton onClick={()=>nativeCommandRef.current("command.palette")}/>}
    storage={<ProjectStorageMode mode="offline" reason={connection?.managed&&connection.cloud?"Dự án đang mở dùng kho cục bộ.":"Bản Desktop này lưu trên máy. Kết nối kho dự án máy chủ chưa khả dụng."}/>} actions={<details data-surface="popover" className="studio-appearance-menu"><summary aria-label="Cài đặt" title="Cài đặt giao diện"><IconSettings/></summary><div><DesktopAppearance/></div></details>}>
    {pluginOpen&&!unifiedMode&&<Modal id="desktop.local-plugins" title="Plugin & Marketplace" size="xl" close={()=>setPluginOpen(false)}><p>Danh mục tiện ích trên máy. Chạy plugin nghiệp vụ cần dự án SQLite tương thích; không tự chuyển đổi dữ liệu GeoPackage.</p><LocalPluginPanel expanded onPick={()=>{setPluginOpen(false);switchAdvanced("plugins")}}/></Modal>}
    {pickingProject&&!unifiedMode&&<ProjectOpenDialog location="Dự án trên máy" activeId={home?undefined:activeId}
      projects={projects.map(p=>({id:p.id,name:recent[p.id]?.name??"Dự án "+p.id.slice(0,8)}))}
      onClose={()=>setPickingProject(false)} onOpen={id=>{
        setPickingProject(false);
        if(documentsRef.current.some(d=>d.id===id)){selectDocument(id);return}
        requestTransition(active.current?.id,"mở dự án",()=>void execute(async()=>{await open(id,mode);remember(id)}));
      }}/>}
    <dialog ref={pendingDialog} className="studio-close-dialog" aria-label="Thay đổi chưa lưu" onCancel={e=>{if(pendingBusy)e.preventDefault();else setPending(null)}} onClose={()=>{if(!pendingBusy)setPending(null)}}><h2>Thay đổi chưa lưu</h2><p>Dự án có bản nháp hoặc cấu hình trình bày chưa ghi trước khi {pending?.label}.</p><div><button disabled={pendingBusy} onClick={()=>void resolvePending(true)}>Lưu</button><button disabled={pendingBusy} onClick={()=>void resolvePending(false)}>Bỏ thay đổi</button><button disabled={pendingBusy} onClick={()=>setPending(null)}>Hủy</button></div></dialog>
    <div className="studio-menubar"><CoreRibbon sharedPalette commands={ribbonCommands} onCommand={c=>{void Promise.resolve(c.run("")).catch(reportDenied)}}/><span className="studio-spacer"/></div>

    {displayPicker&&<section className="studio-display-picker" aria-label="Chọn màn hình"><strong>Di chuyển cửa sổ Studio</strong>{displays.map(d=><button key={JSON.stringify(d.key)} disabled={busy||d.current} onClick={()=>void execute(async()=>{await desktop.moveDisplay(d.key);setDisplays(await desktop.displays());setDisplayPicker(false)})}>{d.name} · {d.key.width} × {d.key.height}{d.current?" (hiện tại)":""}</button>)}<button onClick={()=>setDisplayPicker(false)}>Đóng</button><small>Di chuyển cửa sổ chính. Cửa sổ phụ chỉ đọc dùng cùng owner; không tạo project session thứ hai.</small></section>}
    {!unifiedMode&&<nav className="studio-document-tabs" aria-label="Dự án đang mở"><button aria-pressed={home} disabled={!ready} onClick={requestHome}>＋ Dự án</button>{documents.map(d=><div key={d.id} className="studio-document-tab"><button aria-pressed={!home&&d.id===activeId} disabled={!ready} onClick={()=>selectDocument(d.id)}>{recent[d.id]?.name??"Dự án "+d.id.slice(0,8)}{activity[d.id]?.dirty?" •":activity[d.id]?.busy?" …":""}</button><button aria-label={"Đóng "+(recent[d.id]?.name??d.id)} disabled={!ready||activity[d.id]?.busy} onClick={()=>requestCloseDocument(d.id)}>×</button></div>)}</nav>}
    <main className="studio-main">
      {documents.map(d=><div key={d.handle} className="studio-document-body" hidden={unifiedMode||home||d.id!==activeId}>{caps?.local_edit&&caps.viewport?<StudioProjectDocument document={d} reportActivity={reportActivity} reportLifecycle={reportLifecycle} reportStatus={(id,status)=>setMapStatus(old=>({...old,[id]:status}))}/>:<p role="alert">Host chưa cung cấp bản đồ cục bộ.</p>}</div>)}
      {unifiedMode?<UnifiedWorkbench pluginOpen={pluginOpen} onPluginClose={()=>setPluginOpen(false)} onProjectChange={setAdvancedProject} mode={advancedMode} pickingProject={pickingProject} onPick={setPickingProject} onBusy={setAdvancedBusy}/>:home?<StudioHome projects={projects} recent={recent} mode={mode} ready={ready} onCreate={createProject} onOpen={id=>void execute(async()=>{await open(id,mode);remember(id)})} onRestore={restore} onRefresh={()=>void execute(refresh)}/>:null}
    </main>
    <section className="studio-diagnostics" hidden={!diagnostics}><strong>Chẩn đoán hệ thống</strong><button onClick={()=>setDiagnostics(false)}>Đóng</button><p>AI native, cloud và đồng bộ chỉ khả dụng nếu host hỗ trợ. Không tự động tải dữ liệu lên mạng.</p><p>Host: {caps?.protocol_version??"—"} · MVT: {caps?.local_tiles?"Có":"Không"}</p><button disabled={!opened||busy||!caps?.transform} onClick={()=>void transform()}>Kiểm tra CRS</button><button disabled={!jobActive} onClick={()=>void cancel()}>Hủy tác vụ</button>{result&&<output>{result}</output>}<button disabled={!opened||busy} onClick={()=>void execute(async()=>{if(opened&&await uiConfirm("Xuất bản sao SQLite, giữ nguyên nguồn?")){const r=await desktop.exportUnifiedCandidate(opened.handle);if(r)setMessage("Đã xuất "+r.length+" lớp")}})}>Xuất bản sao SQLite</button><ManagedCandidateWorkbench/></section>
    <CoreCommandBar key={unifiedMode?"advanced-"+advancedMode:home?"home":activeId} commands={ribbonCommands}
      adaptivePalette keyboardScope="command-line" placeholder="Ctrl+K · Nhập mã lệnh hoặc tìm công cụ…"/>
    <WorkbenchStatusRegion className="studio-status" role="status"><span>{message||(busy||projectBusy?"Đang xử lý hoặc biên tập…":opened?"Dự án đang mở":"Sẵn sàng · Không cần tài khoản")}</span><span className="studio-spacer"/>{!unifiedMode&&activeId&&mapStatus[activeId]&&<><span>{mapStatus[activeId]!.crs}</span>{mapStatus[activeId]!.lon!==undefined&&<span>{mapStatus[activeId]!.lon!.toFixed(6)}, {mapStatus[activeId]!.lat!.toFixed(6)}</span>}{mapStatus[activeId]!.zoom!==undefined&&<span>Z {mapStatus[activeId]!.zoom!.toFixed(1)}</span>}<span>Chọn {mapStatus[activeId]!.selection}</span><span>Snap {mapStatus[activeId]!.snap}</span>{mapStatus[activeId]!.job&&<span>{mapStatus[activeId]!.job}</span>}</>}<span>{unifiedMode?"Kho nâng cao":"GeoPackage"}</span></WorkbenchStatusRegion>
  </ProjectWorkbenchFrame>;
}

function StudioProjectDocument({document,reportActivity,reportLifecycle,reportStatus}:{document:StudioDocument;reportActivity:(id:string,value:StudioDocumentActivity)=>void;reportLifecycle:(id:string,api:StudioDocumentLifecycle|null)=>void;reportStatus:(id:string,status:StudioMapStatus)=>void}){
 const onActivity=useCallback((value:StudioDocumentActivity)=>reportActivity(document.id,value),[document.id,reportActivity]);
 const onLifecycle=useCallback((api:StudioDocumentLifecycle|null)=>reportLifecycle(document.id,api),[document.id,reportLifecycle]);
 const onStatus=useCallback((status:StudioMapStatus)=>reportStatus(document.id,status),[document.id,reportStatus]);
 return <DesktopProject rootHandle={document.handle} projectId={document.id} mode={document.mode} onActivity={onActivity} onLifecycle={onLifecycle} onStatus={onStatus}/>;
}
