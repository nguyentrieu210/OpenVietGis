import {visibleModal} from "../hosted-dialog";
import {shortcutTargetsSurface} from "../workbench/surfaces";
import {CommandPaletteView} from "./palette-view";
import React,{useEffect,useId,useMemo,useRef,useState} from "react";
import {flushSync} from "react-dom";
import {normalizeCommand as normalize,searchCommands,resolveCommand,executeHostCommand} from "./discovery";
import {aliases,commandDisabledReason,type CoreCommand} from "./host-command";
type Host = {
 commands:CoreCommand[];
 inputRef?:React.RefObject<HTMLInputElement|null>;
 keyboardScope?:"map"|"command-line";
 adaptivePalette?:boolean;
 placeholder?:string;
 onSearch?:(text:string)=>void;
 cancel?:()=>string;
 activePrompt?:string;
 finishActive?:()=>string|undefined;
 inputActive?:(value:string)=>string|undefined;
 shortcut?:(key:"F3"|"F8")=>string|undefined;
};
const editable=(t:HTMLElement|null)=>!!t&&(t.isContentEditable||!!t.closest('input,textarea,select,[role="textbox"],[role="combobox"],[contenteditable="true"]'));
export function CoreCommandBar(host:Host){
 const [value,setValue]=useState(""),[history,setHistory]=useState<string[]>([]),[log,setLog]=useState<string[]>([]),[status,setStatus]=useState("Sẵn sàng"),[focused,setFocused]=useState(false),[help,setHelp]=useState(false),[showHistory,setShowHistory]=useState(false),[cursor,setCursor]=useState(-1),[highlight,setHighlight]=useState(-1),[pending,setPending]=useState<"ZOOM"|"PAN"|null>(null);
 const [palette,setPalette]=useState(false);
 const paletteContentId=useId(),closingPalette=useRef<HTMLElement|null>(null);
 const paletteOrigin=useRef<HTMLElement|null>(null);
 const openPalette=()=>{
  if(!root.current||!root.current.getClientRects().length||root.current.closest("[inert]")||visibleModal(closingPalette.current))return;
  const origin=document.activeElement;
  if(origin instanceof HTMLElement&&!closingPalette.current?.contains(origin))paletteOrigin.current=origin;
  closingPalette.current=null;
  setPalette(true);
 };
 const closePalette=()=>{
  closingPalette.current=document.getElementById(paletteContentId)?.closest<HTMLElement>('[aria-modal="true"]')??null;
  setPalette(false);
 };
 const restorePaletteFocus=()=>{
  const retiring=closingPalette.current,origin=paletteOrigin.current;
  if(!retiring)return;
  // Arco invokes afterClose before React removes the portal. Let the
  // replacement picker, ribbon menu or reopened palette claim focus first.
  requestAnimationFrame(()=>{
   if(closingPalette.current!==retiring)return;
   closingPalette.current=null;
   if(!root.current?.isConnected)return;
   const active=document.activeElement;
   if(active&&active!==document.body&&!retiring.contains(active))return;
   const target=visibleModal(retiring)??origin;
   if(target?.isConnected)target.focus({preventScroll:true});
  });
 };
 const internalInput=useRef<HTMLInputElement>(null),ref=host.inputRef??internalInput,root=useRef<HTMLDivElement>(null),epoch=useRef(0),last=useRef(""),running=useRef(false);
 const liveCommands=useRef(host.commands);liveCommands.current=host.commands;
 const query=value.trim();
 const matches=useMemo(()=>searchCommands(host.commands,help?"":query,aliases,help?host.commands.length:8),[host.commands,query,help]);
 const report=(line:string)=>{setStatus(line);setLog(l=>[...l,line].slice(-80))};
 const focus=()=>{if(!visibleModal())ref.current?.focus({preventScroll:true});else requestAnimationFrame(()=>{if(!visibleModal())ref.current?.focus({preventScroll:true})})};
 const clear=()=>{setValue("");setHelp(false);setHighlight(-1);setCursor(-1);setPending(null)};
 function escape(){epoch.current++;clear();setShowHistory(false);const result=host.cancel?.()??"Đã hủy nhập lệnh";report(result);focus()}
 async function execute(raw:string,fromMenu=false){
  if(running.current||!root.current||root.current.closest("[inert]"))return;
  const input=raw.trim();
  if(!input&&!pending){const result=host.finishActive?.();if(result){clear();report(result);return}if(!last.current){focus();return}return execute(last.current)}
  if(!input)return;
  if(["ESC","CANCEL"].includes(normalize(input))){escape();return}
  const active=fromMenu||pending?undefined:host.inputActive?.(input);if(active!==undefined){clear();report(active);focus();return}
  let text=input;
  if(pending&&!fromMenu){if(pending==="ZOOM"){const z=normalize(input);text=({E:"ZE",I:"ZI",O:"ZO",L:"ZL",S:"ZS"} as Record<string,string>)[z]??"ZOOM "+input}else text="PAN "+input}
  const [token="",...rest]=text.split(/\s+/),key=normalize(token),alias=aliases[key]??key;
  if(alias==="ESC"||alias==="CANCEL"){escape();return}
  if(alias==="HELP"||alias==="?"){clear();setHelp(true);setFocused(true);report("Danh sách lệnh · bấm Tab để điền");focus();return}
  if(alias==="ZOOM"&&host.commands.some(c=>c.alias==="ZOOM"&&!c.disabled)&&rest.length&&["E","I","O","L","S"].includes(normalize(rest[0]??""))){void execute("Z"+normalize(rest[0]??""));return}
  if((alias==="ZOOM"||alias==="PAN")&&!rest.length&&host.commands.some(c=>c.alias===alias&&!c.disabled)){setPending(alias);setValue("");setHelp(false);report(alias==="ZOOM"?"Zoom [E toàn bộ / I / O / L / S / mức zoom]":"Nhập kinh độ,vĩ độ");focus();return}
  const command=resolveCommand(host.commands,token,aliases);
  // Not a command: one box like the QGIS locator, so search features instead.
  if(!command){setPending(null);clear();if(host.onSearch){report("Tìm: "+text);host.onSearch(text)}else report("Không tìm thấy lệnh: "+text);return}
  if(command.disabled){report(command.alias+" · "+commandDisabledReason(command));setPending(null);return}
  const full=[command.alias,...rest].join(" ");if(!host.activePrompt||!["ZE","ZI","ZO","ZL","ZS","ZOOM","PAN","ORTHO","OSNAP","SNAP"].includes(command.alias))last.current=full;setHistory(h=>[full,...h.filter(x=>x!==full)].slice(0,50));setLog(l=>[...l,"Command: "+full].slice(-80));
  const seq=++epoch.current;clear();setFocused(false);running.current=true;
  try{await executeHostCommand(()=>liveCommands.current,command.alias,rest.join(" "),commandDisabledReason);if(seq===epoch.current)report(command.alias+" · "+command.label)}catch(e){if(seq===epoch.current)report(command.alias+" · "+(e instanceof Error?e.message:"Không thể thực hiện"))}finally{running.current=false}
 }
 const latest=useRef({execute,escape,focus,clear,shortcut:host.shortcut,activePrompt:host.activePrompt});latest.current={execute,escape,focus,clear,shortcut:host.shortcut,activePrompt:host.activePrompt};
 useEffect(()=>{const key=(e:KeyboardEvent)=>{
  if(!root.current||root.current.closest("[inert]")||!root.current.getClientRects().length||document.querySelector(".core-ribbon-menu-fixed"))return;
  if(e.defaultPrevented||e.isComposing||e.repeat&&["Escape","F2","F3","F8"].includes(e.key))return;
  const t=e.target as HTMLElement|null,own=t===ref.current,modal=!!visibleModal(),otherForm=editable(t)&&!own,button=!!t?.closest("button,a,[role=button]");
  if(host.keyboardScope==="command-line"&&!own&&!((e.ctrlKey||e.metaKey)&&!e.shiftKey&&e.key.toLowerCase()==="k")&&e.key!=="F2")return;
  // Keys aimed at a modeless window, drawer or popup belong to it (Escape closes that window); only the
  // command palette shortcut stays global.
  if(shortcutTargetsSurface(t)&&!((e.ctrlKey||e.metaKey)&&!e.shiftKey&&e.key.toLowerCase()==="k"))return;
  if(e.key==="Escape"){if(modal||otherForm||document.querySelector(".qgis-context,.dock-menu-pop,[data-surface=popover]:not(details:not([open])),[data-surface=context-menu]"))return;e.preventDefault();latest.current.escape();return}
  if(e.altKey)return;
  if(otherForm)return;
  if((e.ctrlKey||e.metaKey)&&!e.shiftKey&&e.key.toLowerCase()==="k"){if(visibleModal(host.adaptivePalette?closingPalette.current:null))return;e.preventDefault();e.stopPropagation();if(host.adaptivePalette)openPalette();else latest.current.focus();return}
  if(modal)return;
  if((e.ctrlKey||e.metaKey)&&(!own||!ref.current?.value)&&["z","y"].includes(e.key.toLowerCase())){e.preventDefault();e.stopPropagation();void latest.current.execute(e.key.toLowerCase()==="y"||e.shiftKey?"REDO":"UNDO");return}
  if(e.ctrlKey||e.metaKey)return;
  if(e.key==="F2"&&t?.closest(".qgis-tree"))return;
  if(e.key==="F2"){e.preventDefault();e.stopPropagation();setShowHistory(v=>!v);setHelp(false);return}
  if(e.key==="F3"||e.key==="F8"){const result=latest.current.shortcut?.(e.key);if(result!==undefined){e.preventDefault();e.stopPropagation();report(result)}return}
  if(own)return;
  if(e.key==="Enter"&&t?.matches("tr[tabindex]"))return;
  if(e.key==="/"&&!button){e.preventDefault();latest.current.focus();return}
  // Enter: finish what is in progress, otherwise open the command line (plain keys are shortcuts).
  if(e.key==="Enter"&&!button&&!latest.current.activePrompt){e.preventDefault();e.stopPropagation();latest.current.focus();return}
  if(e.key==="Enter"&&!button){e.preventDefault();e.stopPropagation();void latest.current.execute("");return}
 };window.addEventListener("keydown",key,true);return()=>window.removeEventListener("keydown",key,true)},[host.keyboardScope,host.adaptivePalette]);
 useEffect(()=>{if(host.keyboardScope==="command-line")return;const run=(e:Event)=>{const alias=(e as CustomEvent<string>).detail;void latest.current.execute(alias,true)};window.addEventListener("ovg:menu-command",run);return()=>window.removeEventListener("ovg:menu-command",run)},[host.keyboardScope]);
 useEffect(()=>{if(!host.adaptivePalette)return;window.addEventListener("ovg:open-command-palette",openPalette);return()=>window.removeEventListener("ovg:open-command-palette",openPalette)},[host.adaptivePalette]);
 const choosePalette=(c:CoreCommand)=>{
  if(c.disabled||!root.current||!root.current.getClientRects().length||root.current.closest("[inert]"))return;
  // Release Arco's focus lock before the command mounts another dialog.
  flushSync(closePalette);
  void execute(c.alias,true);
 };
 useEffect(()=>{if(!host.adaptivePalette)setPalette(false)},[host.adaptivePalette]);
 // Right-click no longer repeats the last command (AutoCAD habit): in QGIS it opens context menus / finishes digitizing.
 useEffect(()=>{if(highlight>=0)root.current?.querySelector('[data-highlight="true"]')?.scrollIntoView({block:"nearest"})},[highlight]);
 useEffect(()=>{const out=(e:PointerEvent)=>{if(root.current&&!root.current.contains(e.target as Node)){setFocused(false);setHelp(false);setShowHistory(false)}};document.addEventListener("pointerdown",out);return()=>document.removeEventListener("pointerdown",out)},[]);
 const open=focused&&(help||!!query&&!pending)&&matches.length>0;
 const placeholder=pending==="ZOOM"?"Zoom: E / I / O / L / S / mức zoom":pending==="PAN"?"Kinh độ,vĩ độ":host.activePrompt??(status==="Sẵn sàng"?host.placeholder??"Ctrl+K · lệnh, layer: tên, xy: kinh độ,vĩ độ…":status);
 return <div className="core-command" ref={root}>
 {host.adaptivePalette&&<CommandPaletteView commands={host.commands} aliases={aliases} locale="vi" open={palette} contentId={paletteContentId}
   onClose={closePalette} afterClose={restorePaletteFocus} onChoose={choosePalette} disabledReason={commandDisabledReason}/>}

 <form onSubmit={e=>{e.preventDefault();void execute(value)}}><span className="core-command-prompt" aria-hidden="true">⌘</span>
 <input ref={ref} aria-label="Dòng lệnh GIS" autoComplete="off" spellCheck={false} placeholder={placeholder} aria-keyshortcuts="Control+K Meta+K" value={value} onFocus={()=>setFocused(true)} onBlur={()=>setFocused(false)} onChange={e=>{setValue(e.target.value);setFocused(true);setCursor(-1);setHighlight(-1);setHelp(false)}} onKeyDown={e=>{
  if(e.key==="Tab"&&open){e.preventDefault();const c=matches[Math.max(0,highlight)];if(c){setValue(c.alias);setHelp(false);setHighlight(-1)}}
  else if(e.key==="ArrowUp"||e.key==="ArrowDown"){e.preventDefault();if(open&&value.trim()&&cursor<0){setHighlight(i=>e.key==="ArrowDown"?(i+1)%matches.length:(i<=0?matches.length-1:i-1))}else{const i=e.key==="ArrowUp"?Math.min(history.length-1,cursor+1):Math.max(-1,cursor-1);setCursor(i);setValue(i<0?"":history[i]??"");setHelp(false);setHighlight(-1)}}
  else if(e.key==="Enter"&&open&&highlight>=0&&matches[highlight]){e.preventDefault();void execute(matches[highlight].alias,true)}

 }}/>
 <button type="submit" aria-label="Thực thi lệnh" title="Thực thi · Enter">↵</button><button type="button" aria-label="Lịch sử lệnh (F2)" title="Lịch sử lệnh · F2" aria-expanded={showHistory} onClick={()=>{setShowHistory(v=>!v);setHelp(false)}}>≡</button>
 <button type="button" aria-label="Danh sách lệnh" title="Danh sách lệnh · HELP" onClick={()=>{setValue("");setHelp(v=>!v);setFocused(true);setShowHistory(false);focus()}}>?</button>
 </form>
 <div className="core-command-status" hidden={status==="Sẵn sàng"&&!host.activePrompt}><small role="status">{status}</small></div>
 {showHistory&&<div className="core-command-history" aria-label="Lịch sử lệnh"><header><b>Lịch sử lệnh</b><button onClick={()=>setShowHistory(false)} aria-label="Đóng lịch sử lệnh">×</button></header>{log.length?log.map((l,i)=><div key={i}>{l}</div>):<p>Chưa có lệnh.</p>}</div>}
 {open&&!showHistory&&<div className="core-command-list" role="listbox" aria-label="Lệnh khả dụng">{matches.map((c,i)=><button type="button" key={c.alias} data-highlight={i===highlight} disabled={c.disabled} title={c.disabled?commandDisabledReason(c):c.hint} onMouseDown={e=>e.preventDefault()} onClick={()=>void execute(c.alias,true)}><code>{c.alias}</code><span>{c.label}<small>{c.group}{c.disabled?" · "+commandDisabledReason(c):c.hint?" · "+c.hint:""}</small></span></button>)}</div>}
 </div>
}
