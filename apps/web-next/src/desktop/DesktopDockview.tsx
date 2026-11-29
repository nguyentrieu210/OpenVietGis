import {createContext,useContext,type ReactNode} from "react";
import {Workbench,type PanelSpec} from "@openvietgis/ui-react/workbench";
import "@openvietgis/ui-react/styles.css";
import DesktopDisplayControl from "./DesktopDisplayControl";
const Content=createContext<{map:ReactNode;layers:ReactNode;photos:ReactNode}>({map:null,layers:null,photos:null});
function Map(){return <div className="ovg-desktop-dock-map">{useContext(Content).map}</div>}
function Layers(){return <div className="ovg-desktop-dock-side">{useContext(Content).layers}</div>}
function Photos(){return <div className="ovg-desktop-dock-side">{useContext(Content).photos}</div>}
const panels:PanelSpec[]=[
 {id:"map",title:"Bản đồ cục bộ",render:Map,persistent:true},
 {id:"layers",title:"Lớp dự án",render:Layers,placement:"left",initialWidth:260},
 {id:"photos",title:"Ảnh khảo sát",render:Photos,placement:"right",initialWidth:280}
];
export default function DesktopDockview({projectId,map,layers,photos,locked}:{projectId:string;map:ReactNode;layers:ReactNode;photos:ReactNode;locked:boolean}){
 return <Content.Provider value={{map,layers,photos}}><div className="ovg-desktop-dockview" data-testid="desktop-dockview"><Workbench scope={{account:"local-device",project:projectId,workspace:"desktop-geopackage"}} panels={panels} preset="map" locale="vi" managed locked={locked} visiblePanels={["map","layers","photos"]}><DesktopDisplayControl locked={locked}/></Workbench></div></Content.Provider>
}
