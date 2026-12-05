import "./image-marker.css";

type Props={
 label:string; name:string; left:number; top:number; active:boolean; disabled?:boolean;
 select:()=>void; nudge:(dx:number,dy:number)=>void;
};
const offsets:Record<string,[number,number]>={ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]};
export function ImageMarker({label,name,left,top,active,disabled,select,nudge}:Props) {
 return <button type="button" className="ovg-image-marker" disabled={disabled}
  aria-label={name} aria-pressed={active} style={{left:left+"%",top:top+"%"}}
  onClick={select} onKeyDown={event=>{
   const offset=offsets[event.key];
   if(!active||!offset)return;
   event.preventDefault();
   const step=event.shiftKey?10:1;
   nudge(offset[0]*step,offset[1]*step);
  }}><span aria-hidden="true">+</span><b>{label}</b></button>;
}
