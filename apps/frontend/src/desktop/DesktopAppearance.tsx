import {useEffect,useState} from "react";
import {AppearanceFields} from "@openvietgis/ui-react/preferences/appearance";
import {cleanPreferences, type Preferences} from "@openvietgis/ui-react/preferences/model";
import {resolveTheme} from "@openvietgis/ui-react/preferences/theme";
type Appearance = Pick<Preferences, "theme" | "density">;
const key="ovg:desktop:appearance:v1";
export function cleanDesktopAppearance(value:unknown):Appearance{
 const {theme, density} = cleanPreferences(value);
 return {theme, density};
}
function read():Appearance{try{return cleanDesktopAppearance(JSON.parse(localStorage.getItem(key)??"null"))}catch{return cleanDesktopAppearance(null)}}
export function DesktopAppearance(){
 const [p,set]=useState(read);
 useEffect(()=>{
  const root=document.documentElement, body=document.body;
  const previousTheme=root.getAttribute("data-ovg-theme"), previousDensity=root.getAttribute("data-ovg-density");
  const previousArco=body.getAttribute("arco-theme"), hadThemeClass=body.classList.contains("ovg-arco-theme");
  const previousScheme=root.style.colorScheme;
  const media=window.matchMedia("(prefers-color-scheme: dark)");
  const apply=()=>{
   const theme=resolveTheme(p.theme,media.matches);
   root.dataset.ovgTheme=theme;
   root.dataset.ovgDensity=p.density;
   root.style.colorScheme=theme;
   body.setAttribute("arco-theme",theme);
   body.classList.add("ovg-arco-theme");
  };
  apply();
  media.addEventListener("change",apply);
  try{localStorage.setItem(key,JSON.stringify(p))}catch{}
  return ()=>{
   media.removeEventListener("change",apply);
   if(previousTheme===null)root.removeAttribute("data-ovg-theme");else root.dataset.ovgTheme=previousTheme;
   if(previousDensity===null)root.removeAttribute("data-ovg-density");else root.dataset.ovgDensity=previousDensity;
   if(previousArco===null)body.removeAttribute("arco-theme");else body.setAttribute("arco-theme",previousArco);
   root.style.colorScheme=previousScheme;
   body.classList.toggle("ovg-arco-theme",hadThemeClass);
  };
 },[p]);
 return <div className="ovg-desktop-appearance">
   <AppearanceFields host="desktop" value={p} onChange={set}/>
 </div>;
}
