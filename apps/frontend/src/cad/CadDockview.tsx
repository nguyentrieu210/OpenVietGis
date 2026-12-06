import {type ReactNode} from "react";
import {Workbench,type PanelSpec,type Scope} from "@openvietgis/ui-react/workbench";
import {projectPanel,areaPanels} from "@openvietgis/ui-react/workbench/project-panels";
import {WorkbenchSlots,useWorkbenchSlot} from "@openvietgis/ui-react/workbench/panel-slots";
type Comparison={id:string;title:string;content:ReactNode};
function Drawing(){return <div className="ovg-cad-dock-content" data-testid="cad-dock-drawing">{useWorkbenchSlot("map")}</div>}
function Links(){return <div className="ovg-cad-dock-links" data-testid="cad-dock-links">{useWorkbenchSlot("cad-links")}</div>}
function Preview({api}:Parameters<PanelSpec["render"]>[0]){return <div className="ovg-cad-dock-content" data-testid={api.id}>{useWorkbenchSlot(api.id)}</div>}
const panels:PanelSpec[]=[
 projectPanel("map",Drawing,{title:"Bản vẽ CAD",hideHeaderWhenAlone:false}),
 projectPanel("cad-links",Links),projectPanel("ai",Preview)
];
export default function CadDockview({scope,drawing,links,ai,activatePanel,comparisons=[],locked}:{scope:Scope;drawing:ReactNode;links:ReactNode;ai?:ReactNode;activatePanel?:{id:string};comparisons?:readonly Comparison[];locked:boolean}){
 const registry:PanelSpec[]=[...panels,...comparisons.map((d,i):PanelSpec=>({id:d.id,title:d.title,render:Preview,document:true,placement:i===0?"below":"within",referencePanel:i===0?"map":comparisons[0]?.id,initialHeight:300}))];
 const content=new Map<string,ReactNode>([["map",drawing],["cad-links",links],["ai",ai],...comparisons.map(d=>[d.id,d.content] as const)]);
 return <WorkbenchSlots content={content}><div className="ovg-cad-dockview" data-testid="cad-dockview"><Workbench scope={scope} panels={areaPanels(registry,"cad")} preset="map" locale="vi" activatePanel={activatePanel} managed locked={locked} visiblePanels={registry.filter(p=>p.id!=="ai"||!!ai).map(p=>p.id)}/></div></WorkbenchSlots>
}
