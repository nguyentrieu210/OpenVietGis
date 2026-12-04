import {lazy,Suspense,useEffect,useRef,useState} from "react";
import {useBlocker,useLocation,useNavigate} from "react-router-dom";
import {Spin} from "@openvietgis/ui-react/arco";
import {useSession} from "./session";
import {apiClient} from "../../frontend/src/platform/web";
import {readWorkspaceRoute} from "../../web-next/src/route-compat";
import {captureHouseQrFocus} from "../../web-next/src/HouseQrLink";
import {InviteAccept,readInvitation} from "../../web-next/src/InviteFlow";
import NativeStyles from "./NativeStyles";

// Reuse the real Workbench module, not its former entrypoint, landing, or router.
const Tenant=lazy(async()=>{
 const [{Tenant},{configureMapSurface}]=await Promise.all([import("../../web-next/src/LiveApp"),import("../../web-next/src/map-surface")]);
 configureMapSurface();
 return {default:Tenant};
});
export default function UnifiedWorkspace(){
 const {state,signOut,expire}=useSession();
 const navigate=useNavigate(),location=useLocation();
 const leaveProject=useRef<(()=>boolean)|null>(null);
 const blocker=useBlocker(({currentLocation,nextLocation})=>{
   const changed=currentLocation.pathname!==nextLocation.pathname||currentLocation.search!==nextLocation.search||currentLocation.hash!==nextLocation.hash;
   return changed&&leaveProject.current?.()===false;
 });
 useEffect(()=>{if(blocker.state==="blocked")blocker.reset();},[blocker]);
 const [invitation,setInvitation]=useState(readInvitation);
 const [preferred,setPreferred]=useState(()=>readWorkspaceRoute(location.pathname));
 useEffect(()=>{captureHouseQrFocus(location.search);},[location.search]);
 const actor=state.account;
 if(!actor||state.status!=="active")return null;
 const exit=async(everywhere=false)=>{if(leaveProject.current?.()===false)return;const logoutUrl=await signOut(everywhere);if(logoutUrl){window.location.replace(logoutUrl);return;}navigate("/",{replace:true});};
 const lost=()=>{leaveProject.current=null;expire();};
 return <div className="ovg-unified-workspace" data-router-owner="spec084">
  <NativeStyles/>
  {invitation?<InviteAccept client={apiClient} user={actor} invite={invitation} onDone={(org,project)=>{setInvitation(null);setPreferred({...preferred,org,project:project??""});navigate("/app/organizations/"+encodeURIComponent(org)+"/projects"+(project?"/"+encodeURIComponent(project)+"/spatial":""),{replace:true});}} onCancel={()=>setInvitation(null)} onSignOut={exit}/>:
  <Suspense fallback={<div className="lab-loading"><Spin tip="Đang mở không gian làm việc"/></div>}>
   <Tenant key={actor.id+":"+preferred.org} user={actor} preferredOrg={preferred.org} preferredProject={preferred.project} signOut={exit} signOutEverywhere={()=>exit(true)} expire={lost} routePath={location.pathname} navigationGuard={leaveProject} routeNavigate={(to,replace)=>navigate(to,{replace:!!replace})}/>
  </Suspense>}
 </div>;
}
