import {useEffect,useState,type ReactNode} from "react";
import {Spin} from "@openvietgis/ui-react/arco";
import type {CurrentUser} from "@openvietgis/client-sdk";
import {useSession} from "../../../../../frontend-lab/src/session";

/** Managed panel reads begin after the application has revalidated its actor. */
export function SessionBoundary({children}:{children:ReactNode|((account:CurrentUser)=>ReactNode)}){
 const {state,refresh}=useSession();
 const [checked,setChecked]=useState(false);
 useEffect(()=>{
   let mounted=true;
   void refresh().then(()=>{if(mounted)setChecked(true);});
   return ()=>{mounted=false;};
 },[refresh]);
 if(!checked||state.status==="checking")return <Spin tip="Đang xác nhận phiên đăng nhập…"/>;
 if(state.status!=="active"||!state.account)return null;
 return typeof children==="function"?children(state.account):children;
}
