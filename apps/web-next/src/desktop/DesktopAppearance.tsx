import {useEffect,useState} from "react";
import {AppearanceFields} from "../ui/AppearanceFields";
import {cleanPreferences, type Preferences} from "@openvietgis/ui-react/preferences/model";
type Appearance = Pick<Preferences, "theme" | "density">;
const key="ovg:desktop:appearance:v1";
export function cleanDesktopAppearance(value:unknown):Appearance{
 const {theme, density} = cleanPreferences(value);
 return {theme, density};
}
function read():Appearance{try{return cleanDesktopAppearance(JSON.parse(localStorage.getItem(key)??"null"))}catch{return cleanDesktopAppearance(null)}}
export function DesktopAppearance(){
 const [p,set]=useState(read);
 useEffect(()=>{const root=document.documentElement;root.dataset.ovgTheme=p.theme;root.dataset.ovgDensity=p.density;try{localStorage.setItem(key,JSON.stringify(p))}catch{}return()=>{delete root.dataset.ovgTheme;delete root.dataset.ovgDensity}},[p]);
 return <div className="ovg-desktop-appearance">
   <AppearanceFields host="desktop" value={p} onChange={set}/>
 </div>;
}
