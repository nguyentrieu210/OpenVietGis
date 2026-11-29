import {useEffect,useState} from "react";
type Appearance={theme:"light"|"dark"|"system";density:"compact"|"comfortable"|"touch"};
const key="ovg:desktop:appearance:v1";
export function cleanDesktopAppearance(value:unknown):Appearance{
 const p=(value&&typeof value==="object"?value:{}) as Partial<Appearance>;
 return {theme:p.theme==="light"||p.theme==="dark"?p.theme:"system",density:p.density==="comfortable"||p.density==="touch"?p.density:"compact"};
}
function read():Appearance{try{return cleanDesktopAppearance(JSON.parse(localStorage.getItem(key)??"null"))}catch{return cleanDesktopAppearance(null)}}
export function DesktopAppearance(){
 const [p,set]=useState(read);
 useEffect(()=>{const root=document.documentElement;root.dataset.ovgTheme=p.theme;root.dataset.ovgDensity=p.density;try{localStorage.setItem(key,JSON.stringify(p))}catch{}return()=>{delete root.dataset.ovgTheme;delete root.dataset.ovgDensity}},[p]);
 return <div className="ovg-desktop-appearance"><label>Giao diện <select aria-label="Giao diện Desktop" value={p.theme} onChange={e=>set(cleanDesktopAppearance({...p,theme:e.target.value}))}><option value="system">Hệ thống</option><option value="light">Sáng</option><option value="dark">Tối</option></select></label><label>Mật độ <select aria-label="Mật độ Desktop" value={p.density} onChange={e=>set(cleanDesktopAppearance({...p,density:e.target.value}))}><option value="compact">Gọn</option><option value="comfortable">Thoáng</option><option value="touch">Cảm ứng</option></select></label></div>;
}
