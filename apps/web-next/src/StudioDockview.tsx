import {createContext,useContext,useEffect,useState,type ReactNode,type ComponentProps} from "react";
import {Workbench,type PanelSpec,type Scope} from "@openvietgis/ui-react/workbench";
import {PluginDockHost} from "./PluginWorkspace";
import type {StudioDockContribution} from "./studio-contract";
import "@openvietgis/ui-react/styles.css";
import "./studio-dockview.css";
type PanelId="map"|"layers"|"inspector"|"attributes";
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
 {id:"attributes",title:"Thuộc tính",render:Slot,placement:"below",initialHeight:220}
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
export default function StudioDockview({scope,slots,contribution,blocked,focus}:{scope:Scope;slots:Slots;contribution?:Contribution;blocked:boolean;focus:boolean}){
 const [api,setApi]=useState<Api|null>(null);
 const dynamic=studioDockPanels(contribution);
 const panels=[...corePanels,...dynamic.map(p=>p.spec)];
 const content=new Map<string,ReactNode>(Object.entries(slots));
 for(const p of dynamic)content.set(p.spec.id,p.content);
 const visible=panels.filter(p=>p.persistent||!!content.get(p.id)).map(p=>p.id);
 useEffect(()=>{const map=api?.getPanel("map");if(!map)return;if(focus&&!map.api.isMaximized())map.api.maximize();else if(!focus&&map.api.isMaximized())map.api.exitMaximized()},[api,focus]);
 const fallback=()=>{if(blocked)return;const url=new URL(location.href);url.searchParams.delete("dockview");location.assign(url.href)};
 return <SlotsContext.Provider value={content}><div className="ovg-studio-dockview" data-testid="studio-dockview"><Workbench scope={scope} panels={panels} preset="map" locale="vi" onReady={setApi} managed locked={blocked} canReset={()=>!blocked&&!focus&&window.confirm("Khôi phục bố cục mặc định? Bản đồ có thể được tải lại.")} visiblePanels={visible}><button type="button" disabled={blocked} onClick={fallback}>Bố cục cổ điển</button></Workbench></div></SlotsContext.Provider>;
}
