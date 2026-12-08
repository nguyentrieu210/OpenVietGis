import React,{useEffect,useRef,useState} from "react";
import {createPortal} from "react-dom";
type ToolPalette={id:string;groups:string[];x:number;y:number;vertical:boolean;width?:number;height?:number};
type PaletteSize={id:string;width:number;height?:number;left:number;top:number};
type PaletteResize={id:string;pointer:number;startX:number;startY:number;w:number;h:number;left:number;top:number;mapW:number;mapH:number;initialHeight?:number;changed:boolean};
type ToolLayout={rows:string[][];palettes:ToolPalette[]};
type ToolSource={kind:"group";id:string}|{kind:"dock"}|{kind:"palette";id:string};
type ToolDrop={kind:"dock";row:number;before?:string}|{kind:"palette";id:string;before?:string}|{kind:"map";x:number;y:number};
type ToolDrag={source:ToolSource;pointer:number;startX:number;startY:number;dx:number;dy:number;w:number;h:number;started:boolean};
const resetTools=(ids:readonly string[]):ToolLayout=>({rows:[[...ids],[]],palettes:[]});
const unit=(v:unknown,fallback=.15)=>typeof v==="number"&&Number.isFinite(v)?Math.min(1,Math.max(0,v)):fallback;
const paletteDim=(v:unknown,min:number,max:number)=>typeof v==="number"&&Number.isFinite(v)?Math.max(min,Math.min(max,v)):undefined;
const bound=(v:number,min:number,max:number)=>Math.max(min,Math.min(Math.max(min,max),v));
function readTools(key:string,ids:readonly string[]):ToolLayout{
 try{const raw=JSON.parse(localStorage.getItem(key)??"null");if(!raw)return resetTools(ids);const rows=Array.isArray(raw)?raw:raw.rows,palettes=Array.isArray(raw)?[]:raw.palettes;
 if(!Array.isArray(rows)||rows.length!==2||!rows.every(Array.isArray)||!Array.isArray(palettes)||palettes.length>ids.length)return resetTools(ids);
 const valid=palettes.every(p=>p&&typeof p.id==="string"&&Array.isArray(p.groups)&&p.groups.length&&p.groups.every((id:unknown)=>typeof id==="string"));
 if(!valid)return resetTools(ids);
 const all=[...rows.flat(),...palettes.flatMap(p=>p.groups)];if(all.length!==ids.length||new Set(all).size!==ids.length||!ids.every(id=>all.includes(id))||new Set(palettes.map(p=>p.id)).size!==palettes.length)return resetTools(ids);
 return {rows,palettes:palettes.map(p=>({id:p.id,groups:p.groups,x:unit(p.x),y:unit(p.y),vertical:!!p.vertical,width:paletteDim(p.width,120,1100),height:paletteDim(p.height,58,1000)}))};
 }catch{return resetTools(ids)}
}

/** Shared toolbar layout; hosts retain group content and domain commands. */
export function DockableWorkbenchToolbar({storageKey,mapHost,groupIds,groupNames,groups,replacement,extra,showDetail=true,labelText="Thanh công cụ GIS"}:{storageKey:string;mapHost:HTMLElement|null;groupIds:readonly string[];groupNames:Readonly<Record<string,string>>;groups:Readonly<Record<string,React.ReactNode>>;replacement?:React.ReactNode;extra?:React.ReactNode;showDetail?:boolean;labelText?:string}){
 const [layout,setLayout]=useState<ToolLayout>(()=>readTools(storageKey,groupIds));
 const [full,setFull]=useState(()=>{try{return localStorage.getItem(storageKey+":detail")==="full"}catch{return false}});
 useEffect(()=>{try{localStorage.setItem(storageKey+":detail",full?"full":"compact")}catch{}},[storageKey,full]);
 const [preview,setPreview]=useState<{x:number;y:number;label:string;target:ToolDrop|null}|null>(null);
 const drag=useRef<ToolDrag|null>(null),strip=useRef<HTMLDivElement>(null);
 const [sizeDraft,setSizeDraft]=useState<PaletteSize|null>(null),resizeDraft=useRef<PaletteSize|null>(null),resizing=useRef<PaletteResize|null>(null);
 const rows=layout.rows,palettes=layout.palettes;
 const label=(source:ToolSource)=>source.kind==="dock"?"Thanh công cụ GIS":source.kind==="group"?groupNames[source.id]:(palettes.find(p=>p.id===source.id)?.groups.map(id=>groupNames[id]).join(" · ")||"Thanh công cụ");
 useEffect(()=>{try{localStorage.setItem(storageKey,JSON.stringify(layout))}catch{}},[storageKey,layout]);
 const sourceIds=(l:ToolLayout,source:ToolSource)=>source.kind==="group"?[source.id]:source.kind==="dock"?l.rows.flat():(l.palettes.find(p=>p.id===source.id)?.groups??[]);
 const transfer=(source:ToolSource,target:ToolDrop)=>setLayout(old=>{
  const moving=sourceIds(old,source);if(!moving.length)return old;
  if(target.kind==="palette"&&source.kind==="palette"&&source.id===target.id)return old;
  if(target.kind!=="map"&&target.before&&moving.includes(target.before))return old;
  if(target.kind==="map"&&source.kind==="palette")return {...old,palettes:old.palettes.map(p=>p.id===source.id?{...p,x:target.x,y:target.y}:p)};
  const next:ToolLayout={rows:old.rows.map(r=>r.filter(id=>!moving.includes(id))),palettes:old.palettes.map(p=>({...p,groups:p.groups.filter(id=>!moving.includes(id))}))};
  if(target.kind==="dock"){
   const list=next.rows[target.row],at=target.before?list.indexOf(target.before):-1;list.splice(at<0?list.length:at,0,...moving)
  }else if(target.kind==="palette"){
   const p=next.palettes.find(p=>p.id===target.id);if(!p)return old;const at=target.before?p.groups.indexOf(target.before):-1;p.groups.splice(at<0?p.groups.length:at,0,...moving);
  }else{next.palettes.push({id:"palette-"+moving.join("-"),groups:moving,x:target.x,y:target.y,vertical:false})}
  next.palettes=next.palettes.filter(p=>p.groups.length);return next;
 });
 const getDrop=(x:number,y:number,d:ToolDrag):ToolDrop|null=>{
  const at=document.elementFromPoint(x,y) as HTMLElement|null,slot=at?.closest<HTMLElement>("[data-tool-slot]"),group=at?.closest<HTMLElement>("[data-toolgroup]");
  if(slot?.dataset.toolSlot?.startsWith("dock:"))return {kind:"dock",row:Number(slot.dataset.toolSlot.split(":")[1]),before:group?.dataset.toolgroup};
  const dock=strip.current?.getBoundingClientRect();if(!rows[1].length&&dock&&x>=dock.left&&x<=dock.right&&y>=dock.bottom-1&&y<=dock.bottom+29)return {kind:"dock",row:1};
  if(slot?.dataset.toolSlot?.startsWith("palette:")){
   const id=slot.dataset.toolSlot.slice(8);
   // Dragging a palette by its title moves it instead of merging it with itself.
   if(d.source.kind!=="palette"||d.source.id!==id)return {kind:"palette",id,before:group?.dataset.toolgroup}
  }
  const r=mapHost?.getBoundingClientRect();if(!r||x<r.left||x>r.right||y<r.top||y>r.bottom)return null;
  const w=Math.min(d.w,Math.max(120,r.width-12),1100),h=Math.min(d.h,r.height-12);
  return {kind:"map",x:unit((x-r.left-Math.min(d.dx,55)-6)/Math.max(1,r.width-w-12)),y:unit((y-r.top-Math.min(d.dy,20)-6)/Math.max(1,r.height-h-12))}
 };
 const start=(source:ToolSource,e:React.PointerEvent<HTMLButtonElement>)=>{
  if(e.button!==0||!mapHost)return;e.stopPropagation();
  const rect=(source.kind==="dock"?strip.current:source.kind==="palette"?e.currentTarget.closest(".qgis-floating-palette"):e.currentTarget.closest(".qgis-toolgroup"))?.getBoundingClientRect();if(!rect)return;
  e.currentTarget.setPointerCapture(e.pointerId);drag.current={source,pointer:e.pointerId,startX:e.clientX,startY:e.clientY,dx:e.clientX-rect.left,dy:e.clientY-rect.top,w:rect.width,h:rect.height,started:false};
 };
 const follow=(e:React.PointerEvent<HTMLButtonElement>)=>{
  const d=drag.current;if(!d||d.pointer!==e.pointerId)return;
  if(!d.started&&Math.hypot(e.clientX-d.startX,e.clientY-d.startY)<5)return;
  d.started=true;e.preventDefault();e.stopPropagation();setPreview({x:e.clientX,y:e.clientY,label:label(d.source),target:getDrop(e.clientX,e.clientY,d)});
 };
 const finish=(e:React.PointerEvent<HTMLButtonElement>)=>{
  const d=drag.current;if(!d||d.pointer!==e.pointerId)return;drag.current=null;setPreview(null);
  if(d.started){e.preventDefault();e.stopPropagation();const target=getDrop(e.clientX,e.clientY,d);if(target)transfer(d.source,target)}
 };
 const cancel=()=>{drag.current=null;setPreview(null)};
 const grip=(source:ToolSource)=>({onPointerDown:(e:React.PointerEvent<HTMLButtonElement>)=>start(source,e),onPointerMove:follow,onPointerUp:finish,onPointerCancel:cancel,onLostPointerCapture:cancel});
 const float=(source:ToolSource)=>{if(mapHost)transfer(source,{kind:"map",x:.28,y:.18})};
 const fitPalette=(id:string)=>setLayout(l=>({...l,palettes:l.palettes.map(p=>p.id===id?{...p,width:undefined,height:undefined}:p)}));
 const resizeStart=(p:ToolPalette,e:React.PointerEvent<HTMLButtonElement>)=>{
  if(e.button!==0||!mapHost)return;const panel=e.currentTarget.closest(".qgis-floating-palette")?.getBoundingClientRect(),m=mapHost.getBoundingClientRect();if(!panel)return;
  e.preventDefault();e.stopPropagation();e.currentTarget.setPointerCapture(e.pointerId);
  resizing.current={id:p.id,pointer:e.pointerId,startX:e.clientX,startY:e.clientY,w:panel.width,h:panel.height,left:panel.left-m.left,top:panel.top-m.top,mapW:m.width,mapH:m.height,initialHeight:p.height,changed:false};
 };
 const resizeMove=(e:React.PointerEvent<HTMLButtonElement>)=>{
  const d=resizing.current;if(!d||d.pointer!==e.pointerId)return;
  const dx=e.clientX-d.startX,dy=e.clientY-d.startY;if(!d.changed&&Math.hypot(dx,dy)<3)return;
  e.preventDefault();e.stopPropagation();d.changed=true;
  const width=bound(Math.round(d.w+dx),Math.min(120,d.mapW-12),Math.min(1100,d.mapW-12));
  const height=Math.abs(dy)>7?bound(Math.round(d.h+dy),Math.min(58,d.mapH-12),Math.min(1000,d.mapH-12)):d.initialHeight;
  const left=bound(d.left,6,d.mapW-width-6),top=bound(d.top,6,d.mapH-(height??58)-6);
  const v={id:d.id,width,height,left,top};resizeDraft.current=v;setSizeDraft(v);
 };
 const cancelResize=()=>{resizing.current=null;resizeDraft.current=null;setSizeDraft(null)};
 const resizeEnd=(e:React.PointerEvent<HTMLButtonElement>)=>{
  const d=resizing.current,v=resizeDraft.current;if(!d||d.pointer!==e.pointerId)return;
  if(d.changed&&v&&mapHost){const panel=e.currentTarget.closest(".qgis-floating-palette")?.getBoundingClientRect(),m=mapHost.getBoundingClientRect();
   if(panel){const x=unit((panel.left-m.left-6)/Math.max(1,m.width-panel.width-12)),y=unit((panel.top-m.top-6)/Math.max(1,m.height-panel.height-12));setLayout(l=>({...l,palettes:l.palettes.map(p=>p.id===d.id?{...p,width:v.width,height:v.height,x,y}:p)}))}
  }
  cancelResize();e.stopPropagation();
 };
 const resizeKey=(p:ToolPalette,e:React.KeyboardEvent<HTMLButtonElement>)=>{
  if(!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(e.key))return;e.preventDefault();
  if(e.key==="Enter"){fitPalette(p.id);return}
  const el=e.currentTarget.closest(".qgis-floating-palette"),r=el?.getBoundingClientRect();if(!r)return;
  const horizontal=e.key==="ArrowLeft"||e.key==="ArrowRight";
  setLayout(l=>({...l,palettes:l.palettes.map(a=>a.id===p.id?{...a,...(horizontal?{width:bound(r.width+(e.key==="ArrowLeft"?-30:30),120,1100)}:{height:bound(r.height+(e.key==="ArrowUp"?-30:30),58,1000)})}:a)}));
 };
 const paletteStyle=(p:ToolPalette):React.CSSProperties=>{
  const d=sizeDraft?.id===p.id?sizeDraft:null;
  const w=d?d.width:p.width,h=d?d.height:p.height;
  return {...(d?{left:d.left,top:d.top,transform:"none",maxHeight:`calc(100% - ${d.top+6}px)`}:{left:`calc(6px + ${p.x*100}% - ${p.x*12}px)`,top:`calc(6px + ${p.y*100}% - ${p.y*12}px)`,transform:`translate(${-p.x*100}%,${-p.y*100}%)`}),...(w?{width:w}:{}),...(h?{height:h}:{}),...(w?{maxWidth:"calc(100% - 12px)"}:{})};
 };
 const focusGroup=(id:string)=>requestAnimationFrame(()=>document.querySelector<HTMLButtonElement>('[data-toolgroup="'+CSS.escape(id)+'"] .qgis-tool-grip')?.focus({preventScroll:true}));
 const groupKey=(id:string,e:React.KeyboardEvent<HTMLButtonElement>,row?:number,palette?:ToolPalette)=>{
  if(e.key==="Enter"||e.key===" "){e.preventDefault();if(!mapHost&&!palette)return;palette?transfer({kind:"group",id},{kind:"dock",row:0}):float({kind:"group",id});focusGroup(id);return}
  const list=row===undefined?palette?.groups??[]:rows[row],i=list.indexOf(id);if(!["ArrowLeft","ArrowRight","ArrowDown","ArrowUp"].includes(e.key))return;e.preventDefault();
  const source:ToolSource={kind:"group",id};
  if(e.key==="ArrowDown"&&row===0)transfer(source,{kind:"dock",row:1});else if(e.key==="ArrowUp"&&row===1)transfer(source,{kind:"dock",row:0});
  else if(e.key==="ArrowLeft"&&i>0||e.key==="ArrowRight"&&i<list.length-1){
   const before=e.key==="ArrowLeft"?list[i-1]:list[i+2];
   if(row!==undefined)transfer(source,{kind:"dock",row,before});else if(palette)transfer(source,{kind:"palette",id:palette.id,before})
  }
  focusGroup(id);
 };
 const isTarget=(type:"dock"|"palette",id:number|string,group?:string)=>preview?.target?.kind===type&&(type==="dock"?(preview.target as {row:number}).row===id:(preview.target as {id:string}).id===id)&&(!group||preview.target.before===group);
 const renderGroup=(id:string,row?:number,palette?:ToolPalette)=><div key={id} data-toolgroup={id} className={"qgis-toolgroup qgis-tools-"+id+(isTarget(row!==undefined?"dock":"palette",row??palette!.id,id)?" drop-target":"")}><button type="button" className="qgis-tool-grip" aria-label={"Di chuyển bộ công cụ "+groupNames[id]} title={groupNames[id]+" · kéo thả; Enter để "+(palette?"gắn lại":"tách nổi")} {...grip({kind:"group",id})} onKeyDown={e=>groupKey(id,e,row,palette)} onDoubleClick={()=>palette?transfer({kind:"group",id},{kind:"dock",row:0}):float({kind:"group",id})}>⠿</button>{groups[id]}</div>;
 if(replacement!=null)return <>{replacement}</>;
 const hasDock=rows.some(r=>r.length);
 const dockHover=preview?.target?.kind==="dock",dockRect=dockHover?strip.current?.getBoundingClientRect():null;
 return <>
 <div className={"qgis-toolstrip "+(full?"qgis-tools-full":"qgis-tools-compact")} ref={strip} aria-label={labelText}>
 {rows.map((row,ri)=>(ri===0||row.length>0)&&<div data-tool-slot={"dock:"+ri} className={"qgis-toolrow "+(dockHover?"dragging ":"")+(isTarget("dock",ri)?"dock-target":"")} key={ri}>
 {ri===0&&<button className="qgis-toolstrip-grip" type="button" aria-label="Di chuyển cả thanh công cụ" title="Kéo cả thanh công cụ xuống bản đồ · Enter để tách nổi" disabled={!hasDock||!mapHost} {...grip({kind:"dock"})} onKeyDown={e=>{if(e.key==="Enter"||e.key===" "){e.preventDefault();float({kind:"dock"})}}} onDoubleClick={()=>float({kind:"dock"})}>⠿</button>}
 {ri===0&&showDetail&&<button type="button" className="qgis-tools-detail" aria-pressed={full} onClick={()=>setFull(v=>!v)} title="Hiện/ẩn các nút nâng cao; mọi lệnh vẫn có trong Tìm công cụ">{full?"Thu gọn":"Tất cả công cụ"}</button>}{row.map(id=>renderGroup(id,ri))}
 {!row.length&&!dockHover&&<span className="qgis-tool-empty">Công cụ đang nổi</span>}{dockHover&&isTarget("dock",ri)&&preview?.target?.kind==="dock"&&!preview.target.before&&<span className="qgis-tool-drop">Thả vào cuối hàng</span>}
 {ri===0&&<div className="qgis-tools-actions">{extra}<button type="button" className="qgis-tools-action" disabled={!hasDock||!mapHost} title="Tách cả thanh công cụ nổi trên bản đồ" aria-label="Tách cả thanh công cụ" onClick={()=>float({kind:"dock"})}>↘</button><button type="button" className="qgis-tools-action qgis-tools-reset" title="Khôi phục bố cục thanh công cụ" aria-label="Khôi phục thanh công cụ" onClick={()=>setLayout(resetTools(groupIds))}>↺</button></div>}
 </div>)}
 </div>
 {mapHost&&createPortal(<div className="qgis-floating-tools-layer" aria-label="Thanh công cụ nổi">{palettes.map(p=><section key={p.id} data-tool-palette={p.id} data-tool-slot={"palette:"+p.id} className={"qgis-floating-palette "+(p.vertical?"vertical ":"horizontal ")+(isTarget("palette",p.id)?"dock-target":"")} style={paletteStyle(p)} data-sizing={sizeDraft?.id===p.id?"resizing":p.width||p.height?"custom":"auto"}>
 <div className="qgis-floating-header"><button className="qgis-palette-grip" aria-label={"Di chuyển bảng nổi "+p.groups.map(id=>groupNames[id]).join(" · ")} title="Kéo tự do trên bản đồ; kéo lên thanh trên để gắn lại" {...grip({kind:"palette",id:p.id})} onKeyDown={e=>{if(e.key==="Enter"||e.key===" "){e.preventDefault();transfer({kind:"palette",id:p.id},{kind:"dock",row:0});focusGroup(p.groups[0]!)}else if(["ArrowLeft","ArrowRight","ArrowUp","ArrowDown"].includes(e.key)){e.preventDefault();transfer({kind:"palette",id:p.id},{kind:"map",x:unit(p.x+(e.key==="ArrowLeft"?-.05:e.key==="ArrowRight"?.05:0)),y:unit(p.y+(e.key==="ArrowUp"?-.05:e.key==="ArrowDown"?.05:0))})}}}><span aria-hidden="true">⠿</span><b>{p.groups.length===1?groupNames[p.groups[0]]:"Thanh công cụ GIS"}</b></button><button title={p.vertical?"Bố cục ngang":"Bố cục dọc"} aria-label={p.vertical?"Chuyển thanh nổi sang ngang":"Chuyển thanh nổi sang dọc"} onClick={()=>setLayout(l=>({...l,palettes:l.palettes.map(a=>a.id===p.id?{...a,vertical:!a.vertical,width:undefined,height:undefined}:a)}))}>{p.vertical?"↔":"↕"}</button><button title="Tự vừa kích thước" aria-label="Tự vừa kích thước bảng nổi" onClick={()=>fitPalette(p.id)}>⤢</button><button title="Gắn lại thanh công cụ" aria-label="Gắn thanh nổi lên dock" onClick={()=>transfer({kind:"palette",id:p.id},{kind:"dock",row:0})}>↖</button></div>
 <div className="qgis-floating-body">{p.groups.map(id=>renderGroup(id,undefined,p))}</div><div className="qgis-floating-footer"><button type="button" className="qgis-palette-resize" aria-label="Thay đổi kích thước bảng nổi" title="Kéo góc để đổi chiều rộng/cao · nhấp đúp để tự vừa" onPointerDown={e=>resizeStart(p,e)} onPointerMove={resizeMove} onPointerUp={resizeEnd} onPointerCancel={cancelResize} onLostPointerCapture={cancelResize} onDoubleClick={()=>fitPalette(p.id)} onKeyDown={e=>resizeKey(p,e)}/></div>
 </section>)}</div>,mapHost)}
 {dockRect&&!rows[1].length&&createPortal(<div className={"qgis-dock-virtual-row "+(isTarget("dock",1)?"active":"")} style={{left:dockRect.left+4,top:dockRect.bottom,width:dockRect.width-8}} data-tool-slot="dock:1">Thả xuống hàng dưới</div>,document.body)}
 {preview&&createPortal(<div className="qgis-tool-drag-preview" style={{left:preview.x+14,top:preview.y+14}}><b>⠿ {preview.label}</b><small>{preview.target?.kind==="dock"?"Thả để gắn vào thanh công cụ":preview.target?.kind==="palette"?"Thả để ghép vào bảng nổi":preview.target?.kind==="map"?"Thả để đặt trên bản đồ":"Kéo tới bản đồ hoặc thanh công cụ"}</small></div>,document.body)}
 </>
}