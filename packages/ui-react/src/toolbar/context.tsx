import {Button,Dropdown,Menu,Tooltip} from "../arco";
import {IconDown} from "../arco-icons";
import type {CoreCommand} from "../commands/host";
import {commandDisabledReason} from "../commands/host";
import type {ReactNode} from "react";

export type ContextCommandGroup={id:string;label:string;primary:readonly string[];more:readonly string[]};

/** The host supplies its existing, permission-filtered commands. This view owns no registry. */
export function WorkbenchContextToolbar({label,area,groups,commands,onCommand,note}:{label:string;area:string;groups:readonly ContextCommandGroup[];commands:readonly CoreCommand[];onCommand:(alias:string)=>void;note?:ReactNode}){
 const byAlias=new Map(commands.map(c=>[c.alias,c]));
 const resolve=(aliases:readonly string[])=>aliases.flatMap(alias=>{const command=byAlias.get(alias);return command?[command]:[]});
 const run=(alias:string)=>{const command=byAlias.get(alias);if(command&&!command.disabled)onCommand(alias)};
 return <div className="ovg-context-toolbar" role="toolbar" aria-label={label} data-context-area={area}>
  {note&&<span className="ovg-context-note">{note}</span>}
  {groups.map(group=>{
   const primary=resolve(group.primary),more=resolve(group.more);
   if(!primary.length&&!more.length)return null;
   return <div key={group.id} className="ovg-context-command-group" role="group" aria-label={group.label}>
    {primary.map(c=><Tooltip key={c.alias} content={c.disabled?commandDisabledReason(c):c.label+" · "+c.alias}><span className="ovg-context-command"><Button size="small" type="text" disabled={c.disabled} onClick={()=>run(c.alias)}><span className="ovg-context-command-label">{c.label}</span></Button></span></Tooltip>)}
    {more.length>0&&<Dropdown trigger="click" position="bl" droplist={<Menu className="ovg-context-overflow" onClickMenuItem={run}>{more.map(c=><Menu.Item key={c.alias} disabled={c.disabled}><span className="ovg-context-overflow-item" title={c.disabled?commandDisabledReason(c):c.alias}><span>{c.label}</span><code>{c.alias}</code></span></Menu.Item>)}</Menu>}>
     <Button size="small" type="text" className="ovg-context-more" aria-label={"Thêm công cụ "+group.label}>{group.label}<IconDown/></Button>
    </Dropdown>}
   </div>
  })}
 </div>;
}
