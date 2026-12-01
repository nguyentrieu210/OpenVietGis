import type {ReactNode} from "react";
import StudioDockview from "../StudioDockview";
import DesktopDisplayControl from "./DesktopDisplayControl";

// Compatibility adapter for existing local project callers. No separate
// Desktop docking engine, persisted layout or panel registry remains here.
export default function DesktopDockview({projectId,map,layers,photos,locked}:{
 projectId:string;map:ReactNode;layers:ReactNode;photos:ReactNode;locked:boolean;
}){
 return <div className="ovg-desktop-dockview" data-testid="desktop-dockview">
   <StudioDockview scope={{account:"local-device",project:projectId,workspace:"desktop-geopackage"}}
     slots={{map,layers,photos}} blocked={locked} focus={false}
     panelOverrides={{map:{title:"Bản đồ cục bộ"},layers:{title:"Lớp dự án",initialWidth:260}}}
     toolbarExtras={<DesktopDisplayControl locked={locked}/>}
   />
 </div>;
}
