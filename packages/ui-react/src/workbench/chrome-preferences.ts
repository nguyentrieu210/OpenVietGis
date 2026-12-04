import {useEffect,useState} from "react";

// Spec 057 bước B: QGIS-style dock placement for the main panels, remembered per browser.
export type DockLayout={layers:"left"|"right";inspector:"right"|"left"|"float";table:"bottom"|"right"|"float";browser:boolean;legend:boolean;tabs:boolean;ribbon:boolean;tools:boolean;icons:"small"|"medium"|"large"};
export const defaultDockLayout:DockLayout={layers:"left",inspector:"right",table:"bottom",browser:true,legend:true,tabs:false,ribbon:true,tools:true,icons:"medium"};
export type DockLayoutPreset="qgis"|"map"|"analysis";
export const dockLayoutPresets:Record<DockLayoutPreset,DockLayout>={
 qgis:defaultDockLayout,
 map:{...defaultDockLayout,browser:false,legend:false,icons:"small"},
 analysis:{...defaultDockLayout,layers:"right",inspector:"left",table:"right",tabs:true}
};
const dockLayoutKeys:(keyof DockLayout)[]=["layers","inspector","table","browser","legend","tabs","ribbon","tools","icons"];
export function getDockLayoutPreset(layout:DockLayout):DockLayoutPreset|"custom"{
 for(const id of Object.keys(dockLayoutPresets) as DockLayoutPreset[])if(dockLayoutKeys.every(key=>layout[key]===dockLayoutPresets[id][key]))return id;
 return "custom";
}

export function cleanDockLayout(x:unknown):DockLayout{const v=(x&&typeof x==="object"?x:{}) as Partial<DockLayout>;return {layers:v.layers==="right"?"right":"left",inspector:v.inspector==="left"||v.inspector==="float"?v.inspector:"right",table:v.table==="right"||v.table==="float"?v.table:"bottom",browser:v.browser!==false,legend:v.legend!==false,tabs:v.tabs===true,ribbon:v.ribbon!==false,tools:v.tools!==false,icons:v.icons==="small"||v.icons==="large"?v.icons:"medium"}}
export function useDockLayout(storageKey:string):[DockLayout,(patch:Partial<DockLayout>|null)=>void]{
 const [layout,setLayout]=useState<DockLayout>(()=>{try{return cleanDockLayout(JSON.parse(localStorage.getItem(storageKey)??"null"))}catch{return defaultDockLayout}});
 // Toolbars live outside the work area, so their switches go on <html> as data attributes.
 useEffect(()=>{const d=document.documentElement.dataset;d.ovgRibbon=layout.ribbon?"on":"off";d.ovgTools=layout.tools?"on":"off";d.ovgIcons=layout.icons;return()=>{delete d.ovgRibbon;delete d.ovgTools;delete d.ovgIcons}},[layout.ribbon,layout.tools,layout.icons]);
 const update=(patch:Partial<DockLayout>|null)=>setLayout(prev=>{const next=patch?{...prev,...patch}:defaultDockLayout;try{localStorage.setItem(storageKey,JSON.stringify(next))}catch{/* storage unavailable */}requestAnimationFrame(()=>window.dispatchEvent(new Event("resize")));return next});
 return [layout,update];
}
