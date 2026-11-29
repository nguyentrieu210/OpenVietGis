import {createContext,useContext,type ReactNode} from "react";
import {Workbench,type PanelSpec,type Scope} from "@openvietgis/ui-react/workbench";
import "@openvietgis/ui-react/styles.css";
type Comparison={id:string;title:string;content:ReactNode};
const Content=createContext<{drawing:ReactNode;links:ReactNode;comparisons:readonly Comparison[]}>({drawing:null,links:null,comparisons:[]});
function Drawing(){return <div className="ovg-cad-dock-content" data-testid="cad-dock-drawing">{useContext(Content).drawing}</div>}
function Links(){return <div className="ovg-cad-dock-links" data-testid="cad-dock-links">{useContext(Content).links}</div>}
function Preview({api}:Parameters<PanelSpec["render"]>[0]){return <div className="ovg-cad-dock-content" data-testid={api.id}>{useContext(Content).comparisons.find(x=>x.id===api.id)?.content}</div>}
const panels:PanelSpec[]=[
 {id:"map",title:"Bản vẽ CAD",render:Drawing,persistent:true},
 {id:"cad-links",title:"Liên kết GIS",render:Links,placement:"right",initialWidth:300}
];
export default function CadDockview({scope,drawing,links,comparisons=[],locked}:{scope:Scope;drawing:ReactNode;links:ReactNode;comparisons?:readonly Comparison[];locked:boolean}){
 const registry:PanelSpec[]=[...panels,...comparisons.map((d,i):PanelSpec=>({id:d.id,title:d.title,render:Preview,placement:i===0?"below":"within",referencePanel:i===0?"map":comparisons[0]?.id,initialHeight:300}))];
 return <Content.Provider value={{drawing,links,comparisons}}><div className="ovg-cad-dockview" data-testid="cad-dockview"><Workbench scope={scope} panels={registry} preset="map" locale="vi" managed locked={locked} visiblePanels={registry.map(p=>p.id)}/></div></Content.Provider>
}
