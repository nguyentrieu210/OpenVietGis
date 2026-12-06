import {useEffect,useState,type ComponentProps,type ReactNode} from "react";
import {Workbench,type PanelSpec} from "@openvietgis/ui-react/workbench";
import {WorkbenchSlots,useWorkbenchSlot,visiblePanelIds} from "@openvietgis/ui-react/workbench/panel-slots";
import DesktopDisplayControl from "./DesktopDisplayControl";
type PanelId="map"|"controls"|"tools"|"data"|"processing"|"cad"|"scene"|"attributes";
type Slots=Record<PanelId,ReactNode>;
const Slot=({api}:Parameters<PanelSpec["render"]>[0])=><div className={api.id==="map"?"ovg-unified-dock-map":"ovg-unified-dock-panel"} data-testid={"unified-dock-"+api.id}>{useWorkbenchSlot(api.id)}</div>;
const panels:PanelSpec[]=[
 {id:"map",title:"Bản đồ ACID",render:Slot,persistent:true},
 {id:"controls",title:"Dự án và lớp",render:Slot,placement:"left",initialWidth:260},
 {id:"attributes",title:"Thuộc tính",render:Slot,placement:"below",initialHeight:200},
 {id:"tools",title:"Công cụ và in ấn",render:Slot,placement:"right",initialWidth:320},
 {id:"data",title:"Dữ liệu và tài nguyên",render:Slot,placement:"within",referencePanel:"tools"},
 {id:"processing",title:"Processing và plugin",render:Slot,placement:"within",referencePanel:"tools"},
 {id:"cad",title:"CAD native",render:Slot,placement:"within",referencePanel:"tools"},
 {id:"scene",title:"Địa cầu 3D offline",render:Slot,placement:"within",referencePanel:"map"}
];
export default function UnifiedDockview({locked,focusPanel,...slots}:Slots&{locked:boolean;focusPanel?:PanelId}){
 // A stable device-local presentation scope keeps the authoritative renderer
 // mounted while the parent opens and closes project handles.
 const [api,setApi]=useState<Parameters<NonNullable<ComponentProps<typeof Workbench>["onReady"]>>[0]>();
 useEffect(()=>{if(!api)return;const focus=focusPanel??"map";api.getPanel(focus)?.api.setActive();const added=api.onDidAddPanel(p=>{if(p.id===focus)p.api.setActive()});return ()=>added.dispose()},[api,focusPanel]);
 const content=new Map<string,ReactNode>(Object.entries(slots)),visible=visiblePanelIds(panels,content);
 return <WorkbenchSlots content={content}><div className="ovg-desktop-dockview" data-testid="unified-dockview"><Workbench scope={{account:"local-device",project:"unified",workspace:"desktop-acid"}} panels={panels} preset="map" locale="vi" managed onReady={setApi} locked={locked} visiblePanels={visible}><DesktopDisplayControl locked={locked}/></Workbench></div></WorkbenchSlots>
}
