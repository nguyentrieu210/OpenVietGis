import {createContext,useContext,useEffect,useState,type ReactNode,type ComponentProps} from "react";
import {Workbench,type PanelSpec,type Scope} from "@openvietgis/ui-react/workbench";
import {PluginDockHost} from "./PluginWorkspace";
import "@openvietgis/ui-react/styles.css";
import "./studio-dockview.css";
type PanelId="map"|"layers"|"inspector"|"attributes"|"plugin";
type Api=Parameters<NonNullable<ComponentProps<typeof Workbench>["onReady"]>>[0];
type Slots=Record<PanelId,ReactNode>;
const SlotsContext=createContext<Slots|null>(null);
const Slot=({id}:{id:PanelId})=>{const slots=useContext(SlotsContext);return <div className="ovg-studio-dock-slot" data-slot={id}>{id==="plugin"?<PluginDockHost>{slots?.[id]}</PluginDockHost>:slots?.[id]}</div>};
const MapSlot=()=> <Slot id="map"/>, LayersSlot=()=> <Slot id="layers"/>, InspectorSlot=()=> <Slot id="inspector"/>, AttributesSlot=()=> <Slot id="attributes"/>, PluginSlot=()=> <Slot id="plugin"/>;
const panels:PanelSpec[]=[
 {id:"map",title:"Bản đồ",render:MapSlot,persistent:true},
 {id:"layers",title:"Lớp",render:LayersSlot,placement:"left",initialWidth:250},
 {id:"inspector",title:"Thông tin",render:InspectorSlot,placement:"right",initialWidth:300},
 {id:"attributes",title:"Thuộc tính",render:AttributesSlot,placement:"below",initialHeight:220},
 {id:"plugin",title:"Không gian plugin",render:PluginSlot,placement:"right",initialWidth:380}
];
export default function StudioDockview({scope,slots,blocked,focus}:{scope:Scope;slots:Slots;blocked:boolean;focus:boolean}){
 const [api,setApi]=useState<Api|null>(null);
 const layers=!!slots.layers,inspector=!!slots.inspector,attributes=!!slots.attributes,plugin=!!slots.plugin;
 useEffect(()=>{
  if(!api)return;
  const visibility:Record<PanelId,boolean>={map:true,layers,inspector,attributes,plugin};
  for(const spec of panels){
   if(spec.persistent)continue;
   const id=spec.id as PanelId,p=api.getPanel(id),visible=visibility[id];
   if(!visible&&p)api.removePanel(p);
   if(visible&&!p)api.addPanel({id,component:id,title:spec.title,renderer:"always",position:{referencePanel:"map",direction:spec.placement??"within"},initialWidth:spec.initialWidth??300,initialHeight:spec.initialHeight??220,minimumWidth:150,minimumHeight:100});
  }
 },[api,layers,inspector,attributes,plugin]);
 useEffect(()=>{const map=api?.getPanel("map");if(!map)return;if(focus&&!map.api.isMaximized())map.api.maximize();else if(!focus&&map.api.isMaximized())map.api.exitMaximized()},[api,focus]);
 const fallback=()=>{if(blocked)return;const url=new URL(location.href);url.searchParams.delete("dockview");location.assign(url.href)};
 return <SlotsContext.Provider value={slots}><div className="ovg-studio-dockview" data-testid="studio-dockview"><Workbench scope={scope} panels={panels} preset="map" onReady={setApi} managed locked={blocked} canReset={()=>!blocked&&!focus&&window.confirm("Khôi phục bố cục mặc định? Bản đồ có thể được tải lại.")} visiblePanels={["map",...(layers?["layers"]:[]),...(inspector?["inspector"]:[]),...(attributes?["attributes"]:[]),...(plugin?["plugin"]:[])]}><button type="button" disabled={blocked} onClick={fallback}>Bố cục cổ điển</button></Workbench></div></SlotsContext.Provider>;
}
