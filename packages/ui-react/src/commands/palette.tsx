import {lazy,Suspense,useState} from 'react';
import type {CommandRegistry,CommandContext} from './index';

type RegisteredOption=ReturnType<CommandRegistry['list']>[number]&{alias:string;disabled:boolean};
const Palette=lazy(()=>import('./palette-view').then(m=>({default:m.CommandPaletteView<RegisteredOption>})));

export function CommandPalette({registry,context,open,onOpenChange,aliases,disabledReason,afterClose}:{
 registry:CommandRegistry;context:()=>CommandContext;open:boolean;onOpenChange:(v:boolean)=>void;
 aliases?:Readonly<Record<string,string>>;disabledReason?:(id:string,reason:string)=>string;afterClose?:()=>void
}){
 const [busy,setBusy]=useState(false),[error,setError]=useState('');
 const scope=context();
 const [activated,setActivated]=useState(open);
 if(open&&!activated)setActivated(true);
 if(!activated&&!open)return null;
 const commands=registry.list(scope).map(c=>({...c,alias:c.id,disabled:!!c.reason}));
 return <Suspense fallback={null}><Palette commands={commands} open={open} locale={scope.locale} busy={busy} error={error}
  {...(aliases?{aliases}:{})} {...(afterClose?{afterClose}:{})}
  disabledReason={c=>c.reason ? disabledReason?.(c.id,c.reason) ?? c.reason : ''} onClose={()=>{setError('');onOpenChange(false)}}
  onChoose={async c=>{setBusy(true);setError('');try{await registry.execute(c.id,context);onOpenChange(false)}
   catch{setError(scope.locale==='vi'?'Không thể thực hiện lệnh.':'Unable to run this command.')}finally{setBusy(false)}}}/></Suspense>;
}
