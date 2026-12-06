import {useMemo,type ReactNode} from "react";
import {Workbench,type PanelSpec} from "@openvietgis/ui-react/workbench";
import {projectPanel,areaPanels} from "@openvietgis/ui-react/workbench/project-panels";
import {WorkbenchSlots,useWorkbenchSlot,visiblePanelIds} from "@openvietgis/ui-react/workbench/panel-slots";
import DesktopDisplayControl from "./DesktopDisplayControl";
type PanelId="map"|"controls"|"tools"|"data"|"processing"|"cad"|"scene"|"attributes";
type Slots=Record<PanelId,ReactNode>;
const Slot=({api}:Parameters<PanelSpec["render"]>[0])=><div className={api.id==="map"?"ovg-unified-dock-map":"ovg-unified-dock-panel"} data-testid={"unified-dock-"+api.id}>{useWorkbenchSlot(api.id)}</div>;
const panels:PanelSpec[]=[
 projectPanel("map",Slot,{title:"Bản đồ ACID",hideHeaderWhenAlone:false}),
 projectPanel("layers",Slot,{id:"controls",title:"Dự án và lớp"}),
 projectPanel("attributes",Slot,{title:"Thuộc tính"}),
 projectPanel("tools",Slot,{title:"Công cụ và in ấn",initialWidth:320}),
 projectPanel("data",Slot,{placement:"within",referencePanel:"tools"}),
 projectPanel("processing",Slot,{title:"Processing và plugin",placement:"within",referencePanel:"tools"}),
 projectPanel("cad",Slot,{placement:"within",referencePanel:"tools"}),
 projectPanel("scene",Slot,{title:"Địa cầu 3D offline",document:true,placement:"within",referencePanel:"map"})
];
export default function UnifiedDockview({locked,focusPanel,area="gis",...slots}:Slots&{locked:boolean;focusPanel?:PanelId;area?:string}){
 // A stable device-local presentation scope keeps the authoritative renderer
 // mounted while the parent opens and closes project handles.
 const activation=useMemo(()=>({id:focusPanel??"map"}),[focusPanel]);
 const dockPanels=useMemo(()=>areaPanels(panels,area),[area]);
 const content=new Map<string,ReactNode>(Object.entries(slots)),visible=visiblePanelIds(dockPanels,content);
 return <WorkbenchSlots content={content}><div className="ovg-desktop-dockview" data-testid="unified-dockview"><Workbench scope={{account:"local-device",project:"unified",workspace:"desktop-acid"}} panels={dockPanels} layoutArea={area} preset="map" locale="vi" managed activatePanel={activation} locked={locked} visiblePanels={visible}><DesktopDisplayControl locked={locked}/></Workbench></div></WorkbenchSlots>
}
