import {createContext,useContext,useEffect,useState,type ReactNode,type ComponentProps} from "react";
import {Workbench,layoutKey,saveLayout,type PanelSpec,type Scope} from "@openvietgis/ui-react/workbench";
import {PluginDockHost} from "./PluginWorkspace";
import {addWorkspace,renameWorkspace,selectWorkspace,deleteWorkspace,loadWorkspaceCatalog,saveWorkspaceCatalog,defaultWorkspaceCatalog,type WorkspaceCatalog} from "./dock-workspaces";
import type {StudioDockContribution} from "./studio-contract";
import "@openvietgis/ui-react/styles.css";
import "./studio-dockview.css";
type PanelId="map"|"layers"|"inspector"|"attributes"|"comparison"|"temporal"|"processing"|"modeler"|"ai"|"scene";
type Api=Parameters<NonNullable<ComponentProps<typeof Workbench>["onReady"]>>[0];
type PanelProps=Parameters<PanelSpec["render"]>[0];
type Slots=Record<PanelId,ReactNode>;
type Contribution={pluginId:string;panels:readonly StudioDockContribution[]};
const SlotsContext=createContext<ReadonlyMap<string,ReactNode>>(new Map());
const Slot=({api}:PanelProps)=>{const slots=useContext(SlotsContext);const content=slots.get(api.id);return <div className="ovg-studio-dock-slot" data-slot={api.id}>{api.id.startsWith("plugin:")?<PluginDockHost>{content}</PluginDockHost>:content}</div>};
const corePanels:PanelSpec[]=[
 {id:"map",title:"Bản đồ",render:Slot,persistent:true},
 {id:"layers",title:"Lớp",render:Slot,placement:"left",initialWidth:250},
 {id:"inspector",title:"Thông tin",render:Slot,placement:"right",initialWidth:300},
 {id:"attributes",title:"Thuộc tính",render:Slot,placement:"below",initialHeight:220},
 {id:"comparison",title:"Bản đồ so sánh",render:Slot,placement:"right",initialWidth:460},
 {id:"temporal",title:"Bản đồ thời gian",render:Slot,placement:"right",initialWidth:460},
 {id:"processing",title:"Hộp công cụ xử lý",render:Slot,placement:"right",initialWidth:340},
 {id:"modeler",title:"Processing Modeler",render:Slot,placement:"below",initialHeight:460},
 {id:"ai",title:"AI Copilot",render:Slot,placement:"right",initialWidth:440},
 {id:"scene",title:"Các lớp 3D",render:Slot,placement:"right",initialWidth:300}
];
const validPart=/^[a-z][a-z0-9_-]{0,39}$/;
const size=(n:number|undefined)=>typeof n==="number"&&Number.isFinite(n)&&n>=120&&n<=2000?n:undefined;
export function studioDockPanels(contribution?:Contribution){
 const result:{spec:PanelSpec;content:ReactNode}[]=[];
 if(!contribution||!validPart.test(contribution.pluginId))return result;
 const seen=new Set<string>();
 for(const p of contribution.panels.slice(0,32)){
  if(!validPart.test(p.id)||seen.has(p.id)||typeof p.title!=="string"||!p.title.trim()||p.title.length>160||!p.content)continue;
  seen.add(p.id);
  const placement=p.placement&&["left","right","below","within"].includes(p.placement)?p.placement:"right";
  result.push({spec:{id:"plugin:"+contribution.pluginId+":"+p.id,title:p.title,render:Slot,placement,initialWidth:size(p.initialWidth)??380,initialHeight:size(p.initialHeight)},content:p.content});
 }
 return result;
}
export default function StudioDockview({scope,slots,contribution,blocked,focus,mode="gis"}:{scope:Scope;slots:Slots;contribution?:Contribution;blocked:boolean;focus:boolean;mode?:"gis"|"cad"|"3d"}){
 const [api,setApi]=useState<Api|null>(null);
 const [catalog,setCatalog]=useState(()=>{try{return loadWorkspaceCatalog(localStorage,scope)}catch{return defaultWorkspaceCatalog(scope)}});
 const [name,setName]=useState(""),[notice,setNotice]=useState("");
 const activeScope={...scope,workspace:catalog.active};
 const dynamic=studioDockPanels(contribution);
 const panels=[...corePanels.map(p=>p.id==="map"&&mode==="3d"?{...p,title:"Địa cầu 3D"}:p),...dynamic.map(p=>p.spec)];
 const content=new Map<string,ReactNode>(Object.entries(slots));
 for(const p of dynamic)content.set(p.spec.id,p.content);
 const visible=panels.filter(p=>p.persistent||!!content.get(p.id)).map(p=>p.id);
 useEffect(()=>{const map=api?.getPanel("map");if(!map)return;if(focus&&!map.api.isMaximized())map.api.maximize();else if(!focus&&map.api.isMaximized())map.api.exitMaximized()},[api,focus]);
 const locked=blocked||mode!=="gis"||focus||!api;
 const commitCatalog=(next:WorkspaceCatalog)=>{
  if(!saveWorkspaceCatalog(localStorage,scope,next)){setNotice("Không lưu được danh sách bố cục.");return false}
  if(next.active!==catalog.active){location.reload();return true}
  setCatalog(next);setNotice("");return true;
 };
 const flush=()=>!!api&&saveLayout(localStorage,layoutKey(activeScope),api.toJSON(),panels);
 const change=(id:string)=>{
  if(locked||id===catalog.active)return;
  const next=selectWorkspace(catalog,id);
  if(!next||!flush()){setNotice("Không lưu được bố cục hiện tại.");return}
  commitCatalog(next);
 };
 const create=(copy:boolean)=>{
  if(locked)return;
  const id="ws-"+crypto.randomUUID().replaceAll("-","");
  const next=addWorkspace(catalog,id,name);
  if(!next){setNotice("Tên không hợp lệ, bị trùng hoặc đã đủ 20 bố cục.");return}
  if(!flush()){setNotice("Không lưu được bố cục hiện tại.");return}
  const target=layoutKey({...scope,workspace:id});
  if(copy&&!saveLayout(localStorage,target,api!.toJSON(),panels)){setNotice("Không sao chép được bố cục.");return}
  if(commitCatalog(next))setName("");
  else if(copy)try{localStorage.removeItem(target)}catch{/* storage unavailable */}
 };
 const rename=()=>{if(locked)return;const next=renameWorkspace(catalog,catalog.active,name);if(!next){setNotice("Tên không hợp lệ hoặc bị trùng.");return}if(commitCatalog(next))setName("")};
 const remove=()=>{
  if(locked||catalog.active===scope.workspace)return;
  if(!window.confirm("Xóa bố cục đã lưu này? Dữ liệu dự án không bị xóa."))return;
  const next=deleteWorkspace(catalog,scope,catalog.active);
  if(next&&commitCatalog(next)){try{localStorage.removeItem(layoutKey(activeScope))}catch{/* orphaned presentation only */}}
 };
 const fallback=()=>{if(blocked||mode!=="gis")return;const url=new URL(location.href);url.searchParams.delete("dockview");location.assign(url.href)};
 return <SlotsContext.Provider value={content}><div className="ovg-studio-dockview" data-testid="studio-dockview"><Workbench scope={activeScope} panels={panels} preset="map" locale="vi" onReady={setApi} managed locked={blocked} canReset={()=>!blocked&&mode==="gis"&&!focus&&window.confirm("Khôi phục bố cục mặc định? Bản đồ có thể được tải lại.")} visiblePanels={visible}><details className="ovg-workspace-presets"><summary>Không gian làm việc</summary><div className="ovg-workspace-presets-body"><label>Bố cục<select aria-label="Bố cục đã lưu" disabled={locked} value={catalog.active} onChange={e=>change(e.target.value)}>{catalog.entries.map(e=><option key={e.id} value={e.id}>{e.name}</option>)}</select></label><label>Tên bố cục<input aria-label="Tên bố cục" disabled={locked} value={name} maxLength={80} onChange={e=>setName(e.target.value)}/></label><div><button type="button" disabled={locked||!name.trim()} onClick={()=>create(false)}>Tạo mới</button><button type="button" disabled={locked||!name.trim()} onClick={()=>create(true)}>Nhân bản</button><button type="button" disabled={locked||!name.trim()} onClick={rename}>Đổi tên</button><button type="button" disabled={locked||catalog.active===scope.workspace} onClick={remove}>Xóa bố cục</button></div>{notice&&<small role="status">{notice}</small>}<small>Bố cục riêng trên thiết bị này. Chuyển bố cục sẽ tải lại không gian làm việc.</small></div></details><button type="button" disabled={blocked||mode!=="gis"} onClick={fallback}>Bố cục cổ điển</button></Workbench></div></SlotsContext.Provider>;
}
