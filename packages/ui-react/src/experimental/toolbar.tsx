/* Retired trial shell adapter; not a production entry. */
import {useState,useRef,type ReactNode} from 'react';
import {Button} from '../arco';
import {IconDragDotVertical,IconSettings,IconUp,IconDown} from '../arco-icons';
import type {CommandContext,CommandRegistry} from '../commands';
import '../workbench-shell.css';

export type ToolbarAction<Id extends string=string>={command:Id;icon:ReactNode;pressed?:boolean;tone?:'primary'|'success'|'warning'|'danger';label?:string};
export type ToolbarGroup<Id extends string=string>={id:string;label:string;row:number;actions:readonly ToolbarAction<Id>[]};
type Preference={order:string[];hidden:string[]};
const initial=(key:string,groups:readonly ToolbarGroup[]):Preference=>{
 const ids=groups.map(g=>g.id);let order:string[]=[],hidden:string[]=[];
 try{const v=JSON.parse(localStorage.getItem(key)||'null');if(v&&Array.isArray(v.order)&&Array.isArray(v.hidden)){order=v.order.filter((x:unknown):x is string=>typeof x==='string'&&ids.includes(x));hidden=v.hidden.filter((x:unknown):x is string=>typeof x==='string'&&ids.includes(x));}}catch{/* Presentation preferences are optional. */}
 return {order:[...new Set([...order,...ids])],hidden:[...new Set(hidden)]};
};
/** Shared presentation shell. CommandRegistry owns authorization, availability and execution. */
export function WorkbenchToolbar<Id extends string>({groups,registry,context,execute,preferenceKey,label,settingsLabel,reasonText,end}: {groups:readonly ToolbarGroup<Id>[];registry:CommandRegistry;context:CommandContext;execute:(id:Id)=>void;preferenceKey:string;label:string;settingsLabel:string;reasonText?:(id:Id,reason:string)=>string;end?:ReactNode}){
 const [pref,setPref]=useState(()=>initial(preferenceKey,groups));const drag=useRef<string|null>(null);
 const vi=context.locale==='vi',catalog=new Map(registry.list(context).map(c=>[c.id,c]));
 const byId=new Map(groups.map(g=>[g.id,g]));
 const ordered=[...new Set([...pref.order,...groups.map(g=>g.id)])].map(id=>byId.get(id)).filter((g):g is ToolbarGroup<Id>=>!!g);
 const rows=[...new Set(groups.map(g=>g.row))].sort((a,b)=>a-b);
 function update(next:Preference){setPref(next);try{localStorage.setItem(preferenceKey,JSON.stringify(next))}catch{/* optional */}}
 function move(from:string,to:string){if(from===to||byId.get(from)?.row!==byId.get(to)?.row)return;const order=ordered.map(g=>g.id),a=order.indexOf(from),b=order.indexOf(to);if(a<0||b<0)return;order.splice(a,1);order.splice(b,0,from);update({...pref,order});}
 return <section className="ovg-toolbars" aria-label={label}>
  {rows.map((row,index)=><div key={row} className="ovg-toolbar-row" role="toolbar" aria-label={label+' '+(index+1)}>
   <div className="ovg-toolbar-scroll">{ordered.filter(g=>g.row===row&&!pref.hidden.includes(g.id)).map(group=><div className="ovg-toolbar-group" data-toolbar-group={group.id} role="group" aria-label={group.label} key={group.id}
    onDragOver={event=>{if(drag.current&&byId.get(drag.current)?.row===group.row){event.preventDefault();event.dataTransfer.dropEffect='move'}}}
    onDrop={event=>{event.preventDefault();if(drag.current)move(drag.current,group.id);drag.current=null}}>
    <span className="ovg-toolbar-grip" draggable title={(vi?'Kéo nhóm ':'Drag group ')+group.label} aria-hidden="true" onDragStart={event=>{drag.current=group.id;event.dataTransfer.effectAllowed='move';event.dataTransfer.setData('text/plain',group.id)}} onDragEnd={()=>{drag.current=null}}><IconDragDotVertical/></span>
    {group.actions.map(action=>{const entry=catalog.get(action.command),reason=registry.reason(action.command,context),name=action.label??entry?.label??action.command;const tooltip=reason?(reasonText?.(action.command,reason)??name+' · '+reason):name+(entry?.shortcut?' ('+entry.shortcut.toUpperCase()+')':'');return <Button key={action.command} className="ovg-toolbar-button" size="small" type="text" shape="square" icon={action.icon} title={tooltip} aria-label={name} aria-pressed={action.pressed} data-command={action.command} data-tone={action.tone??'neutral'} disabled={!!reason} onClick={()=>execute(action.command)}/>})}
   </div>)}</div>
   {index===0&&<div className="ovg-toolbar-end">{end}<details className="ovg-toolbar-settings"><summary title={settingsLabel} aria-label={settingsLabel}><IconSettings/></summary><div className="ovg-toolbar-settings-menu"><strong>{settingsLabel}</strong>{ordered.map(group=>{const peers=ordered.filter(g=>g.row===group.row),i=peers.findIndex(g=>g.id===group.id);return <div className="ovg-toolbar-setting" key={group.id}><label><input type="checkbox" checked={!pref.hidden.includes(group.id)} onChange={e=>update({...pref,hidden:e.target.checked?pref.hidden.filter(x=>x!==group.id):[...pref.hidden,group.id]})}/>{group.label}</label><Button size="mini" type="text" icon={<IconUp/>} aria-label={(vi?'Đưa lên ':'Move up ')+group.label} disabled={i===0} onClick={()=>move(group.id,peers[i-1]!.id)}/><Button size="mini" type="text" icon={<IconDown/>} aria-label={(vi?'Đưa xuống ':'Move down ')+group.label} disabled={i===peers.length-1} onClick={()=>move(group.id,peers[i+1]!.id)}/></div>})}<Button size="small" onClick={()=>update({order:groups.map(g=>g.id),hidden:[]})}>{vi?'Đặt lại toolbar':'Reset toolbars'}</Button></div></details></div>}
  </div>)}
 </section>;
}
