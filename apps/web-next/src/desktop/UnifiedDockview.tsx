import {useEffect,useState,type ComponentProps,type ReactNode} from "react";
import StudioDockview from "../StudioDockview";
import {Workbench} from "@openvietgis/ui-react/workbench";
import DesktopDisplayControl from "./DesktopDisplayControl";
type PanelId="map"|"controls"|"tools"|"data"|"processing"|"cad"|"scene"|"attributes";
type Slots=Record<PanelId,ReactNode>;
// Web and Desktop share the SAME StudioDockview, layout serialization,
// panel registry and state-preserving resize behavior. Native tools are slots.
export default function UnifiedDockview({locked,focusPanel,...slots}:Slots&{locked:boolean;focusPanel?:PanelId}){
 const [api,setApi]=useState<Parameters<NonNullable<ComponentProps<typeof Workbench>["onReady"]>>[0]>();
 useEffect(()=>{
   if(!api||!focusPanel)return;
   api.getPanel(focusPanel)?.api.setActive();
   const added=api.onDidAddPanel(p=>{if(p.id===focusPanel)p.api.setActive()});
   return ()=>added.dispose();
 },[api,focusPanel]);
 return <div className="ovg-desktop-dockview" data-testid="unified-dockview">
   <StudioDockview scope={{account:"local-device",project:"unified",workspace:"desktop-acid"}}
     slots={slots} blocked={locked} focus={false} onWorkbenchReady={setApi}
     panelOverrides={{
       map:{title:"Bản đồ ACID"},
       attributes:{initialHeight:200},
       processing:{title:"Processing và plugin",placement:"within",referencePanel:"tools"},
       cad:{title:"CAD native",placement:"within",referencePanel:"tools"},
       scene:{title:"Địa cầu 3D offline",initialWidth:460},
     }}
     toolbarExtras={<DesktopDisplayControl locked={locked}/>}
   />
 </div>;
}
