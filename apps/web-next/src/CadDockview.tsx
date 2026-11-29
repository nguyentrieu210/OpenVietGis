import {createContext,useContext,type ReactNode} from "react";
import {Workbench,type PanelSpec,type Scope} from "@openvietgis/ui-react/workbench";
import "@openvietgis/ui-react/styles.css";
const Content=createContext<{drawing:ReactNode;links:ReactNode}>({drawing:null,links:null});
function Drawing(){return <div className="ovg-cad-dock-content" data-testid="cad-dock-drawing">{useContext(Content).drawing}</div>}
function Links(){return <div className="ovg-cad-dock-links" data-testid="cad-dock-links">{useContext(Content).links}</div>}
const panels:PanelSpec[]=[
 {id:"map",title:"Bản vẽ CAD",render:Drawing,persistent:true},
 {id:"cad-links",title:"Liên kết GIS",render:Links,placement:"right",initialWidth:300}
];
export default function CadDockview({scope,drawing,links,locked}:{scope:Scope;drawing:ReactNode;links:ReactNode;locked:boolean}){
 return <Content.Provider value={{drawing,links}}><div className="ovg-cad-dockview" data-testid="cad-dockview"><Workbench scope={scope} panels={panels} preset="map" locale="vi" managed locked={locked} visiblePanels={["map","cad-links"]}/></div></Content.Provider>
}
