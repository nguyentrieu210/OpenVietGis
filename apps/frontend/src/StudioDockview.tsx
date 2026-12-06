import {Checkbox} from "@openvietgis/ui-react/arco";
import type {DockLayout} from "@openvietgis/ui-react/workbench/chrome-preferences";
import {useEffect,useRef,useState,type ReactNode,type ComponentProps} from "react";
import {uiConfirm} from "./ui-dialog";
import {Workbench,layoutKey,saveLayout,persistableLayout,readLayout,restoreVisibleLayout,portableLayout,resetPresetInPlace,type PanelSpec,type Scope} from "@openvietgis/ui-react/workbench";
import {WorkbenchSlots,useWorkbenchSlot,visiblePanelIds,registerPanelContributions} from "@openvietgis/ui-react/workbench/panel-slots";
import {Button,Input,Select} from "@openvietgis/ui-react/arco";
import {PluginDockHost} from "./plugins/PluginWorkspace";
import {ApiError,loadCsrfToken} from "@openvietgis/client-sdk";
import {apiClient} from "./platform/web";
import {addWorkspace,renameWorkspace,selectWorkspace,deleteWorkspace,loadWorkspaceCatalog,saveWorkspaceCatalog,defaultWorkspaceCatalog,type WorkspaceCatalog} from "@openvietgis/ui-react/workbench/catalog";
import type {StudioDockContribution} from "./studio-contract";
import "@openvietgis/ui-react/workbench/styles/studio-dockview.css";
import type {MapArea} from "./adaptive-workbench";
import {projectMapPanels,areaPanels,areaWorkspace,AREA_LAYOUTS} from "@openvietgis/ui-react/workbench/project-panels";
type PanelId="map"|"layers"|"inspector"|"tools"|"attributes"|"comparison"|"comparison2"|"comparison3"|"temporal"|"processing"|"modeler"|"ai"|"scene"|"overview";
type Api=Parameters<NonNullable<ComponentProps<typeof Workbench>["onReady"]>>[0];
type PanelProps=Parameters<PanelSpec["render"]>[0];
type Slots=Record<Exclude<PanelId,'overview'>,ReactNode>;
type Contribution={pluginId:string;panels:readonly StudioDockContribution[]};
const Slot=({api}:PanelProps)=>{const content=useWorkbenchSlot(api.id);return <div className="ovg-studio-dock-slot" data-slot={api.id}>{api.id.startsWith("plugin:")?<PluginDockHost>{content}</PluginDockHost>:content}</div>};
const corePanels:PanelSpec[]=[
 ...projectMapPanels(Slot,Slot,Slot),
 {id:"inspector",title:"Thông tin",render:Slot,placement:"right",initialWidth:300},
 {id:"comparison",document:true,title:"Bản đồ so sánh",render:Slot,placement:"right",initialWidth:460},
 {id:"comparison2",document:true,title:"Bản đồ so sánh 2",render:Slot,placement:"below",referencePanel:"comparison",initialHeight:300},
 {id:"comparison3",document:true,title:"Bản đồ so sánh 3",render:Slot,placement:"within",referencePanel:"comparison2"},
 {id:"temporal",document:true,title:"Bản đồ thời gian",render:Slot,placement:"right",initialWidth:460},
 {id:"processing",title:"Hộp công cụ xử lý",render:Slot,placement:"right",initialWidth:340},
 // Core GIS tools (catalog/CRS, import/export, editing, analysis…) dock beside the map instead of floating over it.
 {id:"tools",title:"Công cụ GIS",render:Slot,placement:"right",initialWidth:480},
 {id:"modeler",title:"Processing Modeler",render:Slot,placement:"below",initialHeight:460},
 {id:"ai",title:"AI Copilot",render:Slot,placement:"right",initialWidth:440},
 {id:"scene",title:"Các lớp 3D",render:Slot,placement:"right",initialWidth:300},
 {id:"overview",title:"Tổng quan không gian",render:Slot,placement:"right",initialWidth:280,readOnlyPopout:true}
];
export function studioDockPanels(contribution?:Contribution){
 return contribution?registerPanelContributions(contribution.pluginId,contribution.panels,Slot):[];
}
export default function StudioDockview({scope,slots,contribution,blocked,focus,mode="gis",serverScope,onAddComparison,canAddComparison=false,controlsHost,area,chromePreferences,onAreaDefaults}:{onAreaDefaults?:(panels:readonly string[])=>void;chromePreferences?:{value:DockLayout;change:(patch:Partial<DockLayout>|null)=>void};area?:MapArea;scope:Scope;slots:Slots;contribution?:Contribution;blocked:boolean;focus:boolean;mode?:"gis"|"cad"|"3d";serverScope?:{org:string;project:string};onAddComparison?:()=>void;canAddComparison?:boolean;controlsHost?:HTMLElement|null}){
 const [api,setApi]=useState<Api|null>(null);
 const [catalog,setCatalog]=useState(()=>{try{return loadWorkspaceCatalog(localStorage,scope)}catch{return defaultWorkspaceCatalog(scope)}});
 const [name,setName]=useState(""),[notice,setNotice]=useState("");
 const [overview,setOverview]=useState(false),[windowBusy,setWindowBusy]=useState(false);
 const [cloudBusy,setCloudBusy]=useState(false);const cloudFlight=useRef(false);
 const importInput=useRef<HTMLInputElement>(null),operationEpoch=useRef(0),guard=useRef(false),layoutApplying=useRef(false);
 const activeScope={...scope,workspace:catalog.active};
 const dynamic=studioDockPanels(contribution);
 // Wave 20: one registry, sized for the work area; each area keeps its own saved layout.
 const panels=areaPanels([...corePanels,...dynamic.map(p=>p.spec)],area);
 const shownArea=useRef(area);
 const areaKey=(id:string,a=shownArea.current)=>layoutKey({...scope,workspace:areaWorkspace(id,a)});
 const panelsRef=useRef(panels);panelsRef.current=panels;
 const content=new Map<string,ReactNode>(Object.entries(slots));
 for(const p of dynamic)content.set(p.spec.id,p.content);
 if(overview)content.set("overview",<section className="ovg-dock-overview"><h3>Không gian làm việc</h3><p>{mode.toUpperCase()} · {catalog.entries.find(e=>e.id===catalog.active)?.name}</p><h4>Khung đang mở</h4><ul>{panels.filter(p=>p.id!=="overview"&&!!content.get(p.id)).map(p=><li key={p.id}>{p.title}</li>)}</ul><small>Chỉ đọc · không chứa dữ liệu đối tượng.</small></section>);
 const visible=visiblePanelIds(panels,content);
 useEffect(()=>{const map=api?.getPanel("map");if(!map)return;if(focus&&!map.api.isMaximized())map.api.maximize();else if(!focus&&map.api.isMaximized())map.api.exitMaximized()},[api,focus]);
 const locked=blocked||mode!=="gis"||focus||!api||windowBusy;
 guard.current=locked;
 useEffect(()=>{if(locked||!serverScope)operationEpoch.current++},[locked,serverScope?.org,serverScope?.project]);
 useEffect(()=>{if(mode!=="gis"||blocked){for(const w of api?.getPopouts()??[])w.window.close()}},[api,mode,blocked]);
 useEffect(()=>()=>{operationEpoch.current++},[]);
 const applyWorkspace=(id:string,a=api)=>{
  if(!a)return false;layoutApplying.current=true;
  try{const layout=readLayout(localStorage,areaKey(id),panelsRef.current);if(layout)restoreVisibleLayout(a,layout,visible);else{resetPresetInPlace(a,panelsRef.current,"map",visible);a.fromJSON(a.toJSON(),{reuseExistingPanels:true});const open=AREA_LAYOUTS[shownArea.current??"gis"]?.open;if(open?.length)onAreaDefaults?.(open)}return true}
  catch{resetPresetInPlace(a,panelsRef.current,"map",visible);setNotice("Bố cục cũ không tương thích; đã khôi phục bố cục an toàn.");return false}
  finally{queueMicrotask(()=>{layoutApplying.current=false})}
 };
 const readyApi=(a:Api)=>{setApi(a);shownArea.current=area;if(catalog.active!==scope.workspace||areaWorkspace(catalog.active,area)!==catalog.active)applyWorkspace(catalog.active,a)};
 // Switching work area swaps to that area's layout (or its default) without remounting map, scene or drafts.
 useEffect(()=>{
  if(!api||locked||shownArea.current===area)return;
  if(api.getPopouts().length||api.groups.some(g=>!g.api.isVisible)){setNotice("Hiện tất cả nhóm và gắn lại cửa sổ trước khi đổi khu làm việc; bố cục khu hiện tại được giữ nguyên.");return}
  // Keep the area being left exactly as the user arranged it before showing the next one.
  try{saveLayout(localStorage,areaKey(catalog.active),persistableLayout(api),panelsRef.current)}catch{/* optional presentation storage */}
  shownArea.current=area;setNotice("");applyWorkspace(catalog.active);
 },[api,area,locked]);
 const saveSettledLayout=(a:Api)=>{if(layoutApplying.current||a.getPopouts().length||a.groups.some(g=>!g.api.isVisible))return;try{saveLayout(localStorage,areaKey(catalog.active),persistableLayout(a),panelsRef.current)}catch{/* optional presentation storage */}};
 const commitCatalog=(next:WorkspaceCatalog,apply=false)=>{
  operationEpoch.current++;
  if(!saveWorkspaceCatalog(localStorage,scope,next)){setNotice("Không lưu được danh sách bố cục.");return false}
  const changed=next.active!==catalog.active;setCatalog(next);setNotice("");if(changed){setWindowBusy(false);setOverview(false);if(apply)applyWorkspace(next.active)}return true;
 };
 const flush=()=>{if(!api||api.getPopouts().length||api.groups.some(g=>!g.api.isVisible)){setNotice("Hiện tất cả nhóm và gắn lại cửa sổ trước khi đổi bố cục.");return false}try{return saveLayout(localStorage,areaKey(catalog.active),persistableLayout(api),panels)}catch{return false}};
 const change=(id:string)=>{
  if(locked||id===catalog.active)return;
  const next=selectWorkspace(catalog,id);
  if(!next||!flush()){setNotice("Không lưu được bố cục hiện tại.");return}
  commitCatalog(next,true);
 };
 const create=(copy:boolean)=>{
  if(locked)return;
  const id="ws-"+crypto.randomUUID().replaceAll("-","");
  const next=addWorkspace(catalog,id,name);
  if(!next){setNotice("Tên không hợp lệ, bị trùng hoặc đã đủ 20 bố cục.");return}
  if(!flush()){setNotice("Không lưu được bố cục hiện tại.");return}
  const target=areaKey(id);
  if(copy&&!saveLayout(localStorage,target,persistableLayout(api!),panels)){setNotice("Không sao chép được bố cục.");return}
  if(commitCatalog(next,true))setName("");
  else if(copy)try{localStorage.removeItem(target)}catch{/* storage unavailable */}
 };
 const rename=()=>{if(locked)return;const next=renameWorkspace(catalog,catalog.active,name);if(!next){setNotice("Tên không hợp lệ hoặc bị trùng.");return}if(commitCatalog(next))setName("")};
 const remove=async()=>{
  if(locked||catalog.active===scope.workspace)return;
  if(!(await uiConfirm("Xóa bố cục đã lưu này? Dữ liệu dự án không bị xóa.",{title:"Xóa bố cục",okLabel:"Xóa",danger:true})))return;
  const next=deleteWorkspace(catalog,scope,catalog.active);
  if(next&&commitCatalog(next,true)){try{for(const a of [undefined,...Object.keys(AREA_LAYOUTS)] as (MapArea|undefined)[])localStorage.removeItem(areaKey(activeScope.workspace,a))}catch{/* orphaned presentation only */}}
 };
 const exportFile=()=>{
  if(locked||!api||!flush())return;
  const raw=portableLayout(JSON.stringify({version:1,layout:persistableLayout(api)}),panels);
  if(!raw){setNotice("Bố cục không đủ điều kiện xuất.");return}
  const url=URL.createObjectURL(new Blob([raw],{type:"application/json"}));const a=document.createElement("a");
  a.href=url;a.download="openvietgis-layout.json";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
 };
 const importFile=async(file:File)=>{
  if(locked||file.size>128000){setNotice("Bố cục vượt giới hạn hoặc đang bị khóa.");return}
  const epoch=++operationEpoch.current;
  try{
   const raw=portableLayout(await file.text(),panels);
   if(epoch!==operationEpoch.current||guard.current)return;
   if(!raw){setNotice("Bố cục không hợp lệ hoặc chứa panel không được phép.");return}
   const id="ws-"+crypto.randomUUID().replaceAll("-","");
   const next=addWorkspace(catalog,id,name.trim()||"Bố cục nhập "+(catalog.entries.length+1));
   if(!next||!flush()){setNotice("Không thể tạo bố cục nhập. Kiểm tra tên và bộ nhớ.");return}
   const target=areaKey(id);
   localStorage.setItem(target,raw);
   if(!commitCatalog(next,true))localStorage.removeItem(target);
  }catch{setNotice("Không đọc hoặc lưu được tệp bố cục.")}
 };
 const sync=async(push:boolean)=>{
  if(locked||cloudFlight.current||!serverScope||!api||!flush())return;
  cloudFlight.current=true;setCloudBusy(true);
  const epoch=++operationEpoch.current;
  const path="/organizations/"+encodeURIComponent(serverScope.org)+"/projects/"+encodeURIComponent(serverScope.project)+"/me/workbench-layout";
  try{
   const remote=await apiClient.request<{revision:number;layout:unknown}>(path,{cache:"no-store"});
   if(epoch!==operationEpoch.current||guard.current)return;
   if(!Number.isSafeInteger(remote.revision)||remote.revision<0)throw Error("Invalid server revision");
   if(push){
    const raw=portableLayout(JSON.stringify({version:1,layout:persistableLayout(api)}),corePanels);
    if(!raw){setNotice("Chỉ đồng bộ bố cục Core, không chứa panel plugin.");return}
    if(remote.revision>0&&!(await uiConfirm("Thay thế bố cục đã lưu trên máy chủ?",{title:"Đồng bộ bố cục",okLabel:"Thay thế"})))return;
    await loadCsrfToken(apiClient);
    if(epoch!==operationEpoch.current||guard.current)return;
    await apiClient.request(path,{method:"PUT",body:JSON.stringify({revision:remote.revision,layout:JSON.parse(raw)})});
    if(epoch===operationEpoch.current&&!guard.current)setNotice("Đã lưu bố cục lên máy chủ.");
   }else{
    if(!remote.revision||!remote.layout){setNotice("Chưa có bố cục trên máy chủ.");return}
    const raw=portableLayout(JSON.stringify(remote.layout),corePanels);
    if(!raw){setNotice("Bố cục máy chủ không tương thích.");return}
    const id="ws-"+crypto.randomUUID().replaceAll("-","");
    const next=addWorkspace(catalog,id,name.trim()||"Bố cục máy chủ "+(catalog.entries.length+1));
    if(!next||!flush()){setNotice("Không thể tạo bản sao cục bộ.");return}
    const target=areaKey(id);
    localStorage.setItem(target,raw);
    if(!commitCatalog(next,true))localStorage.removeItem(target);
   }
  }catch(e){if(epoch===operationEpoch.current&&!guard.current)setNotice(e instanceof ApiError&&e.status===409?"Bố cục đã đổi trên thiết bị khác; tải lại trước khi lưu.":"Không kết nối được kho bố cục máy chủ. Bố cục cục bộ vẫn được giữ.")}
  finally{cloudFlight.current=false;setCloudBusy(false)}
 };

 return <WorkbenchSlots content={content}><div className="ovg-studio-dockview" data-testid="studio-dockview" data-context-area={area}><Workbench scope={scope} panels={panels} preset="map" locale="vi" compact controlsHost={controlsHost} onReady={readyApi} onSettledLayout={saveSettledLayout} persistLayout={false} managed locked={blocked||focus||mode==="cad"} browserPopoutUrl={("__TAURI__" in window||"__TAURI_INTERNALS__" in window||mode!=="gis")?undefined:new URL(import.meta.env.BASE_URL+"popout.html",location.origin).href} onWindowBusy={setWindowBusy} canReset={()=>!blocked&&mode==="gis"&&!focus&&window.confirm("Khôi phục bố cục mặc định? Dữ liệu và trạng thái tài liệu được giữ nguyên.")} visiblePanels={visible}>{onAddComparison&&<Button disabled={locked||!canAddComparison} onClick={onAddComparison}>Thêm bản đồ</Button>}<Button disabled={locked} aria-pressed={overview} onClick={()=>setOverview(v=>!v)}>Tổng quan</Button>{chromePreferences&&<details data-surface="popover" className="ovg-workspace-presets"><summary>Thanh công cụ</summary><div className="ovg-workspace-presets-body"><Checkbox checked={chromePreferences.value.ribbon} onChange={ribbon=>chromePreferences.change({ribbon})}>Thanh menu</Checkbox><Checkbox checked={chromePreferences.value.tools} onChange={tools=>chromePreferences.change({tools})}>Thanh công cụ</Checkbox><label>Cỡ biểu tượng<Select aria-label="Cỡ biểu tượng" value={chromePreferences.value.icons} onChange={icons=>chromePreferences.change({icons})} options={[{value:"small",label:"Nhỏ"},{value:"medium",label:"Vừa"},{value:"large",label:"Lớn"}]}/></label><Button onClick={()=>chromePreferences.change({ribbon:true,tools:true,icons:"medium"})}>Khôi phục thanh công cụ</Button></div></details>}<details data-surface="popover" className="ovg-workspace-presets"><summary>Không gian làm việc</summary><div className="ovg-workspace-presets-body"><label>Bố cục<Select aria-label="Bố cục đã lưu" disabled={locked} value={catalog.active} onChange={change} options={catalog.entries.map(e=>({value:e.id,label:e.name}))}/></label><label>Tên bố cục<Input aria-label="Tên bố cục" disabled={locked} value={name} maxLength={80} onChange={setName}/></label><div><Button disabled={locked||!name.trim()} onClick={()=>create(false)}>Tạo mới</Button><Button disabled={locked||!name.trim()} onClick={()=>create(true)}>Nhân bản</Button><Button disabled={locked||!name.trim()} onClick={rename}>Đổi tên</Button><Button disabled={locked||catalog.active===scope.workspace} onClick={remove}>Xóa bố cục</Button><Button disabled={locked} onClick={exportFile}>Xuất JSON</Button><Button disabled={locked} onClick={()=>importInput.current?.click()}>Nhập JSON</Button>{serverScope&&<><Button disabled={locked||cloudBusy} onClick={()=>void sync(true)}>Lưu máy chủ</Button><Button disabled={locked||cloudBusy} onClick={()=>void sync(false)}>Tải từ máy chủ</Button></>}<input hidden ref={importInput} type="file" accept=".json,application/json" onChange={e=>{const file=e.target.files?.[0];e.target.value="";if(file)void importFile(file)}}/></div>{notice&&<small role="status">{notice}</small>}<small>Bố cục lưu cục bộ. Có thể đồng bộ thủ công một bản Core lên máy chủ. Chuyển bố cục giữ nguyên renderer, camera, selection và bản nháp của tài liệu đang mở.</small></div></details></Workbench></div></WorkbenchSlots>;
}
