import {useEffect,useState} from "react";
import {cleanPreferences,defaults,preferenceKey,writePreferences,type Preferences} from "@openvietgis/ui-react/preferences/model";
export type ThemePreference=Preferences["theme"];
export const normalizeTheme=(v:unknown):ThemePreference=>v==="dark"||v==="system"?v:"light";
export const resolveTheme=(v:ThemePreference,dark:boolean)=>v==="system"?(dark?"dark":"light"):v;
const key=(account:string)=>"ovg:ui-theme:v1:"+account;
export function readUISettings(storage:Pick<Storage,"getItem">,account:string,localized=false):Preferences{
 try{const raw=storage.getItem(preferenceKey(account));if(raw!==null){try{const parsed=JSON.parse(raw);if(parsed&&typeof parsed==="object"&&!Array.isArray(parsed))return localized?cleanPreferences(parsed):{...cleanPreferences(parsed),locale:"vi"}}catch{}}
 return {...defaults,theme:normalizeTheme(storage.getItem(key(account))),locale:"vi"};
 }catch{return {...defaults,theme:"light"}}
}
export function applyUISettings(root:HTMLElement,p:Preferences,dark:boolean){
 root.dataset.ovgTheme=resolveTheme(p.theme,dark);root.dataset.ovgDensity=p.density;root.dataset.ovgContrast=p.contrast;root.dataset.ovgMotion=p.motion;
}
export function useUITheme(account:string,localized=false){
 const read=()=>{
   try{return readUISettings(localStorage,account,localized);}
   catch{return {...defaults,theme:"light" as const};}
 };
 const [state,setState]=useState(()=>({account,value:read()}));
 const settings=state.account===account?state.value:read();
 useEffect(()=>{
   const refresh=()=>setState({account,value:read()});
   const external=(event:StorageEvent)=>{if(event.key===preferenceKey(account)||event.key===null)refresh();};
   const internal=(event:Event)=>{
     const update=(event as CustomEvent<{account:string;value:Preferences}>).detail;
     if(update?.account===account)setState({account,value:localized?update.value:{...update.value,locale:"vi"}});
   };
   refresh();window.addEventListener("storage",external);window.addEventListener("ovg-preferences",internal);
   return()=>{window.removeEventListener("storage",external);window.removeEventListener("ovg-preferences",internal);};
 },[account,localized]);
 const {theme,density,contrast,motion,locale}=settings;
 useEffect(()=>{
   const media=matchMedia("(prefers-color-scheme: dark)");
   const apply=()=>{
     applyUISettings(document.documentElement,{theme,density,contrast,motion,locale},media.matches);
     const resolved=resolveTheme(theme,media.matches);
     document.body.setAttribute("arco-theme",resolved);
     document.body.classList.add("ovg-arco-theme");
     document.documentElement.style.colorScheme=resolved;
     if(localized)document.documentElement.lang=locale;
   };
   apply();media.addEventListener("change",apply);
   return()=>media.removeEventListener("change",apply);
 },[theme,density,contrast,motion,locale,localized]);
 const changeSettings=(patch:Partial<Preferences>)=>{
   let current=settings;
   try{current=readUISettings(localStorage,account,true);}catch{}
   const value=cleanPreferences({...current,...patch});
   try{writePreferences(localStorage,account,value);}catch{}
   window.dispatchEvent(new CustomEvent("ovg-preferences",{detail:{account,value}}));
 };
 return {value:theme,settings,change:(next:ThemePreference)=>changeSettings({theme:normalizeTheme(next)}),changeSettings};
}
