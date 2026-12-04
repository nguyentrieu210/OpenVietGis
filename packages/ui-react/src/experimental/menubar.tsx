/* Retired trial shell adapter; not a production entry. */
import type {ReactNode} from 'react';
import '../workbench-shell.css';
export type WorkbenchMenuEntry<Id extends string=string>={id:Id;label:string;content:ReactNode};
/** Application-owned menu declarations, shared presentation and keyboard navigation. */
export function WorkbenchMenuBar<Id extends string>({entries,active,onToggle,idPrefix,label,start,end,className}: {entries:readonly WorkbenchMenuEntry<Id>[];active:string|null;onToggle:(id:Id)=>void;idPrefix:string;label:string;start?:ReactNode;end?:ReactNode;className?:string}){
 return <header className={'ovg-menubar '+(className??'')} aria-label={label}>{start}
  <nav className="ovg-menubar-items" aria-label={label}>{entries.map((entry,index)=><div className="ovg-menu-anchor" data-workbench-menu-anchor={entry.id} key={entry.id}>
   <button type="button" id={idPrefix+'-trigger-'+entry.id} aria-expanded={active===entry.id} aria-controls={idPrefix+'-menu-'+entry.id} onClick={()=>onToggle(entry.id)} onKeyDown={e=>{if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();const next=entries[(index+(e.key==='ArrowRight'?1:-1)+entries.length)%entries.length];document.getElementById(idPrefix+'-trigger-'+next.id)?.focus()}else if(e.key==='ArrowDown'){e.preventDefault();if(active!==entry.id)onToggle(entry.id);requestAnimationFrame(()=>document.getElementById(idPrefix+'-menu-'+entry.id)?.querySelector<HTMLElement>('button:not(:disabled),input:not(:disabled),a[href]')?.focus())}}}>{entry.label}</button>
   {active===entry.id&&<div className="ovg-menu-popover" id={idPrefix+'-menu-'+entry.id} role="group" aria-label={entry.label}>{entry.content}</div>}
  </div>)}</nav>{end}
 </header>;
}
